//! Aim the projected view for each shot on the source timeline.

use super::Measured;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use super::Instant;
use std::time::Duration;

use gpui::{
    KeyDownEvent, div, fill, point, prelude::*, size, App, Bounds, Context, EventEmitter, FocusHandle,
    PathBuilder, Pixels, Rgba, SharedString, TextAlign, Window,
};

use super::player::{self, picture, Slot};
use super::skin::{cmd, fade, px, BAR, CTL, Cmd, Icon, FIELD, FULL, GAP, Mark, NAME, PAD, SCREEN, SIDE, Skin, Tone};
use super::surface::{centered, frac, groove, marker, print, slid, slider, surface, Touch};
use super::{act, clock, frame, hint, Screen};
use crate::vr::{self, Clip, Config, Eye};
use crate::{projector, t};

/// Frames on the film strip.
const FILM: usize = 8;
/// The view is projected at this size, whatever it is drawn at.
const VIEW: (usize, usize) = (960, 540);
const CELL: (usize, usize) = (240, 135);

pub enum Aimed {
    /// This clip has its answer.
    One(Box<Clip>),
    /// And that was the last of them.
    All,
    Later,
}

/// A picture somebody waits for.
enum Ask {
    Eye { clip: Clip, t: f64, fps: f64 },
    /// Not a picture: the hard cuts around a split.
    Near { clip: Clip, t: f64, fps: f64 },
    Burst { clip: Clip, t: f64, n: usize },
    Proof { eye: Eye, cfg: Config },
}

/// Which one that is.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Eye,
    Near,
    Burst,
    Proof,
}

enum Got {
    Eye(Eye),
    Near(Vec<f64>),
    Burst(Vec<Eye>),
    Film(usize, Option<Eye>),
    Proof(Vec<u8>),
    Error(String),
}

/// What the window and the two threads that run ffmpeg for it share. Every
/// request has a number, and a run of ffmpeg whose number is not the newest any
/// more is stopped: however slow a video is to read, nobody waits for a picture
/// that is not wanted.
#[derive(Default)]
struct Lanes {
    look: AtomicU64,
    film: AtomicU64,
    /// A look is being fetched, and the film strip lets it by.
    busy: AtomicBool,
    got: Mutex<Vec<(u64, Got)>>,
}

impl Lanes {
    fn put(&self, gen: u64, g: Got) {
        self.got.lock().unwrap().push((gen, g));
    }

    /// Everything asked for so far is off.
    fn drop_all(&self) {
        self.look.fetch_add(1, Ordering::Relaxed);
        self.film.fetch_add(1, Ordering::Relaxed);
    }

    fn looks(&self, rx: &mpsc::Receiver<(u64, Ask)>) {
        while let Ok((gen, ask)) = rx.recv() {
            let wanted = || self.look.load(Ordering::Relaxed) == gen;
            if !wanted() {
                continue;
            }
            self.busy.store(true, Ordering::Relaxed);
            let got = match ask {
                Ask::Eye { clip, t, fps } => vr::eyes(&clip, t, 1, fps, vr::EYE_W, &wanted).map(|mut e| Got::Eye(e.remove(0))),
                // a split is good without it, so what cannot be read has no cuts
                Ask::Near { clip, t, fps } => match vr::cuts_near(&clip, t, fps, &wanted) {
                    Err(e) if !crate::cancel::is_cancel(&e) => Ok(Got::Near(Vec::new())),
                    cuts => cuts.map(Got::Near),
                },
                Ask::Burst { clip, t, n } => vr::eyes(&clip, t, n, vr::BURST_FPS, vr::BURST_W, &wanted).map(Got::Burst),
                Ask::Proof { eye, cfg } => vr::reference(&eye, &cfg, VIEW.0, VIEW.1, &wanted).map(Got::Proof),
            };
            self.busy.store(false, Ordering::Relaxed);
            match got {
                Err(e) if crate::cancel::is_cancel(&e) => {}
                Err(e) => self.put(gen, Got::Error(format!("{e:#}"))),
                Ok(g) => self.put(gen, g),
            }
        }
    }

    fn films(&self, rx: &mpsc::Receiver<(u64, Clip, f64)>) {
        while let Ok((gen, clip, fps)) = rx.recv() {
            let wanted = || self.film.load(Ordering::Relaxed) == gen;
            let (a, z) = clip.cfg.range(clip.dur_ms);
            for i in 0..FILM {
                while wanted() && self.busy.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if !wanted() {
                    break;
                }
                let t = a + (z - a) * (i as f64 + 0.5) / FILM as f64;
                let eye = vr::eyes(&clip, clip.cfg.frame_time(t, fps), 1, fps, vr::FILM_W, &wanted);
                self.put(gen, Got::Film(i, eye.ok().map(|mut e| e.remove(0))));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    View { yaw: f64, pitch: f64, x: Pixels, y: Pixels },
    Pano,
    Bar,
    Num(&'static str),
}

pub struct AimView {
    focus: FocusHandle,
    pub clips: Vec<Clip>,
    idx: usize,
    t: f64,
    eye: Option<Eye>,
    burst: Vec<Eye>,
    /// Since when the two seconds are going round.
    round: Option<Instant>,
    /// A frame of it is there, missing, or (`None`) still being read.
    film: Vec<Option<Option<Eye>>>,
    view: Slot,
    pano: Slot,
    cells: Vec<Slot>,
    /// The view as ffmpeg renders it, for an eye on the two agreeing.
    proof: Slot,
    proving: bool,
    /// The picture ffmpeg has been asked for and has not sent.
    asking: Option<Kind>,
    /// The view has to be projected again.
    stale: bool,
    grab: Option<Grab>,
    past: Vec<(f64, Config)>,
    stepped: bool,
    /// The split just made, and the hard cuts around it once they are known.
    near: Option<(f64, Vec<f64>)>,
    fps: f64,
    pub again: Option<Config>,
    pub backup: bool,
    pub fresh: bool,
    said: Option<(SharedString, bool)>,
    ask: mpsc::Sender<(u64, Ask)>,
    ask_film: mpsc::Sender<(u64, Clip, f64)>,
    lanes: Arc<Lanes>,
}

impl EventEmitter<Aimed> for AimView {}

impl Drop for AimView {
    fn drop(&mut self) {
        self.lanes.drop_all();
    }
}

const CMDS: &[Cmd] = &[
    cmd("burst", &["space", "b"], "aim.burst"),
    cmd("sec-", &["left"], "aim.key.seek"),
    cmd("sec+", &["right"], ""),
    cmd("ten-", &["shift-left"], "cmd.ten"),
    cmd("ten+", &["shift-right"], ""),
    cmd("mu", &["w"], "aim.key.turn"),
    cmd("ml", &["a"], ""),
    cmd("md", &["s"], ""),
    cmd("mr", &["d"], ""),
    cmd("wide", &["-"], "aim.key.fov"),
    cmd("tight", &["+", "="], ""),
    cmd("in", &["i"], "aim.rangein"),
    cmd("out", &["o"], "aim.rangeout"),
    cmd("clear", &["u"], "aim.rangeclear"),
    cmd("proof", &["v"], "aim.ab.button"),
    cmd("undo", &["ctrl-z"], "bench.key.undo"),
    cmd("frame-", &[","], "crop.key.frame"),
    cmd("frame+", &["."], ""),
    cmd("shot-", &["up"], "crop.key.shot"),
    cmd("shot+", &["down"], ""),
    cmd("split", &["c"], "shot.split"),
    cmd("join", &["delete"], "shot.join"),
    cmd("clip-", &["pageup"], "aim.key.clip"),
    cmd("clip+", &["pagedown"], ""),
    cmd("notvr", &["k"], "aim.notvr"),
    cmd("done", &["enter"], "aim.done"),
    cmd("later", &["escape"], "crop.later"),
];

type Field = (&'static str, (f64, f64), f64, fn(&Config) -> f64, fn(&mut Config, f64));

const NUMS: &[Field] = &[
    ("hfov", vr::FOV, 1.0, |c| c.h_fov, |c, v| c.h_fov = v),
    ("vfov", vr::FOV, 1.0, |c| c.v_fov_eff(), |c, v| c.v_fov = Some(v)),
    ("roll", (-180.0, 180.0), 1.0, |c| c.roll, |c, v| c.roll = v),
    ("lens", vr::LENS, 1.0, |c| c.ih_fov, |c, v| c.ih_fov = v),
];

impl AimView {
    pub fn new(clips: Vec<Clip>, fps: f64, window: &mut Window, cx: &mut Context<Self>) -> AimView {
        let (ask, looks) = mpsc::channel();
        let (ask_film, films) = mpsc::channel();
        let lanes: Arc<Lanes> = Arc::default();
        let (a, b) = (lanes.clone(), lanes.clone());
        if !cfg!(feature = "ui-lab") {
            std::thread::spawn(move || a.looks(&looks));
            std::thread::spawn(move || b.films(&films));
        }
        let mut a = AimView {
            focus: cx.focus_handle(),
            clips,
            idx: 0,
            t: 0.0,
            eye: None,
            burst: Vec::new(),
            round: None,
            film: Vec::new(),
            view: Slot::default(),
            pano: Slot::default(),
            cells: Vec::new(),
            proof: Slot::default(),
            proving: false,
            asking: None,
            stale: false,
            grab: None,
            past: Vec::new(),
            stepped: false,
            near: None,
            fps,
            again: None,
            backup: false,
            fresh: false,
            said: None,
            ask,
            ask_film,
            lanes,
        };
        window.focus(&a.focus, cx);
        a.open(0, window);
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(30)).await;
            if this.update_in(cx, |a, window, cx| a.pick_up(window, cx)).is_err() {
                return;
            }
        })
        .detach();
        a
    }

    fn clip(&self) -> &Clip {
        &self.clips[self.idx]
    }
    fn range(&self) -> (f64, f64) {
        self.clip().cfg.range(self.clip().dur_ms)
    }

    fn selected(&self) -> Config {
        let cfg = &self.clip().cfg;
        cfg.at(cfg.sample_time(self.t, self.fps))
    }

    fn stretch(&self) -> Option<(f64, f64)> {
        let (a, z) = self.range();
        if self.t < a || self.t >= z { return None; }
        let cfg = &self.clip().cfg;
        let i = cfg.index(cfg.sample_time(self.t, self.fps));
        let start = if i == 0 { a } else { a.max(cfg.shots[i-1].at_ms) };
        let end = cfg.shots.get(i).map_or(z, |s| s.at_ms.min(z));
        Some((start, end))
    }

    fn split_time(&self) -> Option<f64> {
        let (start, _) = self.stretch()?;
        let (a, z) = self.range();
        let frame = |ms: f64| ((ms - a) * self.fps / 1000.).round() as usize;
        let here = frame(self.t);
        if here == frame(start) || here >= frame(z) { return None; }
        let t = a + here as f64 / self.fps * 1000.;
        (t > a && t < z).then_some(t)
    }

    /// Move a split onto the hard cut next to it. The split was made at once,
    /// so whatever was done to its view in the meantime moves along.
    fn settle(&mut self, at: f64, cuts: &[f64]) {
        let (a, z) = self.range();
        let frame = |ms: f64| ((ms - a) * self.fps / 1000.).round() as usize;
        let shots = &self.clip().cfg.shots;
        let Some(i) = shots.iter().position(|s| s.at_ms == at) else { return self.seek(at) };
        let start = if i == 0 { a } else { shots[i - 1].at_ms.max(a) };
        let end = shots.get(i + 1).map_or(z, |s| s.at_ms.min(z));
        let marks = cuts.iter().map(|&c| frame(c)).filter(|&f| f > frame(start) && f < frame(end));
        let to = crate::boundaries::snap(frame(at), marks, self.fps, false);
        if to == frame(at) { return self.seek(at); }
        let to = a + to as f64 / self.fps * 1000.;
        let cfgs = self.past.iter_mut().map(|p| &mut p.1).chain([&mut self.clips[self.idx].cfg]);
        for s in cfgs.flat_map(|c| &mut c.shots).filter(|s| s.at_ms == at) {
            s.at_ms = to;
        }
        for p in self.past.iter_mut().filter(|p| p.1.shots.iter().any(|s| s.at_ms == to)) {
            p.0 = to;
        }
        self.keep();
        self.seek(to);
    }

    fn navigate(&mut self, next: bool) {
        let (a, z) = self.range();
        let cfg = &self.clip().cfg;
        let i = cfg.index(cfg.sample_time(self.t, self.fps));
        let to = if next {
            if self.t < a { a } else { cfg.shots.get(i).map_or(z, |s| s.at_ms) }
        } else {
            i.checked_sub(2).map_or(a, |k| cfg.shots[k].at_ms.max(a))
        };
        if to < z { self.seek(to); }
    }

    fn open(&mut self, idx: usize, window: &mut Window) {
        self.idx = idx;
        self.leave(window);
        (self.eye, self.round, self.grab) = (None, None, None);
        self.past.clear();
        self.stepped = false;
        self.proving = false;
        // a third of the way in: past the titles, and not yet the credits
        let (a, z) = self.range();
        self.t = a + (z - a) * 0.33;
        self.fetch_eye();
        self.fetch_film();
    }

    /// Give the window its textures back, and stop reading.
    pub fn leave(&mut self, window: &mut Window) {
        self.lanes.drop_all();
        for s in [&mut self.view, &mut self.pano, &mut self.proof] {
            s.put(None, window);
        }
        for mut c in self.cells.drain(..) {
            c.put(None, window);
        }
        self.burst.clear();
    }

    /// Ask for a picture instead of the one that was asked for last.
    fn look(&mut self, kind: Kind, ask: Ask) {
        (self.round, self.said, self.asking, self.near) = (None, None, Some(kind), None);
        let gen = self.lanes.look.fetch_add(1, Ordering::Relaxed) + 1;
        #[cfg(feature = "ui-lab")]
        self.lab_reply(gen, &ask);
        let _ = self.ask.send((gen, ask));
    }
    /// Whatever was asked for is not wanted any more.
    fn never_mind(&mut self) {
        self.lanes.look.fetch_add(1, Ordering::Relaxed);
        (self.said, self.asking, self.proving, self.stale) = (None, None, false, true);
    }
    fn fetch_eye(&mut self) {
        let t = self.clip().cfg.frame_time(self.t, self.fps);
        let ask = Ask::Eye { clip: self.clip().clone(), t, fps: self.fps };
        self.look(Kind::Eye, ask);
    }
    fn fetch_film(&mut self) {
        self.film = vec![None; FILM];
        let gen = self.lanes.film.fetch_add(1, Ordering::Relaxed) + 1;
        #[cfg(feature = "ui-lab")]
        for i in 0..FILM {
            self.lanes.put(gen, Got::Film(i, Some(self.lab_cell(i))));
        }
        let _ = self.ask_film.send((gen, self.clip().clone(), self.fps));
    }

    fn pick_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let got: Vec<(u64, Got)> = std::mem::take(&mut *self.lanes.got.lock().unwrap());
        if !got.is_empty() || self.round.is_some() {
            cx.notify();
        }
        let (look, film) = (self.lanes.look.load(Ordering::Relaxed), self.lanes.film.load(Ordering::Relaxed));
        for (gen, g) in got {
            if gen != if matches!(g, Got::Film(..)) { film } else { look } {
                continue;
            }
            if !matches!(g, Got::Film(..)) {
                self.asking = None;
            }
            match g {
                Got::Film(i, eye) => {
                    self.film[i] = Some(eye);
                    self.stale = true;
                }
                Got::Eye(eye) => {
                    let img = picture(eye.px.clone(), eye.w, eye.h);
                    self.pano.put(img, window);
                    self.eye = Some(eye);
                    (self.said, self.stale) = (None, true);
                }
                Got::Near(cuts) => self.near = Some((self.t, cuts)),
                Got::Burst(b) => {
                    (self.burst, self.round) = (b, Some(Instant::now()));
                    self.said = Some((t!("aim.st.burstlooping").into(), false));
                }
                Got::Proof(px) => {
                    self.proof.put(picture(px, VIEW.0, VIEW.1), window);
                    self.said = Some((t!("aim.st.abon").into(), false));
                }
                Got::Error(e) => self.said = Some((e.into(), true)),
            }
        }
        // not under a hand that is still turning the view
        if let Some((at, cuts)) = self.near.take_if(|_| self.grab.is_none()) {
            self.settle(at, &cuts);
        }
    }

    fn change(&mut self, step: bool, f: impl FnOnce(&mut Config)) {
        // Sliders and drags keep the shot they began on.
        let t = if step { self.t } else { self.past.last().map_or(self.t, |p| p.0) };
        let t = self.clip().cfg.sample_time(t, self.fps);
        self.modify(step, |cfg| cfg.edit(t, |c| {
            f(c);
            c.aim.yaw = (vr::wrap180(c.aim.yaw) * 1000.0).round() / 1000.0;
            c.aim.pitch = (c.aim.pitch.clamp(-90.0, 90.0) * 1000.0).round() / 1000.0;
        }));
    }

    fn modify(&mut self, step: bool, f: impl FnOnce(&mut Config)) {
        let was = self.clip().cfg.clone();
        if self.past.len() >= 200 { self.past.remove(0); }
        let relaid = was.layout.clone();
        let c = &mut self.clips[self.idx].cfg;
        f(c);
        if *c == was { return; }
        (c.touched, c.skip, c.pending) = (true, false, true);
        if step {
            self.past.push((self.t, was));
        }
        // ffmpeg's picture is of the aim before this one
        if self.proving {
            self.never_mind();
        }
        self.stale = true;
        let relaid = relaid != self.clip().cfg.layout;
        if step {
            self.keep();
        }
        if relaid {
            self.fetch_eye();
            self.fetch_film();
        }
    }

    fn keep(&mut self) -> bool {
        if self.again.is_some() { return true; }
        if !self.clips[self.idx].cfg.touched {
            self.clips[self.idx].cfg.pending = true;
        }
        let c = self.clip();
        if let Err(e) = vr::save(&c.sidecar, &c.cfg) {
            self.said = Some((format!("{e:#}").into(), true));
            return false;
        }
        true
    }

    fn turn(&mut self, yaw: f64, pitch: f64) {
        self.change(true, |c| {
            c.aim.yaw += yaw;
            c.aim.pitch += pitch;
        });
    }

    fn seek(&mut self, t: f64) {
        self.stepped = false;
        self.t = t.clamp(0.0, (self.clip().dur_ms - 1000. / self.fps).max(0.0));
        self.proving = false;
        self.fetch_eye();
    }

    fn mark(&mut self, start: bool) {
        let (a, z) = self.range();
        let (a, z) = if start { (self.t, z) } else { (a, self.t) };
        if z - a < vr::MIN_RANGE_MS {
            self.said = Some((t!("aim.st.rangeorder").into(), true));
        } else {
            self.modify(true, |c| c.range_ms = Some([a, z]));
            self.seek(self.t);
            self.fetch_film();
        }
    }

    fn answered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clips[self.idx].cfg.pending = false;
        if !self.keep() {
            self.clips[self.idx].cfg.pending = true;
            return;
        }
        cx.emit(Aimed::One(Box::new(self.clip().clone())));
        if self.idx + 1 < self.clips.len() {
            self.open(self.idx + 1, window);
        } else {
            cx.emit(Aimed::All);
        }
    }

    fn on_view(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let at_box = player::fit(b, VIEW.0 as f32 / VIEW.1 as f32);
        match t {
            Touch::Down { at, .. } => {
                let c = self.selected();
                self.grab = Some(Grab::View { yaw: c.aim.yaw, pitch: c.aim.pitch, x: at.x, y: at.y });
                self.past.push((self.t, self.clip().cfg.clone()));
            }
            Touch::Drag { at, .. } => {
                let Some(Grab::View { yaw, pitch, x, y }) = self.grab else { return };
                // the picture follows the hand, so the view turns against it
                let (w, h) = (f32::from(at_box.size.width) as f64, f32::from(at_box.size.height) as f64);
                let (dx, dy) = (f32::from(at.x - x) as f64 / w, f32::from(at.y - y) as f64 / h);
                self.change(false, |c| {
                    c.aim.yaw = yaw - dx * c.h_fov;
                    c.aim.pitch = pitch + dy * c.v_fov_eff();
                });
            }
            Touch::Up if matches!(self.grab, Some(Grab::View { .. })) => self.let_go(),
            Touch::Wheel { by, .. } => self.change(true, |c| {
                c.h_fov = (c.h_fov - 2.0 * by as f64).round().clamp(vr::FOV.0, vr::FOV.1)
            }),
            _ => return,
        }
        cx.notify();
    }

    fn let_go(&mut self) {
        self.grab = None;
        // a press that changed nothing is nothing to undo
        if self.past.last().map(|p| &p.1) == Some(&self.clip().cfg) {
            self.past.pop();
        } else {
            self.keep();
        }
    }

    fn on_pano(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let Some(eye) = &self.eye else { return };
        let at_box = player::fit(b, eye.w as f32 / eye.h as f32);
        let at = match t {
            Touch::Down { at, .. } => {
                self.grab = Some(Grab::Pano);
                self.past.push((self.t, self.clip().cfg.clone()));
                at
            }
            Touch::Drag { at, .. } if self.grab == Some(Grab::Pano) => at,
            Touch::Up if self.grab == Some(Grab::Pano) => { self.let_go(); cx.notify(); return; }
            _ => return,
        };
        let (u, v) = frac(at_box, at);
        let (yaw, pitch) = projector::aim_at(&self.clip().cfg, u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        self.change(false, |c| (c.aim.yaw, c.aim.pitch) = (yaw, pitch));
        cx.notify();
    }

    fn on_bar(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let dur = self.clip().dur_ms;
        match t {
            Touch::Down { at, .. } => {
                self.grab = Some(Grab::Bar);
                self.t = frac(b, at).0.clamp(0.0, 1.0) * dur;
            }
            Touch::Drag { at, .. } if self.grab == Some(Grab::Bar) => {
                self.t = frac(b, at).0.clamp(0.0, 1.0) * dur
            }
            // one frame per look, and the look is where the hand let go
            Touch::Up if self.grab == Some(Grab::Bar) => {
                self.grab = None;
                self.seek(self.t);
            }
            _ => return,
        }
        cx.notify();
    }

    fn on_num(&mut self, f: &'static Field, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let (name, (lo, hi), step, _, set) = *f;
        let to = |at| super::knobs::snap(lo + slid(b, at) * (hi - lo), lo, hi, step);
        match t {
            Touch::Down { clicks: 2, .. } => {
                self.grab = None;
                let d = Config::default();
                self.change(true, |c| match name {
                    "vfov" => c.v_fov = None,
                    "hfov" => c.h_fov = d.h_fov,
                    "roll" => c.roll = d.roll,
                    _ => c.ih_fov = d.ih_fov,
                });
            }
            Touch::Down { at, .. } if groove(b).contains(&at) => {
                self.past.push((self.t, self.clip().cfg.clone()));
                self.grab = Some(Grab::Num(name));
                self.change(false, |c| set(c, to(at)));
            }
            Touch::Drag { at, .. } if self.grab == Some(Grab::Num(name)) => self.change(false, |c| set(c, to(at))),
            Touch::Up if self.grab == Some(Grab::Num(name)) => self.let_go(),
            _ => return,
        }
        cx.notify();
    }

    fn redraw(&mut self, window: &mut Window) {
        let cfg = self.selected();
        let live = self.round.filter(|_| !self.burst.is_empty()).map(|t| {
            let i = (t.elapsed().as_secs_f64() * vr::BURST_FPS) as usize % self.burst.len();
            &self.burst[i]
        });
        let moving = live.is_some();
        let Some(eye) = live.or(self.eye.as_ref()) else { return };
        if !(self.stale || moving) {
            return;
        }
        let img = projector::project(&cfg, &eye.px, eye.w, eye.h, VIEW.0, VIEW.1);
        self.view.put(picture(img, VIEW.0, VIEW.1), window);
        if self.stale {
            self.cells.resize_with(FILM, Slot::default);
            let (a, z) = self.range();
            let timeline = &self.clips[self.idx].cfg;
            for (i, (cell, eye)) in self.cells.iter_mut().zip(&self.film).enumerate() {
                let ms = a + (z - a) * (i as f64 + 0.5) / FILM as f64;
                let cfg = timeline.at(timeline.sample_time(ms, self.fps));
                let img = eye.iter().flatten().next().map(|e| projector::project(&cfg, &e.px, e.w, e.h, CELL.0, CELL.1));
                cell.put(img.and_then(|i| picture(i, CELL.0, CELL.1)), window);
            }
        }
        self.stale = false;
    }
}

impl Screen for AimView {
    const CMDS: &'static [Cmd] = CMDS;
    fn focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        // a hand on the view or a slider finishes first: its undo entry says
        // which shot it is changing
        if self.grab.is_some_and(|g| g != Grab::Bar) { return; }
        match id {
            "burst" => {
                if self.round.take().is_some() {
                    (self.said, self.stale) = (None, true);
                } else if self.asking == Some(Kind::Burst) {
                    self.never_mind();
                } else if self.eye.is_some() && self.stretch().is_some() {
                    let t = self.clip().cfg.frame_time(self.t, self.fps);
                    let (_, end) = self.stretch().unwrap();
                    let n = ((end - t) * vr::BURST_FPS / 1000. + 1e-6).floor() as usize;
                    let ask = Ask::Burst { clip: self.clip().clone(), t, n: n.clamp(1, vr::BURST_N) };
                    self.look(Kind::Burst, ask);
                    self.proving = false;
                    self.said = Some((t!("aim.st.burstfetch").into(), false));
                }
            }
            "frame-" | "frame+" => {
                let a = self.range().0;
                let frame = ((self.t - a) * self.fps / 1000.).round() + if id == "frame+" { 1. } else { -1. };
                self.seek(a + frame * 1000. / self.fps);
                self.stepped = true;
            }
            "shot-" | "shot+" => self.navigate(id == "shot+"),
            "split" => {
                if let Some(t) = self.split_time() {
                    let exact = self.stepped;
                    self.seek(t);
                    self.modify(true, |c| c.split(t));
                    if !exact {
                        let ask = Ask::Near { clip: self.clip().clone(), t, fps: self.fps };
                        self.look(Kind::Near, ask);
                    }
                }
            }
            "join" => {
                if let Some((start, _)) = self.stretch().filter(|s| s.0 > self.range().0) {
                    self.modify(true, |c| c.join(start));
                    self.seek(start);
                }
            }
            "sec-" => self.seek(self.t - 1000.0),
            "sec+" => self.seek(self.t + 1000.0),
            "ten-" => self.seek(self.t - 10_000.0),
            "ten+" => self.seek(self.t + 10_000.0),
            "mu" => self.turn(0.0, 2.0),
            "md" => self.turn(0.0, -2.0),
            "ml" => self.turn(-2.0, 0.0),
            "mr" => self.turn(2.0, 0.0),
            "wide" => self.change(true, |c| c.h_fov = (c.h_fov + 5.0).min(vr::FOV.1)),
            "tight" => self.change(true, |c| c.h_fov = (c.h_fov - 5.0).max(vr::FOV.0)),
            "in" => self.mark(true),
            "out" => self.mark(false),
            "clear" => {
                self.modify(true, |c| c.range_ms = None);
                self.seek(self.t);
                self.fetch_film();
            }
            "proof" => {
                if self.proving {
                    self.never_mind();
                } else if let Some(eye) = self.eye.clone().filter(|_| !matches!(self.asking, Some(Kind::Eye | Kind::Near))) {
                    let ask = Ask::Proof { eye, cfg: self.selected() };
                    self.look(Kind::Proof, ask);
                    self.proving = true;
                    self.said = Some((t!("aim.st.abrendering").into(), false));
                    self.proof.put(None, window);
                }
            }
            "undo" => {
                if let Some((t, c)) = self.past.pop() {
                    let now = &self.clip().cfg;
                    let relaid = c.layout != now.layout;
                    let refilm = relaid || c.range_ms != now.range_ms;
                    self.clips[self.idx].cfg = c;
                    self.said = None;
                    if self.proving {
                        self.never_mind();
                    }
                    self.stale = true;
                    self.seek(t);
                    if refilm {
                        self.fetch_film();
                    }
                    self.keep();
                }
            }
            "clip-" if self.idx > 0 => self.open(self.idx - 1, window),
            "clip+" if self.idx + 1 < self.clips.len() => self.open(self.idx + 1, window),
            "notvr" if self.again.is_none() => {
                let c = &mut self.clips[self.idx].cfg;
                (c.skip, c.touched) = (true, true);
                self.answered(window, cx);
            }
            "done" => {
                let c = &mut self.clips[self.idx].cfg;
                (c.skip, c.touched) = (false, true);
                self.answered(window, cx);
            }
            "later" => {
                if self.again.is_some() || self.keep() {
                    cx.emit(Aimed::Later);
                }
            }
            _ => {}
        }
    }
}

impl Render for AimView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sk = Skin::now(window, cx);
        self.redraw(window);
        if self.round.is_some() {
            window.request_animation_frame();
        }
        let cfg = self.selected();
        let me = cx.entity();
        let proof = self.proving && self.proof.0.is_some();
        let img = if proof { self.proof.0.clone() } else { self.view.0.clone() };
        let overlay = sk.clone();
        let view = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let at = player::fit(b, VIEW.0 as f32 / VIEW.1 as f32);
            let Some(img) = img else { return };
            player::show(window, cx, at, img);
            let c = at.center();
            // The dark rim follows the same edges as the two bright arms.
            let bars = [centered(&overlay, c, 18.0, 2.0), centered(&overlay, c, 2.0, 18.0)];
            for bar in bars {
                window.paint_quad(fill(bar.dilate(overlay.snap(px(1.0))), overlay.shade));
            }
            for bar in bars {
                window.paint_quad(fill(bar, overlay.hi_bright));
            }
        };
        let (img, line) = (self.pano.0.clone(), projector::outline(&cfg));
        let (ratio, ink, rim) = (self.eye.as_ref().map_or(1.0, |e| e.w as f32 / e.h as f32), sk.warn, sk.shade);
        let pano = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let at = player::fit(b, ratio);
            let Some(img) = img else { return };
            player::show(window, cx, at, img);
            // a viewport across the seam of a full sphere would draw a line
            // straight through the picture: its pieces are drawn apart
            for (wide, ink) in [(px(4.0), rim), (px(2.0), ink)] {
                let mut path = PathBuilder::stroke(wide);
                let mut last: Option<f64> = None;
                for &(u, v) in line.iter().chain(line.first()) {
                    let p = point(at.origin.x + at.size.width * u as f32, at.origin.y + at.size.height * v as f32);
                    match last {
                        Some(l) if (u - l).abs() < 0.5 => path.line_to(p),
                        _ => path.move_to(p),
                    }
                    last = Some(u);
                }
                if let Ok(p) = path.build() {
                    window.paint_path(p, ink);
                }
            }
        };
        let ((a, z), dur, t, sk2) = (self.range(), self.clip().dur_ms.max(1.0), self.t, sk.clone());
        let marks: Vec<_> = self.clip().cfg.shots.iter().map(|s| s.at_ms).filter(|&m| m > a && m < z).collect();
        let has_cuts = !marks.is_empty();
        let stretch = self.stretch();
        let bar = move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let x = |t: f64| b.origin.x + b.size.width * (t / dur) as f32;
            let mut q = |x: Pixels, w: Pixels, c: Rgba| {
                window.paint_quad(fill(Bounds::new(point(x, b.origin.y), size(w, b.size.height)), c));
            };
            q(b.origin.x, b.size.width, sk2.shade);
            q(x(a), x(z) - x(a), fade(sk2.hi_dim, 0.7));
            if let Some((start, end)) = stretch {
                q(x(start), x(end) - x(start), fade(sk2.hi_bright, 0.25));
            }
            let tick = sk2.snap(px(1.0)).max(sk2.hair());
            for &m in &marks { q(x(m), tick, sk2.hi_bright); }
            marker(window, &sk2, b, x(t) + tick / 2.0, px(3.0), sk2.hi_bright);
        };

        let past = projector::past_edge(&cfg);
        let mut film = div().flex().flex_none().h(px(96.0)).gap(px(4.0)).p(px(4.0));
        for i in 0..FILM {
            let img = self.cells.get(i).and_then(|c| c.0.clone());
            const LAMPS: [&str; FILM] = ["film0", "film1", "film2", "film3", "film4", "film5", "film6", "film7"];
            let coming = self.film.get(i).is_some_and(|c| c.is_none())
                .then(|| div().absolute().left(px(GAP)).right(px(GAP)).top(px(28.0)).child(super::demo::wait(LAMPS[i], Duration::from_millis(250), &sk, cx)));
            let at = a + (z - a) * (i as f64 + 0.5) / FILM as f64;
            let sk3 = sk.clone();
            film = film.child(
                sk.well().measured(("cell", i)).flex_1().h_full().cursor_pointer()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.seek(at);
                        cx.notify();
                    }))
                    .child(
                        gpui::canvas(
                            |_, _, _| {},
                            move |b: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
                                if let Some(img) = img {
                                    // over its time, not under it
                                    let above = size(b.size.width, b.size.height - px(20.0));
                                    player::show(window, cx, player::fit(Bounds::new(b.origin, above), 16.0 / 9.0), img);
                                }
                                let foot = point(b.origin.x + px(4.0), b.origin.y + b.size.height - px(10.0));
                                print(&sk3, clock(at, 0), foot, sk3.hi_bright, TextAlign::Left, window, cx);
                            },
                        )
                        .size_full(),
                    )
                    .children(coming),
            );
        }

        // the long words get the whole width, the short ones a row with a name
        type Pick = (&'static str, bool, &'static [&'static str], fn(&Config) -> &str, fn(&mut Config, &str));
        const PICKS: [Pick; 2] = [
            ("layout", false, &["sbs", "tb", "mono"], |c| &c.layout, |c, s| c.layout = s.into()),
            ("proj", true, &["hequirect", "fisheye", "equirect"], |c| &c.projection, |c, s| c.projection = s.into()),
        ];
        let mut rack = div().measured("rack").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(GAP));
        for (name, short, opts, get, set) in PICKS {
            let row = sk.choice(
                name,
                Some(if short { FIELD } else { FULL }),
                opts.iter().map(|o| (*o, crate::lang::t(&format!("aim.{name}.{o}")).into())),
                opts.iter().position(|o| get(&cfg) == *o),
                cx,
                move |v: &mut Self, o: &'static str, _, _| v.change(true, |c| set(c, o)),
            );
            let name = sk.label(crate::lang::t(&format!("aim.{name}")));
            rack = rack.child(if short {
                div().flex().flex_none().items_center().gap(px(GAP)).child(name.w(px(NAME)).flex_none()).child(row.flex_1().min_w_0())
            } else {
                div().flex().flex_col().flex_none().gap(px(4.0)).child(name).child(row.w_full())
            });
        }
        for f in NUMS {
            if f.0 == "lens" && cfg.projection != "fisheye" {
                continue;
            }
            let (name, (lo, hi), _, get, _) = *f;
            let v = get(&cfg);
            let (share, sk3) = (((v - lo) / (hi - lo)) as f32, sk.clone());
            let auto = name == "vfov" && cfg.v_fov.is_none();
            let words = if auto { format!("{v:.0}° {}", t!("aim.auto")) } else { format!("{v:.0}°") };
            let ink = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                slider(&sk3, b, share, false, words, window, cx);
            };
            rack = rack.child(
                div().flex().items_center().gap(px(GAP))
                    .child(sk.label(crate::lang::t(&format!("aim.{name}"))).w(px(NAME)))
                    .child(sk.reach(div().measured(name), Vec::new())
                        .on_key_down(cx.listener(move |v: &mut Self, e: &KeyDownEvent, _, cx| {
                            let (_, (lo, hi), step, get, set) = *f;
                            let d = match e.keystroke.key.as_str() {
                                "left" => -step,
                                "right" => step,
                                _ => return,
                            };
                            v.change(true, |c| set(c, super::knobs::snap(get(c) + d, lo, hi, step)));
                            cx.stop_propagation();
                            cx.notify();
                        }))
                        .flex_1().h(px(CTL)).cursor_pointer().child(
                        surface(name, &me, false, ink, move |v, t, b, _, cx| v.on_num(f, t, b, cx)).size_full(),
                    )),
            );
        }

        let many = self.clips.len() > 1;
        let head = div().flex().flex_none().items_center().gap(px(GAP)).px(px(PAD)).h(px(BAR))
            .when(many, |d| {
                d.child(sk.sign("clip-", Mark::Left, Tone::Plain).on_click(act(cx, "clip-")).tooltip(hint::<Self>("clip-", t!("aim.prevclip"))))
                    .child(sk.label(format!("{}/{}", self.idx + 1, self.clips.len())))
                    .child(sk.sign("clip+", Mark::Right, Tone::Plain).on_click(act(cx, "clip+")).tooltip(hint::<Self>("clip+", t!("aim.nextclip"))))
            })
            .child(sk.bold(sk.text(self.clip().name.clone())).flex_1().min_w_0().overflow_hidden().text_ellipsis())
            .children(stretch.map(|(start,end)| sk.number(format!("{} – {}", clock(start, 2), clock(end, 2)))))
            .child(sk.label(t!("aim.angles", yaw = format!("{:.1}", cfg.aim.yaw), pitch = format!("{:.1}", cfg.aim.pitch))).text_color(sk.ink_soft));
        let toggle = |on| if on { Tone::On } else { Tone::Plain };
        let split = self.split_time().is_some();
        let join = stretch.is_some_and(|s| s.0 > a);
        let mut row = div().flex().flex_wrap().flex_none().items_center().gap_x(px(5.)).gap_y(px(4.)).px(px(PAD))
            .py(px((BAR - CTL) / 2.)).min_h(px(BAR))
            .child(sk.digits(super::running_clock(self.t, 2, dur), 20.0))
            .child(sk.button("burst", (Icon::Play, t!("aim.burst")), if stretch.is_none() { Tone::Off } else { toggle(self.round.is_some() || self.asking == Some(Kind::Burst)) }).on_click(act(cx, "burst")).tooltip(hint::<Self>("burst", t!("aim.burst.title"))))
            .child(sk.sign("split", Icon::Split, if split { Tone::Plain } else { Tone::Off }).w(px(32.))
                .when(split, |d| d.on_click(act(cx, "split"))).tooltip(hint::<Self>("split", t!("shot.split"))))
            .children(has_cuts.then(|| sk.sign("join", Icon::Join, if join { Tone::Plain } else { Tone::Off }).w(px(32.))
                .when(join, |d| d.on_click(act(cx, "join"))).tooltip(hint::<Self>("join", t!("shot.join")))))
            .children((!self.past.is_empty()).then(|| sk.sign("undo", Icon::Undo, Tone::Plain).w(px(32.))
                .on_click(act(cx, "undo")).tooltip(hint::<Self>("undo", t!("bench.key.undo")))))
            .child(sk.sign("in", Icon::Start, Tone::Plain).w(px(32.)).on_click(act(cx, "in")).tooltip(hint::<Self>("in", t!("aim.rangein"))))
            .child(sk.sign("out", Icon::End, Tone::Plain).w(px(32.)).on_click(act(cx, "out")).tooltip(hint::<Self>("out", t!("aim.rangeout"))));
        if cfg.range_ms.is_some() {
            row = row.child(sk.sign("clear", Icon::Whole, Tone::Plain).w(px(32.)).on_click(act(cx, "clear")).tooltip(hint::<Self>("clear", t!("aim.rangeclear"))));
        }
        row = row
            .child(sk.button("proof", (Icon::Eye, t!("aim.ab.button")), toggle(self.proving)).on_click(act(cx, "proof")).tooltip(hint::<Self>("proof", t!("aim.ab.button.title"))));
        // over the picture, where a whole sentence fits
        let said = self.said.as_ref().map(|(s, bad)| super::snack(&sk, s.clone(), None).when(*bad, |d| d.border_color(sk.danger))
            .children(self.asking.map(|_| div().w(px(80.0)).flex_none().child(super::demo::wait("aim", Duration::ZERO, &sk, cx)))));
        // the frame looked for: what is there stays under it until it comes
        let coming = matches!(self.asking, Some(Kind::Eye | Kind::Near)).then(|| super::demo::awaited("eye", &sk, cx));
        let warning = (past > 0.005).then(|| {
            sk.prose(t!("aim.pastedge", pct = format!("{:.0}", past * 100.0)))
                .measured("past-edge").text_color(sk.warn).flex_none().mx(px(PAD)).mb(px(GAP))
        });
        let changed = self.again.as_ref().is_some_and(|was| was.key(self.fps) != self.clip().cfg.key(self.fps));
        let body = div().flex().size_full()
            .child(
                div().flex().flex_col().flex_1().min_w_0()
                    .child(head)
                    .child(sk.well().relative().flex_1().min_h_0().p(px(PAD)).cursor_grab()
                        .child(surface("viewport", &me, true, view, |v, t, b, _, cx| v.on_view(t, b, cx)).size_full())
                        .children(coming)
                        .children(said))
                    .child(row)
                    .children(warning)
                    .child(sk.well().h(px(CTL)).flex_none().cursor_pointer()
                        .child(surface("scrub", &me, false, bar, |v, t, b, _, cx| v.on_bar(t, b, cx)).size_full()))
                    .child(film),
            )
            .child(
                sk.plate().flex().flex_col().flex_none().w(px(SIDE)).p(px(PAD)).gap(px(PAD))
                    .child(sk.title(t!("aim.title")).text_color(sk.hi_bright))
                    .child(sk.prose(t!("aim.hint")))
                    .child(sk.well().h(px(SCREEN)).flex_none().cursor_crosshair()
                        .child(surface("panorama", &me, false, pano, |v, t, b, _, cx| v.on_pano(t, b, cx)).size_full()))
                    .child(rack)
                    .children(cfg.aspect_warning().map(|w| sk.prose(w).text_color(sk.warn)))
                    .children((changed && (self.fresh || self.backup)).then(|| {
                        div().flex().flex_col().flex_none()
                            .children(self.fresh.then(|| sk.prose(t!("shot.fresh")).text_color(sk.warn)))
                            .children(self.backup.then(|| sk.prose(t!("shot.backup")).text_color(sk.warn)))
                    }))
                    .children(self.again.is_none().then(|| {
                        div().flex().flex_wrap().flex_none().mx(px(-GAP)).justify_between()
                            .child(sk.quiet("notvr", (Icon::Screen, t!("aim.notvr")))
                                .on_click(act(cx, "notvr")).tooltip(hint::<Self>("notvr", t!("aim.notvr.title"))))
                            .child(sk.quiet("later", (Icon::Clock, t!("crop.later"))).on_click(act(cx, "later")))
                    }))
                    .child(super::draft_actions(&sk, cx, self.again.is_some(), t!("aim.done"))),
            );
        frame(self, &sk, cx, body)
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/aim.rs");
