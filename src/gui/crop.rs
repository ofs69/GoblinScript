//! The crop check: each shot's rect on the picture, and hands to move it.

use super::Measured;
use std::time::Duration;

use gpui::{
    div, fill, point, prelude::*, rgb, rgba, size, App, Bounds, Context, EventEmitter, FocusHandle,
    Pixels, Rgba, ScrollStrategy, UniformListScrollHandle, Window,
};

use super::player::{self, Player, Reel};
use super::skin::{cmd, fade, paint, px, BAR, CTL, Cmd, Icon, GAP, Mark, PAD, SIDE, Skin, Tone};
use super::surface::{frac, marker, surface, Touch};
use super::{act, clock, frame, hint, Screen};
use crate::autocrop::{Rect, IDENTITY, MIN_SIDE_FRAC};
use crate::cropedit::{Answer, Ask, Editor};
use crate::t;

pub enum Cropped {
    /// Draft with the rects as they stand.
    Done,
    /// That, and no more questions: the goblins' own crops for the others.
    Rest,
    /// Not now.
    Later,
}

#[derive(Clone, Copy)]
enum Grab {
    /// The rect as it was, and where it was taken hold of.
    Move(Rect, (f64, f64)),
    /// The corner that stays where it is: right and bottom, or not.
    Corner(Rect, bool, bool),
    Bar,
}

struct Undo {
    frame: usize,
    segs: Vec<(usize, Rect)>,
    hand: Vec<bool>,
}

pub struct Crop {
    past: Vec<Undo>,
    dragging: Option<usize>,
    stepped: bool,
    pub backup: bool,
    pub checkpoint: Option<Box<dyn Fn(crate::autocrop::Plan)>>,
    focus: FocusHandle,
    pub ask: Ask,
    ed: Editor,
    player: Option<Player>,
    dims: Option<(usize, usize)>,
    error: Option<String>,
    grab: Option<Grab>,
    round: bool,
    goblin: bool,
    shape: bool,
    list: UniformListScrollHandle,
    shot: usize,
    /// It has been left.
    gone: bool,
    /// How many other crops wait for a check, for the way past all of them.
    pub others: usize,
    /// It is the crop of a finished script: left alone, nothing happens.
    pub again: bool,
}

impl EventEmitter<Cropped> for Crop {}

const CMDS: &[Cmd] = &[
    cmd("split", &["c"], "shot.split"),
    cmd("join", &["delete"], "shot.join"),
    cmd("undo", &["ctrl-z"], "bench.key.undo"),
    cmd("play", &["space"], "crop.key.play"),
    cmd("frame-", &["left"], "crop.key.frame"),
    cmd("frame+", &["right"], ""),
    cmd("sec-", &["shift-left"], "cmd.second"),
    cmd("sec+", &["shift-right"], ""),
    cmd("shot-", &["up", "alt-up"], "crop.key.shot"),
    cmd("shot+", &["down", "alt-down"], ""),
    cmd("mu", &["w"], "crop.key.move"),
    cmd("ml", &["a"], ""),
    cmd("md", &["s"], ""),
    cmd("mr", &["d"], ""),
    cmd("grow", &["+", "="], "crop.key.size"),
    cmd("shrink", &["-"], ""),
    cmd("loop", &["l"], "crop.loop"),
    cmd("goblin", &["g"], "crop.gview"),
    cmd("shape", &["k"], "crop.lock"),
    cmd("auto", &["r"], "crop.auto"),
    cmd("autoall", &["shift-r"], "crop.autoall"),
    cmd("all", &["e"], "crop.all"),
    cmd("done", &["enter"], "crop.done"),
    cmd("rest", &["ctrl-enter"], "crop.rest.key"),
    cmd("later", &["escape"], "crop.later"),
];

/// Darken what the rect leaves out, and outline it.
pub fn mask(window: &mut Window, sk: &Skin, at: Bounds<Pixels>, r: (f32, f32, f32, f32), line: Rgba) -> Bounds<Pixels> {
    // All four strokes and handles use the same painted corners. Keep the
    // unrounded rectangle for editing and for the video itself.
    let x = sk.snap(at.left() + at.size.width * r.0);
    let y = sk.snap(at.top() + at.size.height * r.1);
    let w = sk.snap(at.left() + at.size.width * (r.0 + r.2)) - x;
    let h = sk.snap(at.top() + at.size.height * (r.1 + r.3)) - y;
    let (right, foot) = (at.origin.x + at.size.width, at.origin.y + at.size.height);
    let mut q = |x: Pixels, y: Pixels, w: Pixels, h: Pixels, c: Rgba| {
        window.paint_quad(fill(Bounds::new(point(x, y), size(w.max(px(0.0)), h.max(px(0.0)))), c));
    };
    let dark = rgba(0x000000a8);
    q(at.origin.x, at.origin.y, at.size.width, y - at.origin.y, dark);
    q(at.origin.x, y + h, at.size.width, foot - y - h, dark);
    q(at.origin.x, y, x - at.origin.x, h, dark);
    q(x + w, y, right - x - w, h, dark);
    // dark inside bright: one of the two shows on any picture
    let stroke = sk.snap(px(2.0));
    for (t, c) in [(stroke + sk.snap(px(1.0)), rgb(paint::WELL)), (stroke, line)] {
        q(x, y, w, t, c);
        q(x, y + h - t, w, t, c);
        q(x, y, t, h, c);
        q(x + w - t, y, t, h, c);
    }
    Bounds::new(point(x, y), size(w, h))
}

impl Crop {
    pub fn new(ask: Ask, window: &mut Window, cx: &mut Context<Self>) -> Crop {
        window.focus(&cx.focus_handle(), cx);
        let c = Crop {
            focus: cx.focus_handle(),
            ed: Editor::new(&ask.plan),
            player: None,
            dims: None,
            error: None,
            grab: None,
            round: false,
            past: vec![],
            dragging: None,
            stepped: false,
            backup: false,
            checkpoint: None,
            goblin: false,
            shape: true,
            list: UniformListScrollHandle::new(),
            shot: usize::MAX,
            gone: false,
            others: 0,
            again: false,
            ask,
        };
        window.focus(&c.focus, cx);
        // ffprobe takes as long as it takes, and the window does not wait for it
        let video = c.ask.video.clone();
        #[cfg(feature = "ui-lab")]
        let dims = cx.background_spawn(async move { super::lab::dims(&video) });
        #[cfg(not(feature = "ui-lab"))]
        let dims = cx.background_spawn(async move { crate::ffmpeg::dims(&video) });
        cx.spawn(async move |this, cx| {
            let dims = dims.await;
            let _ = this.update(cx, |c: &mut Crop, cx| {
                match dims {
                    // it was left before the answer came
                    Ok(_) if c.gone => {}
                    Ok(dims) => {
                        let reel = Reel {
                            video: c.ask.video.clone(),
                            sound: None,
                            dur_ms: c.ask.dur_ms,
                            fps: c.ask.fps,
                        };
                        c.dims = Some(dims);
                        let mut p = Player::open(reel, dims, false);
                        p.play(true);
                        c.player = Some(p);
                    }
                    Err(e) => c.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            // playback draws itself; this is for a decoder that gave up
            let ok = this.update(cx, |c, cx| {
                let e = c.player.as_ref().and_then(|p| p.error());
                if e.is_some() && c.error.is_none() {
                    c.error = e.map(|e| e.to_string());
                    cx.notify();
                }
            });
            if ok.is_err() {
                return;
            }
        })
        .detach();
        c
    }

    pub fn answer(&self) -> Answer {
        self.ed.finish()
    }
    pub fn redraft(&self) -> bool {
        self.ed.redraft(self.dims)
    }
    pub fn changed(&self) -> bool {
        self.ed.changed()
    }
    pub fn leave(&mut self, window: &mut Window) {
        self.gone = true;
        if let Some(mut p) = self.player.take() {
            p.close(window);
        }
    }

    fn at(&self) -> usize {
        self.player.as_ref().map_or(0, |p| self.ed.shot_at(p.frame() as usize))
    }
    /// A shot's own stretch, in milliseconds.
    fn stretch(&self, i: usize) -> (f64, f64) {
        let ms = |f: usize| f as f64 * 1000.0 / self.ask.fps;
        let end = self.ed.segs.get(i + 1).map_or(self.ask.dur_ms, |s| ms(s.0));
        (ms(self.ed.segs[i].0), end)
    }
    fn follow_shot(&mut self) {
        let shot = self.at();
        if shot != self.shot {
            self.shot = shot;
            self.list.scroll_to_item(shot, ScrollStrategy::Nearest);
        }
    }
    // A deliberate seek chooses the shot to loop before playback can wrap it.
    fn seek(&mut self, t: f64) {
        let Some(p) = &mut self.player else { return };
        self.stepped = false;
        p.seek(t);
        self.follow_shot();
    }
    fn go(&mut self, i: usize) {
        let i = i.min(self.ed.segs.len().saturating_sub(1));
        self.seek(self.stretch(i).0 + 1.0);
    }
    fn rect(&self) -> Rect {
        self.ed.segs.get(self.at()).map_or(IDENTITY, |s| s.1)
    }
    fn remember(&mut self) {
        let frame = self.player.as_ref().map_or(0, |p| p.frame() as usize);
        if self.past.len() == 200 { self.past.remove(0); }
        self.past.push(Undo { frame, segs: self.ed.segs.clone(), hand: self.ed.hand.clone() });
    }

    fn finish_edit(&mut self) {
        if self.past.last().is_some_and(|u| u.segs == self.ed.segs) {
            self.past.pop();
        } else {
            self.save();
        }
    }

    fn save(&self) {
        if let Some(checkpoint) = &self.checkpoint {
            match self.ed.finish() {
                Answer::Edited(p) => checkpoint(p),
                Answer::Keep => checkpoint(self.ask.plan.clone()),
                Answer::Park => unreachable!(),
            }
        }
    }

    fn pause_at(&mut self, frame: usize) {
        if let Some(p) = &mut self.player {
            p.play(false);
            self.seek(frame as f64 / self.ask.fps * 1000.);
        }
    }

    fn draw(&mut self, r: Rect) {
        let i = self.dragging.unwrap_or_else(|| self.at());
        self.ed.set(i, r);
    }
    /// Another size about the same centre.
    fn size(&mut self, by: f64) {
        let (x, y, w, h) = self.rect();
        let (w2, h2) = ((w + by).clamp(MIN_SIDE_FRAC, 1.0), (h + by).clamp(MIN_SIDE_FRAC, 1.0));
        self.draw((x + (w - w2) / 2.0, y + (h - h2) / 2.0, w2, h2));
    }
    fn slide(&mut self, dx: f64, dy: f64) {
        let (x, y, w, h) = self.rect();
        self.draw((x + dx, y + dy, w, h));
    }

    fn on_picture(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let Some(p) = &self.player else { return };
        let at_box = player::fit(b, p.aspect());
        let r = self.rect();
        match t {
            Touch::Down { at, .. } => {
                if self.goblin {
                    return;
                }
                let (x, y) = frac(at_box, at);
                // a corner within reach of the pointer, or the inside
                let near = 14.0 / f32::from(at_box.size.width).max(1.0) as f64;
                let near_y = near * f32::from(at_box.size.width) as f64 / f32::from(at_box.size.height).max(1.0) as f64;
                let on = |cx_: f64, cy: f64| (x - cx_).abs() < near && (y - cy).abs() < near_y;
                self.grab = [(false, false), (true, false), (false, true), (true, true)]
                    .into_iter()
                    .find(|(rt, ft)| on(r.0 + if *rt { r.2 } else { 0.0 }, r.1 + if *ft { r.3 } else { 0.0 }))
                    .map(|(rt, ft)| Grab::Corner(r, rt, ft))
                    .or_else(|| {
                        let inside = x > r.0 && x < r.0 + r.2 && y > r.1 && y < r.1 + r.3;
                        // a rect that fills the frame has nowhere to go, so a
                        // drag on it means "make it smaller, here"
                        (inside && r != IDENTITY).then_some(Grab::Move(r, (x, y)))
                    });
                if self.grab.is_some() || r == IDENTITY {
                    self.remember();
                    self.dragging = Some(self.at());
                }
                if self.grab.is_none() && r == IDENTITY {
                    let (s, k) = (MIN_SIDE_FRAC, MIN_SIDE_FRAC / 2.0);
                    self.draw((x - k, y - k, s, s));
                    self.grab = Some(Grab::Move(self.rect(), (x, y)));
                }
            }
            Touch::Drag { at, shift } => {
                let (x, y) = frac(at_box, at);
                match self.grab {
                    Some(Grab::Move(r0, (gx, gy))) => self.draw((r0.0 + x - gx, r0.1 + y - gy, r0.2, r0.3)),
                    Some(Grab::Corner(r0, rt, ft)) => {
                        let (ax, ay) = (
                            if rt { r0.0 } else { r0.0 + r0.2 },
                            if ft { r0.1 } else { r0.1 + r0.3 },
                        );
                        let room = |anchor: f64, far: bool| if far { 1.0 - anchor } else { anchor };
                        let mut w = (if rt { x - ax } else { ax - x }).clamp(MIN_SIDE_FRAC, room(ax, rt).max(MIN_SIDE_FRAC));
                        let mut h = (if ft { y - ay } else { ay - y }).clamp(MIN_SIDE_FRAC, room(ay, ft).max(MIN_SIDE_FRAC));
                        if self.shape != shift {
                            w = w.max(h).min(room(ax, rt)).min(room(ay, ft)).max(MIN_SIDE_FRAC);
                            h = w;
                        }
                        self.draw((if rt { ax } else { ax - w }, if ft { ay } else { ay - h }, w, h));
                    }
                    _ => return,
                }
            }
            Touch::Up => {
                if matches!(self.grab, Some(Grab::Bar) | None) {
                    return;
                }
                self.grab = None;
                self.dragging = None;
                self.finish_edit();
            }
            Touch::Wheel { by, .. } => {
                self.remember();
                self.size(-0.02 * by as f64);
                self.finish_edit();
            }
            Touch::Menu { .. } => {
                let i = self.at();
                self.remember();
                self.ed.auto(i);
                self.finish_edit();
            }
            Touch::Middle { .. } => return,
        }
        cx.notify();
    }

    fn on_bar(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let dur = self.ask.dur_ms;
        let to = match t {
            Touch::Down { at, .. } => {
                self.grab = Some(Grab::Bar);
                at
            }
            Touch::Drag { at, .. } if matches!(self.grab, Some(Grab::Bar)) => at,
            Touch::Up if matches!(self.grab, Some(Grab::Bar)) => {
                self.grab = None;
                return;
            }
            _ => return,
        };
        self.seek(frac(b, to).0.clamp(0.0, 1.0) * dur);
        cx.notify();
    }
}

impl Screen for Crop {
    const CMDS: &'static [Cmd] = CMDS;
    fn focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn run(&mut self, id: &str, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let shot = self.at();
        const STEP: f64 = 0.02;
        if self.dragging.is_some() { return; }
        let edit = matches!(id, "mu" | "md" | "ml" | "mr" | "grow" | "shrink" | "auto" | "autoall" | "all" | "join" | "split");
        if edit { self.remember(); }
        match (id, &mut self.player) {
            ("split", Some(p)) => {
                let frame = p.frame() as usize;
                if frame != self.ed.segs[shot].0 {
                    // detected cuts are boundaries already: only a dropped one
                    // inside this shot can be what was meant
                    let end = self.ed.segs.get(shot + 1).map_or(usize::MAX, |s| s.0);
                    let marks = self.ed.faint().filter(|&f| f > self.ed.segs[shot].0 && f < end);
                    let to = crate::boundaries::snap(frame, marks, self.ask.fps, self.stepped);
                    self.ed.split(to);
                    self.pause_at(to);
                }
            }
            ("join", Some(p)) if shot > 0 && !self.ed.locked(shot) => {
                p.play(false);
                self.ed.join(shot);
                self.follow_shot();
            }
            ("undo", _) => {
                if let Some(u) = self.past.pop() {
                    self.ed.segs = u.segs;
                    self.ed.hand = u.hand;
                    self.pause_at(u.frame);
                    self.save();
                }
            }
            ("play", Some(p)) => { self.stepped = false; p.toggle(); }
            ("frame-" | "frame+", Some(p)) => {
                self.stepped = true;
                p.step(if id == "frame+" { 1 } else { -1 });
                self.follow_shot();
            }
            ("sec-" | "sec+", Some(p)) => {
                let t = p.now() + if id == "sec+" { 1000.0 } else { -1000.0 };
                self.seek(t);
            }
            ("shot-", _) => self.go(shot.saturating_sub(1)),
            ("shot+", _) => self.go(shot + 1),
            ("mu", _) => self.slide(0.0, -STEP),
            ("md", _) => self.slide(0.0, STEP),
            ("ml", _) => self.slide(-STEP, 0.0),
            ("mr", _) => self.slide(STEP, 0.0),
            ("grow", _) => self.size(STEP),
            ("shrink", _) => self.size(-STEP),
            ("loop", _) => self.round = !self.round,
            ("goblin", _) => self.goblin = !self.goblin,
            ("shape", _) => self.shape = !self.shape,
            ("auto", _) => self.ed.auto(shot),
            ("autoall", _) => self.ed.auto_all(),
            ("all", _) => {
                let r = self.rect();
                self.ed.set_all(r);
            }
            ("done", _) => cx.emit(Cropped::Done),
            ("rest", _) if self.others > 0 => cx.emit(Cropped::Rest),
            ("later", _) => cx.emit(Cropped::Later),
            _ => {}
        }
        if edit { self.finish_edit(); }
    }
}

impl Render for Crop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sk = Skin::now(window, cx);
        let shot = self.at();
        // round and round the same shot while its rect is being judged
        if self.round && shot != self.shot && self.shot < self.ed.segs.len() {
            let (a, z) = self.stretch(self.shot);
            if let Some(p) = self.player.as_mut().filter(|p| p.playing()) {
                if (p.now() - z).abs() < 250.0 && z - a > 200.0 {
                    p.seek(a + 1.0);
                }
            }
        }
        self.follow_shot();
        let shot = self.shot;
        // The last shot has no next shot to cross into. Only a stop during
        // tick counts as its end, never a pause or a seek while paused.
        let last = (self.round && shot + 1 == self.ed.segs.len()).then(|| self.stretch(shot).0);
        let r = self.rect();
        let (goblin, line) = (self.goblin, if self.ed.hand.get(shot) == Some(&true) { sk.warn } else { sk.hi_bright });
        let (img, aspect, now, playing) = match &mut self.player {
            Some(p) => {
                let restart = last.filter(|_| p.playing());
                let mut again = p.tick();
                if let Some(start) = restart.filter(|_| !p.playing()) {
                    p.seek(start + 1.0);
                    p.play(true);
                    again = true;
                }
                if again {
                    window.request_animation_frame();
                }
                (p.picture(window), p.aspect(), p.now(), p.playing())
            }
            None => (None, 1.0, 0.0, false),
        };
        let pending = img.is_none() && self.error.is_none();
        let overlay = sk.clone();
        let ink = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let at = player::fit(b, aspect);
            let Some(img) = img else { return };
            if goblin {
                // the rect blown up to the frame it will be read as
                let (w, h) = (at.size.width / r.2 as f32, at.size.height / r.3 as f32);
                let big = Bounds::new(
                    point(at.origin.x - w * r.0 as f32, at.origin.y - h * r.1 as f32),
                    size(w, h),
                );
                window.with_content_mask(Some(gpui::ContentMask { bounds: at }), |w| player::show(w, cx, big, img));
                return;
            }
            player::show(window, cx, at, img);
            let rect = mask(window, &overlay, at, (r.0 as f32, r.1 as f32, r.2 as f32, r.3 as f32), line);
            let side = overlay.snap(px(12.0));
            let rim = overlay.snap(px(1.0));
            for corner in [rect.origin, rect.top_right(), rect.bottom_left(), rect.bottom_right()] {
                // Keep the entire handle inside the picture at its edges.
                let hold = |v: Pixels, from: Pixels, end: Pixels| {
                    overlay.snap(v - side / 2.0).max(overlay.snap(from)).min(overlay.snap(end) - side)
                };
                let c = point(hold(corner.x, at.left(), at.right()), hold(corner.y, at.top(), at.bottom()));
                window.paint_quad(fill(Bounds::new(c, size(side, side)), rgb(paint::WELL)));
                window.paint_quad(fill(Bounds::new(point(c.x + rim, c.y + rim), size(side - rim * 2.0, side - rim * 2.0)), line));
            }
        };
        let starts: Vec<(f64, bool)> =
            self.ed.segs.iter().zip(&self.ed.hand).map(|(s, h)| (s.0 as f64 * 1000.0 / self.ask.fps, *h)).collect();
        let faint: Vec<_> = self.ed.faint().map(|f| f as f64 / self.ask.fps * 1000.).collect();
        let (dur, sk2) = (self.ask.dur_ms.max(1.0), sk.clone());
        let bar = move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let x = |t: f64| b.origin.x + b.size.width * (t / dur) as f32;
            let mut q = |x: Pixels, w: Pixels, c: Rgba| {
                window.paint_quad(fill(Bounds::new(point(x, b.origin.y), size(w, b.size.height)), c));
            };
            q(b.origin.x, b.size.width, sk2.shade);
            let tick = sk2.snap(px(1.0)).max(sk2.hair());
            for (i, (t, hand)) in starts.iter().enumerate() {
                let end = starts.get(i + 1).map_or(dur, |s| s.0);
                let c = if *hand { fade(sk2.warn, 0.5) } else { fade(sk2.hi_dim, if i % 2 == 0 { 0.45 } else { 0.7 }) };
                q(x(*t), (x(end) - x(*t)).max(px(0.0)), c);
                if i > 0 { q(x(*t), tick, sk2.hi_bright); }
            }
            for &t in &faint { q(x(t), tick, fade(sk2.ink, 0.35)); }
            marker(window, &sk2, b, x(now) + tick / 2.0, px(3.0), sk2.hi_bright);
        };
        let me = cx.entity();
        let zoom = 1.0 / r.2.max(r.3);
        let words = if r == IDENTITY { t!("crop.whole").to_string() } else { t!("crop.zoom", zoom = format!("{zoom:.2}")) };
        let odd = (r.2 - r.3).abs() > 0.02;
        let n = self.ed.segs.len();
        let many = n > 1;
        let compact = window.viewport_size().width < px(1300.);
        let width = px(if compact { 32. } else { BAR });
        let mut controls = div().flex().flex_wrap().flex_none().items_center().gap_x(px(if compact { 5. } else { GAP })).gap_y(px(4.0))
            .px(px(PAD)).py(px((BAR - CTL) / 2.0)).min_h(px(BAR));
        if many {
            controls = controls.child(sk.sign("shot-", Mark::Back, Tone::Plain).w(width).on_click(act(cx, "shot-")).tooltip(hint::<Self>("shot-", t!("crop.prev"))));
        }
        controls = controls.child(sk.sign("play", if playing { Mark::Stop } else { Mark::Right }, Tone::Go).w(width).on_click(act(cx, "play")));
        if many {
            controls = controls.child(sk.sign("shot+", Mark::Forward, Tone::Plain).w(width).on_click(act(cx, "shot+")).tooltip(hint::<Self>("shot+", t!("crop.next"))));
        }
        let split = self.player.as_ref().is_some_and(|p| p.frame() as usize > self.ed.segs[shot].0);
        controls = controls
            .child(sk.sign("split", Icon::Split, if split { Tone::Plain } else { Tone::Off }).w(width)
                .when(split, |d| d.on_click(act(cx, "split"))).tooltip(hint::<Self>("split", t!("shot.split"))))
            .children((!self.past.is_empty()).then(|| sk.sign("undo", Icon::Undo, Tone::Plain).w(width)
                .on_click(act(cx, "undo")).tooltip(hint::<Self>("undo", t!("bench.key.undo")))))
            .child(sk.digits(super::running_clock(now, 2, dur), 20.0).px(px(4.0)));
        for (id, icon, label, on) in [
            ("loop", Icon::Repeat, t!("crop.loop"), self.round),
            ("goblin", Icon::Eye, t!("crop.gview"), self.goblin),
            ("shape", Icon::Lock, t!("crop.lock"), self.shape),
        ] {
            if id == "loop" && !many { continue; }
            let toggle = if compact {
                sk.sign(id, icon, if on { Tone::On } else { Tone::Plain }).w(width)
            } else {
                sk.check(id, (icon, label), on).pl(px(GAP))
            };
            let tip = if id == "goblin" && !compact { t!("crop.gview.title") } else { label };
            controls = controls.child(toggle.on_click(act(cx, id)).tooltip(hint::<Self>(id, tip)));
        }
        let controls = controls
            .child(div().flex_1())
            .child(sk.title(words).text_color(line));
        let list = gpui::uniform_list(
            "shots",
            self.ed.segs.len(),
            cx.processor(move |c: &mut Self, range: std::ops::Range<usize>, window, cx| {
                let sk = Skin::now(window, cx);
                range
                    .map(|i| {
                        let ((f, r), hand) = (c.ed.segs[i], c.ed.hand[i]);
                        let z = 1.0 / r.2.max(r.3);
                        div().measured(i).flex().items_center().gap(px(GAP)).px(px(GAP)).h(px(CTL)).w_full().cursor_pointer()
                            .when(i == c.shot, |d| sk.here(d))
                            .hover(|s| s.bg(sk.panel2))
                            .child(sk.lamp(sk.warn, hand))
                            .child(sk.number(format!("{:>3}", i + 1)).text_color(sk.ink_soft))
                            .child(sk.number(clock(f as f64 * 1000.0 / c.ask.fps, 1)))
                            .child(div().flex_1())
                            .child(sk.number(if r == IDENTITY { "—".into() } else { format!("×{z:.2}") }).text_color(if hand { sk.warn } else { sk.hi }))
                            .on_click(cx.listener(move |c, _, _, cx| {
                                c.go(i);
                                cx.notify();
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.list)
        .flex_1();
        let mut side = sk.plate().flex().flex_col().flex_none().w(px(SIDE)).p(px(PAD)).gap(px(PAD))
            .child(sk.title(t!("crop.title")).text_color(sk.hi_bright))
            .child(sk.prose(t!("crop.hint")))
            .when(odd, |d| d.child(sk.prose(t!("crop.shape")).text_color(sk.warn)));
        side = if many {
            side.child(sk.label(t!("crop.count", hand = self.ed.drawn(), n = n)))
                .child(sk.well().flex().flex_col().flex_1().min_h_0().child(list))
        } else {
            side.child(div().flex_1())
        };
        // giving a shot back only means something once it was taken
        let mine = self.ed.hand.get(shot) == Some(&true);
        let mut more = div().flex().flex_col().items_start().ml(px(-GAP));
        if shot > 0 {
            let locked = self.ed.locked(shot);
            more = more.child(sk.quiet("join", (Icon::Join, t!("shot.join")))
                .when(locked, |d| d.opacity(super::skin::OFF).cursor_default().tooltip(super::tip(t!("shot.locked"))))
                .when(!locked, |d| d.on_click(act(cx, "join")).tooltip(hint::<Self>("join", t!("shot.join")))));
        }
        if mine {
            more = more.child(sk.quiet("auto", (Icon::Back, t!("crop.auto"))).on_click(act(cx, "auto")));
        }
        if many {
            more = more.child(sk.quiet("all", (Icon::Shots, t!("crop.all"))).on_click(act(cx, "all")));
        }
        if self.ed.altered() {
            more = more.child(sk.quiet("autoall", (Icon::Back, t!("crop.autoall"))).on_click(act(cx, "autoall")));
        }
        let side = side
            .child(more
                .children((self.others > 0).then(|| {
                    sk.quiet("rest", (Icon::Wand, if self.others == 1 { t!("crop.rest.one").to_string() } else { t!("crop.rest", n = self.others) })).on_click(act(cx, "rest"))
                        .tooltip(hint::<Self>("rest", t!("crop.rest.title")))
                }))
                .children((!self.again).then(|| sk.quiet("later", (Icon::Clock, t!("crop.later"))).on_click(act(cx, "later")))))
            .children((self.backup && self.redraft()).then(|| sk.prose(t!("shot.backup")).text_color(sk.warn)))
            .child(super::draft_actions(&sk, cx, self.again, t!("crop.done")));
        let body = div().flex().size_full()
            .child(
                div().flex().flex_col().flex_1().min_w_0()
                    .child(div().px(px(PAD)).h(px(BAR)).flex().flex_none().items_center()
                        .child(sk.bold(sk.text(self.ask.name.clone())).flex_1().min_w_0().overflow_hidden().text_ellipsis())
                        .children(many.then(|| {
                            let (a, z) = self.stretch(shot);
                            sk.number(format!("{} – {}", clock(a, 2), clock(z, 2))).mr(px(GAP))
                        }))
                        .children((self.others > 0).then(|| sk.label(t!("crop.more", n = self.others)))))
                    .child(sk.well().flex_1().min_h_0().p(px(PAD)).cursor_move()
                        .child(surface("picture", &me, true, ink, |c, t, b, _, cx| c.on_picture(t, b, cx)).size_full())
                        .children(pending.then(|| super::demo::awaited("crop", &sk, cx)))
                        .children(self.error.clone().map(|e| div().absolute().top_2().left_2().px(px(GAP)).py(px(4.0)).bg(sk.bg).child(sk.label(e).text_color(sk.danger)))))
                    .child(controls)
                    .child(sk.well().h(px(CTL)).flex_none().cursor_pointer()
                        .child(surface("scrub", &me, false, bar, |c, t, b, _, cx| c.on_bar(t, b, cx)).size_full())),
            )
            .child(side);
        frame(self, &sk, cx, body)
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/crop.rs");
