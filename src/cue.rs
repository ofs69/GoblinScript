//! What the app says out loud: a chord when a batch is done, two notes when a
//! video needs somebody, a thud when one failed, and a fanfare for the splash.
//! All in D, all through one
//! room, out of the sounds a tracker module of the nineties was made with --
//! detuned saws under a filter that closes.
//!
//! They are for events worth hearing from the next room. A button makes no
//! sound, because whoever pressed it can see what it did; only the sound
//! settings answer with one, so that a choice can be heard.
//!
//! There is one voice (`speak`), so no two of them ever sound at once.

use std::f32::consts::{PI, TAU};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::sound;

/// In the order of what matters more when several come up together.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Cue {
    /// How loud it is now.
    Sample,
    /// The name slams down (`gui/stage.rs`), and the goblin lands on it.
    Fanfare,
    /// Everything on the queue has been drafted.
    Done,
    /// A video waits for an answer: two notes going up, like a question.
    NeedsYou,
    /// A video failed: a thud, and a lower one.
    Failed,
}

const RATE: f32 = 44_100.0;
/// Ten failures in a row are one piece of news.
const APART: Duration = Duration::from_secs(4);
/// Events that belong together arrive within this.
const TOGETHER: Duration = Duration::from_millis(40);

pub fn play(cue: Cue) {
    if cfg!(feature = "ui-lab") {
        return;
    }
    static LAST: Mutex<Vec<(Cue, Instant)>> = Mutex::new(Vec::new());
    static VOICE: OnceLock<Mutex<Sender<Cue>>> = OnceLock::new();
    if !sound::audible() {
        return;
    }
    if cue == Cue::Fanfare {
        CUT.store(false, Ordering::Relaxed);
    }
    let now = Instant::now();
    if cue != Cue::Sample {
        let mut last = LAST.lock().unwrap();
        last.retain(|l| now - l.1 < APART);
        if last.iter().any(|l| l.0 == cue) {
            return;
        }
        last.push((cue, now));
    }
    let voice = VOICE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || speak(&rx, &mut Speaker::default()));
        Mutex::new(tx)
    });
    let _ = voice.lock().unwrap().send(cue);
}

/// Whoever ended the splash does not want the rest of its fanfare.
static CUT: AtomicBool = AtomicBool::new(false);

pub fn cut_fanfare() {
    CUT.store(true, Ordering::Relaxed);
}

// ---- one voice ----

/// Where the voice comes out.
trait Out {
    /// How long until a good moment to begin.
    fn pause(&self) -> Duration;
    fn begin(&mut self, cue: Cue);
    fn ringing(&self) -> bool;
    /// Fade out what still rings.
    fn hush(&mut self);
}

/// Say one cue at a time. What matters more takes the place of what is being
/// said; anything else that comes up meanwhile is not said at all, because by
/// then it is old news. The settings' sample gives way to itself, so the last
/// press is the one that is heard.
fn speak(rx: &Receiver<Cue>, out: &mut impl Out) {
    let over = |new: Cue, old: Cue| new > old || (new, old) == (Cue::Sample, Cue::Sample);
    while let Ok(mut cue) = rx.recv() {
        'say: loop {
            let from = Instant::now() + out.pause().max(TOGETHER);
            while let Some(left) = from.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(left) {
                    Ok(new) if over(new, cue) => cue = new,
                    Err(RecvTimeoutError::Disconnected) => std::thread::sleep(left),
                    _ => {}
                }
            }
            out.begin(cue);
            while out.ringing() {
                if cue == Cue::Fanfare && CUT.load(Ordering::Relaxed) {
                    out.hush();
                    break;
                }
                match rx.recv_timeout(Duration::from_millis(15)) {
                    Ok(new) if over(new, cue) => {
                        out.hush();
                        cue = new;
                        continue 'say;
                    }
                    Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(15)),
                    _ => {}
                }
            }
            break;
        }
    }
}

/// The device, held only while something sounds: the one in use may be another
/// by the next time.
#[derive(Default)]
struct Speaker(Option<(rodio::Player, rodio::MixerDeviceSink)>);

impl Out for Speaker {
    /// While the band plays, a cue comes in on its beat.
    fn pause(&self) -> Duration {
        sound::to_tick().unwrap_or_default()
    }
    fn begin(&mut self, cue: Cue) {
        self.0 = None;
        if !sound::audible() || cue == Cue::Fanfare && CUT.load(Ordering::Relaxed) {
            return;
        }
        let level = match sound::volume() {
            sound::Volume::Quiet => 0.35,
            sound::Volume::Normal => 0.65,
            sound::Volume::Loud => 1.0,
        };
        let samples: Vec<f32> = render(cue).into_iter().map(|s| s * level).collect();
        let Ok(mut stream) = rodio::DeviceSinkBuilder::open_default_sink() else { return };
        stream.log_on_drop(false);
        let sink = rodio::Player::connect_new(stream.mixer());
        let stereo = rodio::ChannelCount::new(2).unwrap();
        let rate = rodio::SampleRate::new(RATE as u32).unwrap();
        sink.append(rodio::buffer::SamplesBuffer::new(stereo, rate, samples));
        self.0 = Some((sink, stream));
    }
    fn ringing(&self) -> bool {
        self.0.as_ref().is_some_and(|(s, _)| !s.empty())
    }
    fn hush(&mut self) {
        if let Some((s, _)) = self.0.take() {
            for i in (0..12).rev() {
                s.set_volume(i as f32 / 12.0);
                std::thread::sleep(Duration::from_millis(5));
            }
            s.stop();
        }
    }
}

// ---- what it says ----

// D major, equal temperament
const D2: f32 = 73.42;
const A2: f32 = 110.00;
const D3: f32 = 146.83;
const G3: f32 = 196.00;
const A3: f32 = 220.00;
const B3: f32 = 246.94;
const CS4: f32 = 277.18;
const D4: f32 = 293.66;
const E4: f32 = 329.63;
const FS4: f32 = 369.99;
const A4: f32 = 440.00;

/// Left and right.
type Pair = [Vec<f32>; 2];

/// The cue as pairs of samples, left and right.
fn render(cue: Cue) -> Vec<f32> {
    let (len, peak, wet) = match cue {
        Cue::Done => (2.6, 0.46, 0.30),
        Cue::NeedsYou => (1.7, 0.34, 0.34),
        Cue::Failed => (1.5, 0.48, 0.18),
        Cue::Sample => (0.9, 0.30, 0.30),
        Cue::Fanfare => (3.0, 0.42, 0.34),
    };
    let mut dry: Pair = std::array::from_fn(|_| vec![0.0; (len * RATE) as usize]);
    match cue {
        Cue::Done => {
            // the chord before home, cut short, and home
            stab(&mut dry, 0.0, 0.20, &[G3, B3, D4, A4], 0.8, 2600.0);
            thump(&mut dry, 0.0, 0.18, G3 / 2.0, 0.45);
            stab(&mut dry, 0.24, 1.5, &[D3, A3, CS4, E4, FS4], 1.0, 3400.0);
            thump(&mut dry, 0.24, 0.7, D2, 0.7);
        }
        Cue::NeedsYou => {
            stab(&mut dry, 0.0, 0.24, &[A3, E4], 0.7, 1300.0);
            stab(&mut dry, 0.19, 0.8, &[D4, A4], 0.8, 1500.0);
        }
        Cue::Failed => {
            stab(&mut dry, 0.0, 0.26, &[A2, A2 * 1.03], 0.6, 900.0);
            thump(&mut dry, 0.0, 0.22, A2, 0.9);
            stab(&mut dry, 0.23, 0.7, &[D2, D2 * 1.03], 0.7, 700.0);
            thump(&mut dry, 0.23, 0.55, D2, 1.0);
        }
        Cue::Sample => stab(&mut dry, 0.0, 0.4, &[D4, A4], 0.8, 1500.0),
        Cue::Fanfare => {
            use crate::gui::{BURST, TOP, hits};
            // it is heard a moment after it is asked for
            let on = |at: f32| at - 0.08;
            // a drum for every letter, going up
            for (i, note) in [D2, D2, A2, A2, D3, D3].into_iter().enumerate() {
                thump(&mut dry, on(hits(i)), 0.12, note, 0.40 + i as f32 * 0.06);
            }
            // the second line throws him up, and he lands at home
            stab(&mut dry, on(BURST), 0.55, &[G3, B3, D4, A4], 0.7, 2200.0);
            thump(&mut dry, on(BURST), 0.40, G3 / 2.0, 0.8);
            stab(&mut dry, on(TOP), 1.3, &[D3, A3, D4, FS4, A4], 0.9, 2600.0);
            thump(&mut dry, on(TOP), 0.9, D2, 0.8);
        }
    }
    let all = room(&dry, wet);
    let mut out: Vec<f32> = all[0].iter().zip(&all[1]).flat_map(|(l, r)| [l.tanh(), r.tanh()]).collect();
    let top = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    let n = out.len();
    let fade = 0.12 * RATE * 2.0;
    for (i, s) in out.iter_mut().enumerate() {
        // whatever still rings at the end leaves quietly
        *s *= peak / top * ((n - i) as f32 / fade).min(1.0);
    }
    out
}

/// How loud a note is `t` seconds in.
fn shape(t: f32, dur: f32) -> f32 {
    (t / 0.004).min(1.0) * (-t * 3.2 / dur).exp() * ((dur - t) / 0.03).clamp(0.0, 1.0)
}

/// A chord as a sampler plays one: every note five saws a little out of tune,
/// spread over the room, and all of them under one filter that opens to
/// `bright` hertz and closes again.
fn stab(buf: &mut Pair, at: f32, dur: f32, notes: &[f32], amp: f32, bright: f32) {
    // cents out of tune, and how far to the right
    const SPREAD: [(f32, f32); 5] = [(-13.0, 0.1), (-6.0, 0.8), (0.0, 0.5), (7.0, 0.2), (12.0, 0.9)];
    let from = (at * RATE) as usize;
    let mut saws: Vec<(f32, f32, f32)> = Vec::new();
    for (n, f) in notes.iter().enumerate() {
        for (i, (cents, pan)) in SPREAD.iter().enumerate() {
            // each starts somewhere else, or they would all click as one
            let phase = ((n * 5 + i) as f32 * 0.618).fract();
            saws.push((phase, f * (cents / 1200.0).exp2() / RATE, *pan));
        }
    }
    let each = amp / (saws.len() as f32).sqrt();
    let mut filters = [Filter::default(); 2];
    for i in 0..(dur * RATE) as usize {
        let t = i as f32 / RATE;
        let mut wave = [0.0f32; 2];
        for (p, step, pan) in saws.iter_mut() {
            *p = (*p + *step).fract();
            let s = saw(*p, *step);
            wave[0] += s * (1.0 - *pan).sqrt();
            wave[1] += s * pan.sqrt();
        }
        let open = 260.0 + bright * (-t * 7.0).exp();
        for ((out, f), w) in buf.iter_mut().zip(&mut filters).zip(wave) {
            if let Some(o) = out.get_mut(from + i) {
                *o += f.low(w, open) * each * shape(t, dur);
            }
        }
    }
}

/// A drum with a note in it: a sine that falls onto its pitch.
fn thump(buf: &mut Pair, at: f32, dur: f32, freq: f32, amp: f32) {
    let from = (at * RATE) as usize;
    let mut phase = 0.0f32;
    for i in 0..(dur * RATE) as usize {
        let t = i as f32 / RATE;
        phase = (phase + freq * (1.0 + 1.6 * (-t * 38.0).exp()) / RATE).fract();
        // a little bent, so that small speakers have something of it as well
        let s = ((TAU * phase).sin() * 1.8).tanh() * amp * shape(t, dur);
        for out in buf.iter_mut() {
            if let Some(o) = out.get_mut(from + i) {
                *o += s;
            }
        }
    }
}

/// A saw without the step that would fold back as whistling.
fn saw(p: f32, step: f32) -> f32 {
    let blep = if p < step {
        let x = p / step;
        2.0 * x - x * x - 1.0
    } else if p > 1.0 - step {
        let x = (p - 1.0) / step;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    };
    2.0 * p - 1.0 - blep
}

/// A low-pass of the second order with a slight peak at its edge.
#[derive(Clone, Copy, Default)]
struct Filter(f32, f32);

impl Filter {
    fn low(&mut self, x: f32, hz: f32) -> f32 {
        let g = (PI * hz.min(RATE * 0.4) / RATE).tan();
        let k = 0.9;
        let a = 1.0 / (1.0 + g * (g + k));
        let band = a * (self.0 + g * (x - self.1));
        let low = self.1 + g * band;
        (self.0, self.1) = (2.0 * band - self.0, 2.0 * low - self.1);
        low
    }
}

/// The room around it: echoes too close to be told apart, duller the longer
/// they last, and not the same on both sides.
fn room(dry: &Pair, wet: f32) -> Pair {
    const COMBS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
    std::array::from_fn(|side| {
        let input = &dry[side];
        let off = side as f32 * 0.0007;
        let mut tail = vec![0.0f32; input.len()];
        for d in COMBS {
            let mut line = vec![0.0f32; ((d + off) * RATE) as usize];
            let (n, mut dull) = (line.len(), 0.0f32);
            for (i, (t, x)) in tail.iter_mut().zip(input).enumerate() {
                let back = line[i % n];
                dull += (back - dull) * 0.55;
                line[i % n] = x + dull * 0.80;
                *t += back * 0.25;
            }
        }
        for d in [0.0050, 0.0017] {
            let mut line = vec![0.0f32; ((d + off) * RATE) as usize];
            let n = line.len();
            for (i, t) in tail.iter_mut().enumerate() {
                let back = line[i % n];
                let x = *t + back * 0.7;
                line[i % n] = x;
                *t = back - x * 0.7;
            }
        }
        input.iter().zip(tail).map(|(d, t)| d + t * wet).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Cue; 5] = [Cue::Done, Cue::NeedsYou, Cue::Failed, Cue::Sample, Cue::Fanfare];

    #[test]
    fn every_cue_starts_and_ends_in_silence_and_stays_in_range() {
        for c in ALL {
            let s = render(c);
            assert_eq!(s.len() % 2, 0, "{c:?} is in pairs");
            let top = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(s.iter().all(|v| v.is_finite()) && (0.2..0.5).contains(&top), "{c:?} peaks at {top}");
            assert!(s[0].abs() < 0.01 && s[s.len() - 1].abs() < 0.001, "{c:?} clicks");
            // a speaker cone should not be held to one side
            let mean = s.iter().sum::<f32>() / s.len() as f32;
            assert!(mean.abs() < 0.005, "{c:?} is off centre by {mean}");
            // a jump this large between neighbours is a click
            let jump = s.chunks(2).zip(s.chunks(2).skip(1)).fold(0.0f32, |m, (a, b)| m.max((a[0] - b[0]).abs()));
            assert!(jump < 0.1, "{c:?} jumps by {jump}");
        }
    }

    /// How often what sounds from `at` on repeats, in hertz.
    fn pitch(c: Cue, at: f32) -> f32 {
        let s: Vec<f32> = render(c).chunks(2).skip((at * RATE) as usize).take(5000).map(|p| p[0] + p[1]).collect();
        let like = |lag: usize| {
            let (a, b) = (&s[..s.len() - lag], &s[lag..]);
            let of = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
            a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>() / (of(a) * of(b)).sqrt()
        };
        // every multiple of the period fits as well: the shortest that does
        let fits: Vec<f32> = (0..900).map(like).collect();
        let top = fits[150..899].iter().copied().fold(0.0, f32::max);
        let best = (150..899).find(|&l| fits[l] > 0.9 * top && fits[l] >= fits[l - 1] && fits[l] >= fits[l + 1]).unwrap();
        RATE / best as f32
    }

    #[test]
    fn a_question_goes_up_and_a_failure_goes_down() {
        let (a, z) = (pitch(Cue::NeedsYou, 0.05), pitch(Cue::NeedsYou, 0.30));
        assert!(z > a * 1.2, "a question goes from {a} to {z}");
        let (a, z) = (pitch(Cue::Failed, 0.06), pitch(Cue::Failed, 0.35));
        assert!(z < a * 0.9, "a failure goes from {a} to {z}");
    }

    /// A device that only takes notes: what began when, and what was cut off.
    struct Notes {
        said: Vec<Cue>,
        cut: usize,
        until: Option<Instant>,
    }

    const RINGS: Duration = Duration::from_millis(300);

    impl Out for Notes {
        fn pause(&self) -> Duration {
            Duration::ZERO
        }
        fn begin(&mut self, cue: Cue) {
            assert!(!self.ringing(), "{cue:?} began over another");
            self.said.push(cue);
            self.until = Some(Instant::now() + RINGS);
        }
        fn ringing(&self) -> bool {
            self.until.is_some_and(|u| Instant::now() < u)
        }
        fn hush(&mut self) {
            (self.until, self.cut) = (None, self.cut + 1);
        }
    }

    /// Say what is sent, each after a wait in milliseconds.
    fn say(sent: &[(u64, Cue)]) -> (Vec<Cue>, usize) {
        let (tx, rx) = std::sync::mpsc::channel();
        let sent = sent.to_vec();
        let sender = std::thread::spawn(move || {
            for (ms, c) in sent {
                std::thread::sleep(Duration::from_millis(ms));
                tx.send(c).unwrap();
            }
        });
        let mut n = Notes { said: Vec::new(), cut: 0, until: None };
        speak(&rx, &mut n);
        sender.join().unwrap();
        (n.said, n.cut)
    }

    #[test]
    fn no_two_cues_sound_at_once() {
        use Cue::*;
        // all at once: the one that matters most
        assert_eq!(say(&[(0, Done), (0, Failed), (0, NeedsYou)]), (vec![Failed], 0));
        // over one that rings: what matters less goes unsaid, what matters more
        // takes its place
        assert_eq!(say(&[(0, NeedsYou), (150, Done)]), (vec![NeedsYou], 0));
        assert_eq!(say(&[(0, Done), (150, Failed)]), (vec![Done, Failed], 1));
        // the last press of the volume is the one heard
        assert_eq!(say(&[(0, Sample), (150, Sample)]), (vec![Sample, Sample], 1));
        // and once it is quiet, everything is said
        assert_eq!(say(&[(0, Failed), (600, Done)]), (vec![Failed, Done], 0));
    }

    #[test]
    #[ignore = "writes the cues to target/cues to be listened to"]
    fn write_the_cues() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/cues");
        std::fs::create_dir_all(&dir).unwrap();
        for c in ALL {
            let data: Vec<u8> = render(c).iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()).collect();
            let mut wav = Vec::new();
            wav.extend(b"RIFF");
            wav.extend((36 + data.len() as u32).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(2u16.to_le_bytes());
            wav.extend((RATE as u32).to_le_bytes());
            wav.extend((RATE as u32 * 4).to_le_bytes());
            wav.extend(4u16.to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend((data.len() as u32).to_le_bytes());
            wav.extend(data);
            std::fs::write(dir.join(format!("{c:?}.wav")), wav).unwrap();
        }
    }
}
