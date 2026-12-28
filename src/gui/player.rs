//! A video in a window: ffmpeg decodes, this keeps the clock.
//!
//! The bench and the crop check both judge something against a picture, so the
//! one promise here is that the picture and the clock agree. Frames are counted
//! on a fixed grid and shown by index; when the decoder falls behind, the clock
//! waits for it rather than running on without a picture, and the sound waits
//! with them.
//!
//! Frames live in memory only, a second or two around the playhead.

use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use super::Instant;
use std::time::Duration;

use gpui::{point, px, size, App, Bounds, Corners, Pixels, RenderImage, Window};

use super::{skin, surface};

/// Frames decoded ahead of the playhead, and kept behind it for stepping back.
const AHEAD: i64 = 24;
const BEHIND: i64 = 30;
/// The tallest a frame is decoded at.
const MAX_H: usize = 720;
/// How long the picture waits for the sound before starting without it.
const SOUND_WAIT: Duration = Duration::from_millis(700);
const RATE: u32 = 48_000;

/// The speeds `,` and `.` walk through.
pub const SPEEDS: [f64; 8] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// What to play. All times are on this file's own clock.
#[derive(Clone)]
pub struct Reel {
    pub video: PathBuf,
    /// Where the sound is, and where this reel starts in it: the normalized
    /// copy carries none, so it comes from the source.
    pub sound: Option<(PathBuf, f64)>,
    pub dur_ms: f64,
    pub fps: f64,
}

struct Frame {
    i: i64,
    px: Vec<u8>,
}

struct State {
    /// Bumped by every seek the ring cannot answer; the decoder starts over.
    cut: u64,
    from: i64,
    ring: VecDeque<Frame>,
    /// The decoder reached the end of the file.
    eof: bool,
    err: Option<String>,
    playing: bool,
    /// The clock: `base` at `since`, running from there; `None` holds it.
    base: f64,
    since: Option<Instant>,
    /// When the clock was asked to run and could not yet.
    asked: Instant,
    rate: f64,
    /// Bumped whenever the sound has to start over somewhere else.
    beat: u64,
    /// The beat the sound is ready to play, or has nothing to say for.
    heard: u64,
    loud: bool,
    closed: bool,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
    reel: Reel,
    w: usize,
    h: usize,
}

impl Shared {
    fn index(&self, ms: f64) -> i64 {
        // half a grid step of forgiveness, so a time that WAS a frame's own
        // reads back as that frame
        (ms * self.reel.fps / 1000.0 + 1e-3).floor() as i64
    }
    fn time(&self, i: i64) -> f64 {
        i as f64 * 1000.0 / self.reel.fps
    }
    fn last(&self) -> i64 {
        (self.index(self.reel.dur_ms) - 1).max(0)
    }
}

impl State {
    fn clock(&self) -> f64 {
        self.base + self.since.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0 * self.rate)
    }
    fn hold(&mut self, at: f64) {
        self.base = at;
        self.since = None;
        self.asked = Instant::now();
    }
}

pub struct Player {
    sh: Arc<Shared>,
    /// The picture on screen, by frame. Replaced rather than piled up: every
    /// one of them is a texture.
    shown: Option<(i64, Arc<RenderImage>)>,
    stale: Vec<Arc<RenderImage>>,
}

impl Player {
    /// `dims` is the file's own frame size.
    pub fn open(reel: Reel, dims: (usize, usize), loud: bool) -> Player {
        let h = dims.1.clamp(2, MAX_H) & !1;
        let w = ((dims.0 * h) as f64 / dims.1.max(1) as f64).round().max(2.0) as usize & !1;
        let sh = Arc::new(Shared {
            st: Mutex::new(State {
                cut: 1,
                from: 0,
                ring: VecDeque::new(),
                eof: false,
                err: None,
                playing: false,
                base: 0.0,
                since: None,
                asked: Instant::now(),
                rate: 1.0,
                beat: 1,
                heard: 0,
                loud,
                closed: false,
            }),
            cv: Condvar::new(),
            reel,
            w,
            h,
        });
        if !cfg!(feature = "ui-lab") {
            let d = sh.clone();
            std::thread::spawn(move || decode(&d));
            let s = sh.clone();
            std::thread::spawn(move || sound(&s));
        }
        Player { sh, shown: None, stale: Vec::new() }
    }

    pub fn now(&self) -> f64 {
        self.sh.st.lock().unwrap().clock().clamp(0.0, self.sh.reel.dur_ms)
    }
    pub fn frame(&self) -> i64 {
        self.sh.index(self.now()).clamp(0, self.sh.last())
    }
    pub fn playing(&self) -> bool {
        self.sh.st.lock().unwrap().playing
    }
    pub fn rate(&self) -> f64 {
        self.sh.st.lock().unwrap().rate
    }
    pub fn error(&self) -> Option<String> {
        self.sh.st.lock().unwrap().err.clone()
    }

    pub fn toggle(&mut self) {
        let playing = self.playing();
        self.play(!playing);
    }

    pub fn play(&mut self, on: bool) {
        let mut st = self.sh.st.lock().unwrap();
        if on == st.playing {
            return;
        }
        let mut at = st.clock().min(self.sh.reel.dur_ms);
        // play at the very end starts over: there is nothing else it could mean
        if on && self.sh.index(at) >= self.sh.last() {
            at = 0.0;
        }
        st.playing = on;
        st.hold(at);
        st.beat += 1;
        drop(st);
        if on {
            self.seek(at);
        }
    }

    pub fn seek(&mut self, ms: f64) {
        let sh = &self.sh;
        let ms = ms.clamp(0.0, sh.time(sh.last()));
        let i = sh.index(ms);
        let mut st = sh.st.lock().unwrap();
        st.hold(ms);
        st.beat += 1;
        let near = st.ring.front().is_some_and(|f| f.i <= i)
            && st.ring.back().is_some_and(|f| i <= f.i + 1);
        let coming = st.ring.is_empty() && !st.eof && st.from <= i && i - st.from < 4;
        if !near && !coming {
            st.cut += 1;
            st.from = i;
            st.eof = false;
            st.ring.clear();
        }
        sh.cv.notify_all();
    }

    /// `n` frames on, or back.
    pub fn step(&mut self, n: i64) {
        self.play(false);
        let i = (self.frame() + n).clamp(0, self.sh.last());
        self.seek(self.sh.time(i));
    }

    pub fn set_rate(&mut self, rate: f64) {
        let mut st = self.sh.st.lock().unwrap();
        let at = st.clock();
        st.rate = rate;
        st.hold(at);
        st.beat += 1;
        self.sh.cv.notify_all();
    }

    /// One notch along `SPEEDS`.
    pub fn shift_rate(&mut self, up: bool) {
        let r = self.rate();
        let next = if up {
            SPEEDS.iter().find(|s| **s > r + 1e-6)
        } else {
            SPEEDS.iter().rev().find(|s| **s < r - 1e-6)
        };
        if let Some(n) = next {
            self.set_rate(*n);
        }
    }

    pub fn set_loud(&mut self, on: bool) {
        let mut st = self.sh.st.lock().unwrap();
        st.loud = on;
        self.sh.cv.notify_all();
    }

    /// Move the clock on: start it once there is a picture and a sound to start
    /// with, hold it where the picture ran out, and stop it at the end. Called
    /// once a drawn frame. True while there is something to draw again for.
    pub fn tick(&mut self) -> bool {
        let sh = &self.sh;
        let mut st = sh.st.lock().unwrap();
        let at = st.clock();
        let i = sh.index(at).min(sh.last());
        #[cfg(feature = "ui-lab")]
        {
            st.heard = st.beat;
            if !st.ring.iter().any(|f| f.i == i) {
                st.ring.clear();
                st.ring.push_back(Frame { i, px: super::lab::pixels(sh.w, sh.h, i as usize) });
            }
        }
        let have = st.ring.iter().any(|f| f.i == i);
        if st.playing {
            match st.since {
                None if have && (st.heard == st.beat || st.asked.elapsed() > SOUND_WAIT) => {
                    st.since = Some(Instant::now());
                }
                Some(_) if at >= sh.time(sh.last()) => {
                    st.playing = false;
                    st.hold(sh.time(sh.last()));
                    st.beat += 1;
                }
                Some(_) if !have && !st.eof => {
                    // a frame that was skipped past is fine; one that has not
                    // been decoded yet is not
                    if st.ring.back().is_none_or(|b| b.i < i) {
                        st.hold(at);
                        st.beat += 1;
                    }
                }
                _ => {}
            }
        }
        sh.cv.notify_all();
        let drawn = self.shown.as_ref().is_some_and(|s| s.0 == i);
        st.playing || !(drawn || st.eof || st.err.is_some())
    }

    /// The picture for this moment: the frame itself, or the last one shown
    /// while the decoder is on its way there.
    pub fn picture(&mut self, window: &mut Window) -> Option<Arc<RenderImage>> {
        for old in self.stale.drain(..) {
            let _ = window.drop_image(old);
        }
        let i = self.frame();
        if self.shown.as_ref().is_none_or(|s| s.0 != i) {
            let px = {
                let st = self.sh.st.lock().unwrap();
                st.ring.iter().rev().find(|f| f.i == i).map(|f| f.px.clone())
            };
            if let Some(img) = px.and_then(|p| picture(p, self.sh.w, self.sh.h)) {
                if let Some((_, old)) = self.shown.replace((i, img)) {
                    self.stale.push(old);
                }
            }
        }
        self.shown.as_ref().map(|s| s.1.clone())
    }

    /// Give the pictures back. The window outlives a player, and they are its.
    pub fn close(&mut self, window: &mut Window) {
        for old in self.stale.drain(..).chain(self.shown.take().map(|s| s.1)) {
            let _ = window.drop_image(old);
        }
    }

    pub fn aspect(&self) -> f32 {
        self.sh.w as f32 / self.sh.h as f32
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.sh.st.lock().unwrap().closed = true;
        self.sh.cv.notify_all();
    }
}

/// A picture the window holds a texture of, replaced and never piled up.
#[derive(Default)]
pub struct Slot(pub Option<Arc<RenderImage>>);

impl Slot {
    pub fn put(&mut self, img: Option<Arc<RenderImage>>, window: &mut Window) {
        if let Some(old) = std::mem::replace(&mut self.0, img) {
            let _ = window.drop_image(old);
        }
    }
}

/// BGRA pixels as something the window can draw.
pub fn picture(px: Vec<u8>, w: usize, h: usize) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, px)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

/// The largest box of that shape inside `b`, centred.
pub fn fit(b: Bounds<Pixels>, aspect: f32) -> Bounds<Pixels> {
    let (w, h) = (f32::from(b.size.width).max(1.0), f32::from(b.size.height).max(1.0));
    let (fw, fh) = if w / h > aspect { (h * aspect, h) } else { (w, w / aspect) };
    Bounds::new(
        point(b.origin.x + px((w - fw) / 2.0), b.origin.y + px((h - fh) / 2.0)),
        size(px(fw), px(fh)),
    )
}

pub fn paint(window: &mut Window, at: Bounds<Pixels>, img: Arc<RenderImage>) {
    let _ = window.paint_image(at, at, Corners::default(), img, 0, false);
}

/// Whether the pictures of the videos are covered.
static COVERED: AtomicBool = AtomicBool::new(false);

pub fn covered() -> bool {
    COVERED.load(Ordering::Relaxed)
}
pub fn cover(on: bool) {
    COVERED.store(on, Ordering::Relaxed);
}

/// Paint a picture that is out of somebody's video, or the cover over it. Every
/// such picture goes through here, so there is one place that hides them all.
/// Nothing else changes: what plays goes on, and what lies over it is drawn.
pub fn show(window: &mut Window, cx: &mut App, at: Bounds<Pixels>, img: Arc<RenderImage>) {
    if !covered() {
        return paint(window, at, img);
    }
    let mut bar = |y: Pixels, h: Pixels, c: u32| {
        window.paint_quad(gpui::fill(Bounds::new(point(at.origin.x, y), size(at.size.width, h)), gpui::rgb(c)));
    };
    bar(at.origin.y, at.size.height, skin::paint::PANEL);
    // copper bars across the middle, as a screen between two parts has them
    let (n, step) = (skin::paint::COPPER.len() as f32, at.size.height / 22.0);
    let top = at.origin.y + (at.size.height - step * (n * 2.0 - 1.0)) / 2.0;
    for (i, c) in skin::paint::COPPER.into_iter().enumerate() {
        bar(top + step * (i as f32 * 2.0), step, c);
    }
    if at.size.width > px(300.0) {
        let sk = skin::Skin::now(window, cx);
        let foot = point(at.center().x, at.origin.y + at.size.height - px(20.0));
        surface::print_in(sk.words_face(), crate::t!("root.covered"), foot, sk.ink_soft, gpui::TextAlign::Center, window, cx);
    }
}

fn kill(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn decode(sh: &Shared) {
    let mut cut = 0;
    let mut child: Option<Child> = None;
    let mut next = 0i64;
    loop {
        {
            let mut st = sh.st.lock().unwrap();
            loop {
                if st.closed {
                    drop(st);
                    kill(&mut child);
                    return;
                }
                if st.cut != cut {
                    break;
                }
                let at = sh.index(st.clock());
                while st.ring.front().is_some_and(|f| f.i < at - BEHIND) {
                    st.ring.pop_front();
                }
                if !st.eof && next <= at + AHEAD {
                    break;
                }
                st = sh.cv.wait_timeout(st, Duration::from_millis(40)).unwrap().0;
            }
            if st.cut != cut {
                (cut, next) = (st.cut, st.from);
                drop(st);
                kill(&mut child);
                // a quarter of a frame early, so rounding can never cost the
                // one that was asked for
                let t = ((next as f64 - 0.25) / sh.reel.fps).max(0.0);
                let spawned = crate::proc::command("ffmpeg")
                    .args(["-nostdin", "-loglevel", "error", "-ss", &format!("{t:.5}")])
                    .arg("-i")
                    .arg(&sh.reel.video)
                    .args(["-an", "-sn", "-vf"])
                    .arg(format!("fps={},scale={}:{}", sh.reel.fps, sh.w, sh.h))
                    .args(["-pix_fmt", "bgra", "-f", "rawvideo", "-"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
                match spawned {
                    Ok(c) => child = Some(c),
                    Err(e) => {
                        let mut st = sh.st.lock().unwrap();
                        (st.eof, st.err) = (true, Some(format!("ffmpeg: {e}")));
                        continue;
                    }
                }
            }
        }
        let mut px = vec![0u8; sh.w * sh.h * 4];
        let got = child
            .as_mut()
            .and_then(|c| c.stdout.as_mut())
            .is_some_and(|o| o.read_exact(&mut px).is_ok());
        let mut st = sh.st.lock().unwrap();
        if st.cut != cut {
            continue;
        }
        if got {
            st.ring.push_back(Frame { i: next, px });
            next += 1;
        } else {
            st.eof = true;
            if st.ring.is_empty() && next == st.from && next == 0 {
                st.err = Some("no picture".into());
            }
        }
    }
}

/// Sound as it arrives from ffmpeg; silence where it is late.
struct Pour {
    rx: mpsc::Receiver<Vec<i16>>,
    buf: std::vec::IntoIter<i16>,
}

impl Iterator for Pour {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        loop {
            if let Some(s) = self.buf.next() {
                return Some(f32::from(s) / 32768.0);
            }
            match self.rx.try_recv() {
                Ok(v) => self.buf = v.into_iter(),
                Err(mpsc::TryRecvError::Empty) => return Some(0.0),
                Err(mpsc::TryRecvError::Disconnected) => return None,
            }
        }
    }
}

impl rodio::Source for Pour {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        rodio::SampleRate::new(RATE).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// `atempo` only goes down to a half, so a slower speed is two of them.
fn tempo(rate: f64) -> String {
    let mut left = rate;
    let mut steps = Vec::new();
    while left < 0.5 {
        steps.push("atempo=0.5".to_string());
        left /= 0.5;
    }
    steps.push(format!("atempo={left}"));
    steps.join(",")
}

fn sound(sh: &Shared) {
    let Some((src, t0)) = sh.reel.sound.clone() else {
        silent(sh);
        return;
    };
    let Ok(mut out) = rodio::DeviceSinkBuilder::open_default_sink() else {
        silent(sh);
        return;
    };
    out.log_on_drop(false);
    let mut beat = 0;
    let mut playing: Option<(rodio::Player, Child)> = None;
    loop {
        let (want, at, rate) = {
            let mut st = sh.st.lock().unwrap();
            loop {
                if st.closed || st.beat != beat {
                    break;
                }
                if let Some((sink, _)) = &playing {
                    sink.set_volume(if st.loud { 1.0 } else { 0.0 });
                    if st.since.is_some() && sink.is_paused() {
                        sink.play();
                    }
                }
                st = sh.cv.wait_timeout(st, Duration::from_millis(8)).unwrap().0;
            }
            if let Some((sink, mut c)) = playing.take() {
                sink.stop();
                let _ = c.kill();
                let _ = c.wait();
            }
            if st.closed {
                return;
            }
            beat = st.beat;
            if !st.playing {
                st.heard = beat;
                continue;
            }
            (beat, st.base, st.rate)
        };
        playing = pour(&src, t0 + at, rate, out.mixer());
        let mut st = sh.st.lock().unwrap();
        if st.beat == want {
            st.heard = want;
        }
    }
}

/// Nothing to play: say so for every beat, and the picture never waits.
fn silent(sh: &Shared) {
    let mut st = sh.st.lock().unwrap();
    while !st.closed {
        st.heard = st.beat;
        st = sh.cv.wait_timeout(st, Duration::from_millis(40)).unwrap().0;
    }
}

/// A paused sink with the sound from `ms` on already in it.
fn pour(
    src: &std::path::Path,
    ms: f64,
    rate: f64,
    out: &rodio::mixer::Mixer,
) -> Option<(rodio::Player, Child)> {
    let mut child = crate::proc::command("ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-ss", &format!("{:.4}", ms / 1000.0)])
        .arg("-i")
        .arg(src)
        .args(["-vn", "-sn", "-af", &tempo(rate), "-ac", "2", "-ar", &RATE.to_string()])
        .args(["-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut from = child.stdout.take()?;
    // a tenth of a second a piece, two seconds of them
    let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(20);
    let (ready_tx, ready) = mpsc::channel::<bool>();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; RATE as usize / 10 * 4];
        let mut first = true;
        while from.read_exact(&mut buf).is_ok() {
            let pcm = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            if tx.send(pcm).is_err() {
                return;
            }
            if std::mem::take(&mut first) {
                let _ = ready_tx.send(true);
            }
        }
    });
    let some = ready.recv_timeout(SOUND_WAIT).unwrap_or(false);
    if !some {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let sink = rodio::Player::connect_new(out);
    sink.pause();
    sink.append(Pour { rx, buf: Vec::new().into_iter() });
    Some((sink, child))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_audio_normalizes_pcm_and_plays_silence_while_waiting() {
        let (tx, rx) = mpsc::channel();
        let mut audio = Pour { rx, buf: Vec::new().into_iter() };
        assert_eq!(audio.next(), Some(0.0));
        tx.send(vec![i16::MIN, 0, 16384, i16::MAX]).unwrap();
        drop(tx);
        assert_eq!(audio.collect::<Vec<_>>(), [-1.0, 0.0, 0.5, 32767.0 / 32768.0]);
    }

    #[test]
    fn slow_speeds_are_split_into_what_atempo_takes() {
        assert_eq!(tempo(1.0), "atempo=1");
        assert_eq!(tempo(0.25), "atempo=0.5,atempo=0.5");
        for s in SPEEDS {
            let product: f64 = tempo(s)
                .split(',')
                .map(|p| p.trim_start_matches("atempo=").parse::<f64>().unwrap())
                .inspect(|v| assert!((0.5..=2.0).contains(v), "{s}: {v}"))
                .product();
            assert!((product - s).abs() < 1e-9);
        }
    }

    /// Every frame is asked for by number, and the number has to be the frame:
    /// the test clip says which one it is, ones on its left half and tens on its
    /// right, twenty steps of brightness to the digit.
    #[test]
    #[cfg_attr(feature = "ui-lab", ignore = "the lab paints its own frames in place of the decoder")]
    fn a_seek_lands_on_the_frame_it_names() {
        if crate::ffmpeg::have_tools().is_err() {
            return;
        }
        let f = std::env::temp_dir().join(format!("goblin-reel-{}.mkv", std::process::id()));
        let made = crate::proc::command("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("color=black:s=64x64:r=30:d=4,geq=lum='16+18*if(lt(X,32),mod(N,10),floor(N/10))':cb=128:cr=128")
            .args(["-c:v", "ffv1"])
            .arg(&f)
            .status()
            .unwrap();
        assert!(made.success());
        let reel = Reel { video: f.clone(), sound: None, dur_ms: 4000.0, fps: 30.0 };
        let mut p = Player::open(reel, (64, 64), false);
        let mut seen = Vec::new();
        for want in [0i64, 1, 47, 46, 100, 5, 119] {
            p.seek(p.sh.time(want));
            let t = Instant::now();
            let got = loop {
                p.tick();
                let st = p.sh.st.lock().unwrap();
                if let Some(f) = st.ring.iter().find(|f| f.i == want) {
                    let digit = |x: usize| (f.px[x * 4] as f64 * 219.0 / 255.0 / 18.0).round() as i64;
                    break digit(60) * 10 + digit(2);
                }
                drop(st);
                assert!(t.elapsed().as_secs() < 20, "frame {want} never came");
                std::thread::sleep(Duration::from_millis(5));
            };
            assert_eq!(p.frame(), want);
            seen.push((want, got));
        }
        drop(p);
        let _ = std::fs::remove_file(&f);
        for (want, got) in seen {
            assert_eq!(want, got, "asked for {want}, got {got}");
        }
    }
}
