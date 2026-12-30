//! The bench: the video, the script beside it, and every way to change it.
//!
//! One axis runs through the whole screen. The gauge, the strip, the overview
//! and the tracker list all stand at the same moment, and so do both scripts
//! when two are compared: whichever line is on top, the playhead has not moved.

use super::Measured;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use super::Instant;
use std::time::Duration;

use gpui::{
    KeyDownEvent, ScrollHandle, div, fill, point, prelude::*, rgb, size, App, Bounds, Context, Div, EventEmitter,
    FocusHandle, PathBuilder, Pixels, Rgba, ScrollStrategy, SharedString, TextAlign,
    UniformListScrollHandle, Window,
};

use super::desk::{Desk, Look, Rival, Script, Styler, Take, Wish};
use super::demo::{self, Mood};
use super::knobs::{self, House, Kind, Knob, GROUPS};
use super::player::{self, Player};
use super::skin::{cmd, fade, mix, px, raw, BAR, CTL, Cmd, Icon, FIELD, FULL, GAP, Mark, NAME, PAD, SCREEN, SIDE, Skin, Tone};
use super::surface::{cap, centered, frac, groove, marker, print, slid, slider, surface, Held, Touch};
use super::{act, hint, clock, frame, tip, Screen};
use crate::bundle::Bundle;
use crate::style::{level_at, place, Action, Passage, POINT_TOL_MS};
use crate::t;

/// How close to a vertex counts as on it, for the keyboard and the mouse.
const REACH_MS: f64 = 300.0;
const REACH_PX: f64 = 9.0;
/// The shortest passage another model can be given, and the one it is offered
/// where the two scripts agree.
const PASSAGE_MS: (i64, i64) = (500, 4000);
/// The share of the speed limit that counts as near it.
const NEAR: f64 = 0.95;
/// The strip shows between these many seconds.
const SPAN: (f64, f64) = (1.0, 180.0);

pub enum Leave {
    /// Back to where the bench was opened from.
    Back,
}

/// What the left button took hold of.
#[derive(Clone)]
enum Grab {
    /// The strip itself, and the moment that was under the pointer.
    Strip { t: f64, moved: bool, x: Pixels },
    /// The strip by the middle button, wherever on it.
    Pan { t: f64 },
    Overview,
    /// A vertex, how far it can go between the two beside it, and where it is
    /// now, once it has been moved.
    Vertex { was: Action, room: (i64, i64), from: gpui::Point<Pixels>, to: Option<Action> },
    /// The level that was at the playhead, and the point that is set there.
    Gauge { was: i64, to: Action },
    /// `stepped` once it has changed something.
    Knob { name: &'static str, stepped: bool },
    /// The start or the end of the passage that is being looked at.
    End { last: bool },
}

/// A swap changes both sides of the comparison in one step.
struct Step {
    take: Take,
    rival: Rival,
    pinned: Option<Take>,
}

impl Step {
    fn new(take: Take, desk: &Desk) -> Self {
        Self { take, rival: desk.rival.clone(), pinned: desk.pinned.clone() }
    }
}

pub struct Bench {
    focus: FocusHandle,
    scripts: Vec<Arc<Script>>,
    idx: usize,
    names: Vec<String>,
    picker: super::model::Picker,
    house: House,
    styler: Styler,
    look: Option<Look>,
    player: Option<Player>,
    /// Which script the player was opened for.
    reel_of: Option<usize>,
    grab: Option<Grab>,
    /// The script without the point that is held. The strip shows the two
    /// together at once, and the script is written when the point is let go.
    under: Vec<Action>,
    past: HashMap<usize, Vec<Step>>,
    future: HashMap<usize, Vec<Step>>,
    /// The controls whose finer ones are out.
    drawers: Vec<String>,
    /// The points by number, the fader and the slow speeds are out.
    points: bool,
    /// What the script is compared with can be chosen.
    versus: bool,
    /// A passage out of the compared model, on the strip but not in the script.
    trial: Option<Passage>,
    loud: bool,
    crop: bool,
    list: UniformListScrollHandle,
    /// How far the column of controls is scrolled.
    rack: ScrollHandle,
    row: usize,
    /// A line that says what just happened, and since when.
    said: Option<(SharedString, Instant)>,
    fresh: Instant,
}

impl EventEmitter<Leave> for Bench {}

const CMDS: &[Cmd] = &[
    cmd("play", &["space"], "bench.key.play"),
    cmd("frame-", &["left"], "bench.key.frame"),
    cmd("frame+", &["right"], ""),
    cmd("sec-", &["shift-left"], "cmd.second"),
    cmd("sec+", &["shift-right"], ""),
    cmd("prev", &["up"], "bench.key.reversal"),
    cmd("next", &["down"], ""),
    cmd("home", &["home"], "cmd.ends"),
    cmd("end", &["end"], ""),
    cmd("slower", &[","], "bench.key.speed"),
    cmd("faster", &["."], ""),
    cmd("in", &["z"], "bench.key.zoom"),
    cmd("out", &["shift-z"], ""),
    cmd("pin", &["p"], "bench.key.pin"),
    cmd("lift", &["shift-up"], "bench.key.nudge"),
    cmd("sink", &["shift-down"], ""),
    cmd("cut", &["delete"], "bench.key.cut"),
    cmd("undo", &["ctrl-z"], "bench.key.undo"),
    cmd("redo", &["ctrl-y", "ctrl-shift-z"], "cmd.redo"),
    cmd("keep", &["k"], "bench.keep"),
    cmd("swap", &["x"], "bench.key.swap"),
    cmd("here", &["u"], "bench.key.here"),
    cmd("diff-", &["["], "bench.key.diff"),
    cmd("diff+", &["]"], ""),
    cmd("points", &["l"], "bench.points"),
    cmd("fine", &["f"], "bench.fine"),
    cmd("versus", &["v"], "bench.compare"),
    cmd("crop", &["c"], "bench.key.crop"),
    cmd("loud", &["a"], "bench.key.sound"),
    cmd("script-", &["pageup"], "bench.key.script"),
    cmd("script+", &["pagedown"], ""),
    cmd("onward", &["enter"], "bench.next"),
    cmd("back", &["escape"], "cmd.toqueue"),
];

/// The strip extends into blank time at either end of the video. A pin
/// stays inside the playable interval, on the source clock even after a trim.
fn pin_time(look: Option<&Look>, at: f64) -> Option<i64> {
    let l = look?;
    let first = l.t0.ceil().max(0.0) as i64;
    let last = (l.t0 + l.dur).floor() as i64;
    (l.dur > 0.0 && first <= last).then(|| (at.round() as i64).clamp(first, last))
}

/// A stroke's speed as a colour, blue to the red of what a device can only just
/// follow.
pub fn heat(speed: f64) -> Rgba {
    use super::skin::paint::HEAT as RAMP;
    let k = (speed / 500.0).clamp(0.0, 1.0) * (RAMP.len() - 1) as f64;
    let i = (k as usize).min(RAMP.len() - 2);
    mix(rgb(RAMP[i]), rgb(RAMP[i + 1]), (k - i as f64) as f32)
}

fn speed(a: &Action, b: &Action) -> f64 {
    let dt = (b.at - a.at) as f64 / 1000.0;
    if dt <= 0.0 { 0.0 } else { (b.pos - a.pos).abs() as f64 / dt }
}

/// How fast a script moves at a moment.
fn pace(a: &[Action], t: f64) -> f64 {
    let i = a.partition_point(|a| a.at as f64 <= t);
    if i == 0 || i == a.len() { 0.0 } else { speed(&a[i - 1], &a[i]) }
}

/// How far a script moves between two moments, up and down added up.
fn travel(a: &[Action], from: f64, to: f64) -> f64 {
    let i = a.partition_point(|a| a.at as f64 <= from);
    let j = a.partition_point(|a| (a.at as f64) < to).max(i);
    let mut at = level_at(a, from);
    let mut far = 0.0;
    for v in a[i..j].iter().map(|a| a.pos as f64).chain([level_at(a, to)]) {
        far += (v - at).abs();
        at = v;
    }
    far
}

/// From which speed a move is near the limit. A script without one has none.
fn limit(p: &crate::style::Params) -> Option<f64> {
    (p.max_speed > 0.0).then_some(p.max_speed * NEAR)
}

impl Bench {
    pub fn new(
        scripts: Vec<Arc<Script>>,
        idx: usize,
        bundle: Arc<Bundle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Bench {
        let m = &bundle.manifest;
        let set = crate::settings::Settings::load();
        let b = Bench {
            focus: cx.focus_handle(),
            scripts,
            idx,
            names: bundle.pack_names(),
            picker: super::model::Picker::new(&set, cx),
            house: House { dwell_ramp: m.plat_soft[0], still_eps: m.still_eps, seed: m.env_seed },
            styler: Styler::new(bundle),
            look: None,
            player: None,
            reel_of: None,
            grab: None,
            under: Vec::new(),
            past: HashMap::new(),
            future: HashMap::new(),
            drawers: set.drawers,
            points: set.points,
            versus: false,
            trial: None,
            loud: set.video_sound,
            crop: false,
            list: UniformListScrollHandle::new(),
            rack: ScrollHandle::new(),
            row: usize::MAX,
            said: None,
            fresh: Instant::now(),
        };
        b.wish(false);
        window.focus(&b.focus, cx);
        // what the styler hands back is picked up here; playback draws itself
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(25)).await;
            let alive = this.update_in(cx, |b, window, cx| b.pick_up(window, cx));
            if alive.is_err() {
                return;
            }
        })
        .detach();
        b
    }

    fn script(&self) -> &Arc<Script> {
        &self.scripts[self.idx]
    }
    fn take(&self) -> Take {
        self.script().desk.lock().unwrap().take.clone()
    }

    fn wish(&self, write: bool) {
        if write { self.script().desk.lock().unwrap().pending = true; }
        self.styler.ask(Wish { idx: self.idx, script: self.script().clone(), write, trial: self.trial.clone() });
    }

    /// Whether it has a notice of its own up.
    pub fn speaking(&self) -> bool {
        self.said.is_some()
    }

    fn say(&mut self, s: impl Into<SharedString>) {
        self.said = Some((s.into(), Instant::now()));
    }

    fn pick_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.said.as_ref().is_some_and(|s| s.1.elapsed() > Duration::from_secs(6)) {
            self.said = None;
            cx.notify();
        }
        let Some(look) = self.styler.take() else { return };
        cx.notify();
        if look.idx != self.idx {
            return;
        }
        if let Some(e) = &look.error {
            let e = e.clone();
            self.say(e);
            // what is on screen is still true; it is the change that failed
            if self.look.is_some() {
                return;
            }
        }
        if let Some(p) = &look.saved {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.say(t!("bench.saved", name = name));
        }
        if self.reel_of != Some(self.idx) {
            if let Some((reel, dims)) = look.reel.clone() {
                self.close_player(window);
                let mut p = Player::open(reel, dims, self.loud);
                let at = self.script().desk.lock().unwrap().at_ms;
                p.seek((at - look.t0).max(0.0));
                (self.player, self.reel_of) = (Some(p), Some(self.idx));
            }
        }
        self.look = Some(look);
        // a point somebody holds stays in the hand
        match self.grab {
            Some(Grab::Vertex { was, to, .. }) => {
                self.set_under(Some(was));
                if let Some(p) = to {
                    self.draw_held(p);
                }
            }
            Some(Grab::Gauge { to, .. }) => {
                self.set_under(None);
                self.draw_held(to);
            }
            _ => {}
        }
    }

    /// Whether the script is here. Until then there is nothing to change.
    fn ready(&self) -> bool {
        self.look.is_some()
    }

    fn close_player(&mut self, window: &mut Window) {
        self.remember();
        if let Some(mut p) = self.player.take() {
            p.close(window);
        }
        self.reel_of = None;
    }

    /// Put the place down with the script, for the next time it is opened.
    fn remember(&self) {
        if let (Some(p), Some(i)) = (&self.player, self.reel_of) {
            let t0 = self.look.as_ref().map_or(0.0, |l| l.t0);
            self.scripts[i].desk.lock().unwrap().at_ms = p.now() + t0;
        }
    }

    /// Another screen is in front: stop, and note the place.
    pub fn put_down(&mut self) {
        self.still();
        self.remember();
    }

    /// Going away: remember the place, and give the window its textures back.
    pub fn leave(&mut self, window: &mut Window) {
        self.close_player(window);
        let mut s = crate::settings::Settings::load();
        (s.drawers, s.points, s.video_sound) = (self.drawers.clone(), self.points, self.loud);
        s.save();
    }

    /// The styles and models the scripts were left with.
    pub fn accepted(&self) -> Vec<(crate::style::Params, String)> {
        self.scripts
            .iter()
            .map(|s| {
                let d = s.desk.lock().unwrap();
                (d.take.params, d.take.pack.clone())
            })
            .collect()
    }

    /// The playhead on the source clock.
    fn now(&self) -> f64 {
        let t0 = self.look.as_ref().map_or(0.0, |l| l.t0);
        self.player.as_ref().map_or(0.0, |p| p.now()) + t0
    }
    fn seek(&mut self, t: f64) {
        let t0 = self.look.as_ref().map_or(0.0, |l| l.t0);
        if let Some(p) = &mut self.player {
            p.seek(t - t0);
        }
    }

    // ---- changing the script ----

    /// Change the version on the desk and have it written, and say whether that
    /// changed anything. `step` starts a new undo step; a drag is one step
    /// however far it goes.
    fn change(&mut self, step: bool, f: impl FnOnce(&mut Take)) -> bool {
        if !self.ready() {
            return false;
        }
        let mut desk = self.script().desk.lock().unwrap();
        let was = desk.take.clone();
        f(&mut desk.take);
        if desk.take == was {
            return false;
        }
        drop(desk);
        if step {
            self.step_from(was);
        }
        self.said = None;
        self.wish(true);
        true
    }

    fn step_from(&mut self, was: Take) {
        let step = Step::new(was, &self.script().desk.lock().unwrap());
        self.push_step(step);
    }

    fn push_step(&mut self, was: Step) {
        let past = self.past.entry(self.idx).or_default();
        past.push(was);
        if past.len() > 200 {
            past.remove(0);
        }
        self.future.remove(&self.idx);
    }

    fn travel(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.past, &mut self.future)
        } else {
            (&mut self.future, &mut self.past)
        };
        let Some(mut step) = from.get_mut(&self.idx).and_then(|v| v.pop()) else { return };
        let mut desk = self.scripts[self.idx].desk.lock().unwrap();
        std::mem::swap(&mut desk.take, &mut step.take);
        std::mem::swap(&mut desk.rival, &mut step.rival);
        std::mem::swap(&mut desk.pinned, &mut step.pinned);
        drop(desk);
        to.entry(self.idx).or_default().push(step);
        self.said = None;
        self.wish(true);
    }

    fn nearest(&self, t: f64) -> Option<Action> {
        let l = self.look.as_ref()?;
        let i = l.actions.partition_point(|a| (a.at as f64) < t);
        [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|i| l.actions.get(i))
            .min_by(|a, b| (a.at as f64 - t).abs().total_cmp(&(b.at as f64 - t).abs()))
            .copied()
    }

    fn level(&self, t: f64) -> f64 {
        self.look.as_ref().map_or(50.0, |l| level_at(&l.actions, t))
    }

    /// A point at a moment, wherever there is video. A vertex it comes to lie
    /// on makes way for it, and nothing else does.
    fn point(&self, at: f64, pos: f64) -> Option<Action> {
        Some(Action { at: pin_time(self.look.as_ref(), at)?, pos: pos.round().clamp(0.0, 100.0) as i64 })
    }

    /// Take a point in hand: the vertex it was, or a new one.
    fn set_under(&mut self, was: Option<Action>) {
        let all = self.look.as_ref().map_or(&[][..], |l| &l.actions);
        self.under = all.iter().filter(|a| was.is_none_or(|w| a.at != w.at)).copied().collect();
    }

    fn draw_held(&mut self, p: Action) {
        if let Some(l) = &mut self.look {
            l.actions = place(&self.under, &[p]);
        }
    }

    /// Put the point in hand down, in the place of the vertex it `was`.
    fn put(&mut self, was: Option<Action>, p: Action) -> bool {
        let near: Vec<i64> = self.under.iter().map(|a| a.at).filter(|t| (t - p.at).abs() < POINT_TOL_MS).collect();
        let done = self.change(true, |t| {
            for at in was.map(|w| w.at).into_iter().chain(near) {
                t.edits.lift(at);
            }
            t.edits.place(p);
        });
        self.draw_held(p);
        done
    }

    /// Put a new point down.
    fn mark(&mut self, at: f64, pos: f64) -> bool {
        let Some(p) = self.point(at, pos) else { return false };
        self.set_under(None);
        self.put(None, p)
    }

    fn remove(&mut self, a: Action) {
        self.change(true, |t| t.edits.lift(a.at));
    }

    fn nudge(&mut self, by: f64) {
        let t = self.now();
        match self.nearest(t).filter(|a| (a.at as f64 - t).abs() <= REACH_MS) {
            // a vertex moves by level alone: its moment is the model's best call
            Some(a) => {
                self.set_under(Some(a));
                self.put(Some(a), Action { pos: (a.pos + by as i64).clamp(0, 100), ..a });
            }
            None => {
                self.mark(t, self.level(t) + by);
            }
        }
    }

    fn turn(&mut self, step: bool, name: &str, f: impl Fn(&Kind, &mut Take, &House)) {
        let house = self.house;
        let knob = GROUPS.iter().flat_map(|g| g.knobs).find(|k| k.name == name);
        if let Some(k) = knob {
            self.change(step, |t| f(&k.kind, t, &house));
        }
    }

    fn cycle(&mut self, name: &'static str) {
        self.turn(true, name, |k, t, _| {
            if let Kind::Pick { opts, get, set } = k {
                let i = opts.iter().position(|o| *o == get(&t.params)).map_or(0, |i| i + 1);
                set(&mut t.params, opts[i % opts.len()]);
            }
        });
        let k = GROUPS.iter().flat_map(|g| g.knobs).find(|k| k.name == name);
        if let Some(Kind::Pick { get, .. }) = k.map(|k| &k.kind) {
            let v = get(&self.take().params);
            self.say(format!("{}: {}", bt("knob", name), bt("preset", v)));
        }
    }

    fn step_num(&mut self, name: &'static str, notches: f64) {
        self.turn(true, name, |k, t, h| {
            if let Kind::Num { lo, hi, step, get, .. } = k {
                let v = knobs::snap(get(&t.params, h) + step * notches, *lo, *hi, *step);
                k.turn(&mut t.params, v, h);
            }
        });
    }

    /// One of a control's few names. Smoothing comes back on at the cut speed it
    /// was switched off at.
    fn pick(&mut self, k: &'static Knob, name: &'static str) {
        let Kind::Pick { get, set, .. } = &k.kind else { return };
        let mut desk = self.script().desk.lock().unwrap();
        let ease = desk.take.params.cut_ease;
        if k.name == "cutsmooth" && ease > 0.0 {
            desk.ease = Some(ease);
        }
        let back = desk.ease.filter(|_| k.name == "cutsmooth" && name == "on");
        drop(desk);
        self.change(true, |t| {
            if back.is_some() && get(&t.params) == name {
                return;
            }
            set(&mut t.params, name);
            if let Some(ease) = back {
                t.params.cut_ease = ease;
            }
        });
    }

    // ---- the line under it ----

    fn rivals(&self) -> Vec<Rival> {
        let d = self.script().desk.lock().unwrap();
        let mut v = vec![Rival::None];
        v.extend(self.names.iter().filter(|n| **n != d.take.pack).map(|n| Rival::Model(n.clone())));
        if d.pinned.is_some() {
            v.push(Rival::Pinned);
        }
        if self.script().has_before() {
            v.push(Rival::Before);
        }
        if let Rival::File(_) = &d.rival {
            v.push(d.rival.clone());
        }
        v
    }

    /// Offer the compared model the stretch the playhead is in: where the two
    /// differ there, or a little around it.
    fn offer(&mut self) {
        let Rival::Model(pack) = self.script().desk.lock().unwrap().rival.clone() else {
            self.versus = true;
            self.say(t!("bench.here.none"));
            return;
        };
        let Some(l) = &self.look else { return };
        let now = self.now().round() as i64;
        let (first, last) = (l.t0.round() as i64, (l.t0 + l.dur).round() as i64);
        let differs = l.diffs.iter().find(|d| (d[0] - 300..=d[1] + 300).contains(&now));
        let [from, to] = differs.copied().unwrap_or([now - PASSAGE_MS.1 / 2, now + PASSAGE_MS.1 / 2]);
        let from = from.min(last - PASSAGE_MS.0).max(first);
        self.trial = Some(Passage { from, to: to.min(last).max(from + PASSAGE_MS.0), pack });
        self.still();
        // both ends are there to be taken hold of
        let mut d = self.script().desk.lock().unwrap();
        d.span_s = d.span_s.max((to - from) as f64 / 1000.0 * 1.4).clamp(SPAN.0, SPAN.1);
        drop(d);
        self.seek((from + to) as f64 / 2.0);
        self.wish(false);
    }

    /// The passage goes into the script, or it was only looked at.
    fn settle(&mut self, take: bool) {
        let Some(p) = self.trial.take() else { return };
        if take {
            self.change(true, |t| t.edits.give(p));
        } else {
            self.wish(false);
        }
    }

    fn against(&mut self, r: Rival) {
        self.trial = None;
        // more of the controls come with something to compare
        self.rack.scroll_to_bottom();
        self.script().desk.lock().unwrap().rival = r;
        self.wish(false);
    }

    fn swap(&mut self) {
        self.trial = None;
        let mut desk = self.script().desk.lock().unwrap();
        let was = Step::new(desk.take.clone(), &desk);
        match desk.rival.clone() {
            Rival::Model(m) => {
                desk.rival = Rival::Model(std::mem::replace(&mut desk.take.pack, m));
            }
            Rival::Pinned => {
                if let Some(p) = desk.pinned.take() {
                    desk.pinned = Some(std::mem::replace(&mut desk.take, p));
                }
            }
            // a finished file is something to look at, not a recipe to write by
            Rival::None | Rival::Before | Rival::File(_) => {
                drop(desk);
                self.say(t!("bench.swap.none"));
                return;
            }
        }
        drop(desk);
        self.push_step(was);
        self.said = None;
        self.wish(true);
    }

    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-lab")]
        let ask = super::lab::picker(true);
        #[cfg(not(feature = "ui-lab"))]
        let ask = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = ask.await else { return };
            let Some(p) = paths.pop() else { return };
            let _ = this.update_in(cx, |b, _, cx| {
                b.against_file(p, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn against_file(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-lab")]
        if p.parent() != Some(super::lab::work().as_path()) || !matches!(p.file_name().and_then(|s| s.to_str()), Some("compare.funscript" | "invalid.funscript")) {
            return;
        }
        let (from, idx) = (p.clone(), self.idx);
        let look = cx.background_spawn(async move { super::desk::read_script(&from).is_some() });
        cx.spawn(async move |this, cx| {
            let is_one = look.await;
            let _ = this.update(cx, |b, cx| {
                if !is_one {
                    b.say(t!("bench.notscript"));
                } else if b.idx == idx {
                    // dropped on the window, it is worth seeing what became of it
                    b.versus = true;
                    b.against(Rival::File(p));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn go(&mut self, idx: usize, window: &mut Window) {
        if idx < self.scripts.len() && idx != self.idx {
            self.close_player(window);
            self.said = None;
            self.trial = None;
            self.idx = idx;
            (self.look, self.row, self.grab) = (None, usize::MAX, None);
            self.fresh = Instant::now();
            self.wish(false);
        }
    }

    /// One more has been drafted: it goes to the end of the line.
    pub fn add(&mut self, s: Arc<Script>) {
        self.scripts.push(s);
    }

    pub fn idx(&self) -> usize {
        self.idx
    }

    fn zoom(&mut self, k: f64) {
        let mut d = self.script().desk.lock().unwrap();
        d.span_s = (d.span_s * k).clamp(SPAN.0, SPAN.1);
    }

    fn jump(&mut self, fwd: bool) {
        let Some(l) = &self.look else { return };
        // a hair past where we stand, or the vertex under us is found for ever
        let t = self.now().round() as i64;
        let to = if fwd {
            l.actions.iter().find(|a| a.at > t + 1)
        } else {
            l.actions.iter().rev().find(|a| a.at < t - 1)
        };
        if let Some(a) = to.map(|a| a.at as f64) {
            self.still();
            self.seek(a);
        }
    }

    fn still(&mut self) {
        if let Some(p) = &mut self.player {
            p.play(false);
        }
    }
}

/// `bench.<kind>.<name>` in the active language.
/// What a number is counted in, where that is not plain from its name.
fn unit(knob: &str) -> &'static str {
    match knob {
        "gap" | "keepfor" | "garbage" | "seamfade" | "swayperiod" | "rest" | "depthwindow" => " s",
        "rate" => " /min",
        "cutease" | "maxspeed" | "keepspeed" | "stillfloor" => " /s",
        _ => "",
    }
}

fn bt(kind: &str, name: &str) -> &'static str {
    crate::lang::t(&format!("bench.{kind}.{name}"))
}

/// Whether a control says something else than it does by itself, or than the
/// preset it belongs to.
fn changed(k: &Knob, p: &crate::style::Params) -> bool {
    (k.live)(p)
        && match &k.kind {
            Kind::Num { own, .. } => own(p),
            Kind::Pick { .. } if k.name == "pattern" => knobs::pattern_own(p),
            Kind::Pick { get, .. } => get(p) != get(&crate::style::Params::default()),
        }
}

/// A number the way its control shows it.
fn shown(k: &Knob, v: f64) -> String {
    match &k.kind {
        Kind::Num { hi, .. } if *hi >= 600.0 && v == 0.0 => t!("common.off").to_string(),
        Kind::Num { decimals, .. } => format!("{v:.decimals$}{}", unit(k.name)),
        Kind::Pick { .. } => String::new(),
    }
}

/// What sets a style apart, in the words of the controls that set it.
pub fn told(p: &crate::style::Params) -> String {
    // a number that was changed does not ask the house what it is
    let house = House { dwell_ramp: 0.0, still_eps: 0.0, seed: 0 };
    let said = GROUPS.iter().flat_map(|g| g.knobs).filter(|k| changed(k, p)).map(|k| {
        let what = match &k.kind {
            Kind::Num { get, .. } => shown(k, get(p, &house)),
            Kind::Pick { get, .. } => bt("preset", get(p)).to_string(),
        };
        format!("{} {what}", bt("knob", k.name))
    });
    said.collect::<Vec<_>>().join(", ")
}

impl Screen for Bench {
    const CMDS: &'static [Cmd] = CMDS;
    fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn dismiss_popup(&mut self) -> bool {
        self.picker.close()
    }
    fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.picker.close();
        cx.notify();
        let now = self.now();
        // there is nothing to change before the script is here
        const CHANGES: &[&str] = &[
            "pin", "lift", "sink", "cut", "undo", "redo", "rival", "swap", "here", "keep", "model", "dwells", "stillness",
            "depth", "more", "less", "reset",
        ];
        if !self.ready() && CHANGES.contains(&id) {
            return;
        }
        match id {
            "play" => {
                if let Some(p) = &mut self.player {
                    p.toggle();
                }
            }
            "frame-" | "frame+" => {
                if let Some(p) = &mut self.player {
                    p.step(if id == "frame+" { 1 } else { -1 });
                }
            }
            "sec-" => self.seek(now - 1000.0),
            "sec+" => self.seek(now + 1000.0),
            "home" => self.seek(0.0),
            "end" => self.seek(f64::MAX),
            "prev" => self.jump(false),
            "next" => self.jump(true),
            "slower" | "faster" => {
                if let Some(p) = &mut self.player {
                    p.shift_rate(id == "faster");
                }
            }
            "in" => self.zoom(1.0 / 1.5),
            "out" => self.zoom(1.5),
            "pin" => {
                self.still();
                let here = self.take().edits.set().into_iter().find(|p| (p.at as f64 - now).abs() < POINT_TOL_MS as f64);
                match here {
                    Some(p) => {
                        self.change(true, |t| t.edits.unset(p.at));
                    }
                    None => {
                        if self.mark(now, self.level(now)) {
                            self.say(t!("bench.pinned"));
                        }
                    }
                }
            }
            "lift" => self.nudge(5.0),
            "sink" => self.nudge(-5.0),
            "cut" => {
                if let Some(a) = self.nearest(now).filter(|a| (a.at as f64 - now).abs() <= REACH_MS) {
                    self.remove(a);
                }
            }
            "undo" => self.travel(true),
            "redo" => self.travel(false),
            "rival" => {
                let all = self.rivals();
                let cur = self.script().desk.lock().unwrap().rival.clone();
                let i = all.iter().position(|r| *r == cur).map_or(0, |i| i + 1);
                self.against(all[i % all.len()].clone());
            }
            "swap" => self.swap(),
            "here" if self.trial.is_none() => self.offer(),
            "onward" if self.trial.is_some() => self.settle(true),
            "back" if self.trial.is_some() => self.settle(false),
            "keep" => {
                {
                    let mut d = self.script().desk.lock().unwrap();
                    d.pinned = Some(d.take.clone());
                    d.rival = Rival::Pinned;
                }
                self.wish(false);
                self.versus = true;
                self.say(t!("bench.kept"));
            }
            "diff-" | "diff+" => {
                let t = now.round() as i64;
                let to = self.look.as_ref().and_then(|l| {
                    if id == "diff+" {
                        l.diffs.iter().map(|d| d[0]).find(|d| *d > t + 1)
                    } else {
                        l.diffs.iter().rev().map(|d| d[0]).find(|d| *d < t - 1)
                    }
                });
                if let Some(d) = to {
                    self.still();
                    self.seek(d as f64);
                }
            }
            "model" => {
                let cur = self.take().pack;
                let i = self.names.iter().position(|n| *n == cur).map_or(0, |i| i + 1);
                let next = self.names[i % self.names.len()].clone();
                self.set_model(next);
            }
            "dwells" => self.cycle("dwells"),
            "stillness" => self.cycle("stillness"),
            "depth" => self.cycle("depth"),
            "more" => self.step_num("intensity", 1.0),
            "less" => self.step_num("intensity", -1.0),
            "fine" => {
                let all: Vec<String> = GROUPS.iter().map(|g| g.knobs[0].name.to_string()).collect();
                self.drawers = if self.drawers.len() < all.len() { all } else { Vec::new() };
            }
            "points" => self.points = !self.points,
            "versus" => {
                self.versus = !self.versus;
                if self.versus {
                    self.rack.scroll_to_bottom();
                }
            }
            "crop" => self.crop = !self.crop,
            "loud" => {
                self.loud = !self.loud;
                if let Some(p) = &mut self.player {
                    p.set_loud(self.loud);
                }
            }
            "reset" => {
                let base = self.script().desk.lock().unwrap().base.clone();
                self.change(true, |t| *t = base);
                self.say(t!("bench.resetdone"));
            }
            "script-" => self.go(self.idx.wrapping_sub(1), window),
            "script+" => self.go(self.idx + 1, window),
            "reveal" => {
                if let Some(l) = &self.look {
                    super::external(cx, &l.dst, true);
                }
            }
            "onward" if self.idx + 1 < self.scripts.len() => self.go(self.idx + 1, window),
            "back" | "onward" => {
                self.still();
                cx.emit(Leave::Back);
            }
            _ => {}
        }
    }
}

impl Bench {
    fn set_model(&mut self, name: String) {
        self.trial = None;
        // a model compared with itself says nothing: they change places
        if self.script().desk.lock().unwrap().rival == Rival::Model(name.clone()) {
            return self.swap();
        }
        self.change(true, |t| t.pack = name);
    }

    // ---- hands on the pictures ----

    fn on_strip(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        let now = self.now();
        let span = self.script().desk.lock().unwrap().span_s * 1000.0;
        let per_px = span / f32::from(b.size.width).max(1.0) as f64;
        let time = |x: Pixels| now + (frac(b, point(x, b.origin.y)).0 - 0.5) * span;
        let level = |y: Pixels| (1.0 - (f32::from(y - plot(b).origin.y) / f32::from(plot(b).size.height)) as f64) * 100.0;
        let hit = |s: &Self, at: gpui::Point<Pixels>| {
            s.nearest(time(at.x)).filter(|a| {
                let dx = (a.at as f64 - time(at.x)) / per_px;
                let dy = (a.pos as f64 - level(at.y)) / 100.0 * f32::from(plot(b).size.height) as f64;
                dx.hypot(dy) <= REACH_PX
            })
        };
        match t {
            Touch::Down { at, clicks, .. } => {
                self.still();
                let end = |t: i64| ((t as f64 - time(at.x)) / per_px).abs() <= REACH_PX;
                let last = self.trial.as_ref().and_then(|p| if end(p.to) { Some(true) } else { end(p.from).then_some(false) });
                if let Some(last) = last {
                    self.grab = Some(Grab::End { last });
                } else if let Some(a) = hit(self, at) {
                    self.set_under(Some(a));
                    self.grab = Some(Grab::Vertex { was: a, room: self.room(a), from: at, to: None });
                } else if clicks == 2 {
                    self.grab = None;
                    self.mark(time(at.x), level(at.y));
                } else {
                    self.grab = Some(Grab::Strip { t: time(at.x), moved: false, x: at.x });
                }
            }
            Touch::Menu { at } => {
                if let Some(a) = hit(self, at) {
                    self.remove(a);
                }
            }
            Touch::Drag { at, shift } => match self.grab.clone() {
                Some(Grab::End { last }) => {
                    let (first, end) = self.look.as_ref().map_or((0.0, 0.0), |l| (l.t0, l.t0 + l.dur));
                    let t = time(at.x).clamp(first, end.max(first)).round() as i64;
                    let Some(p) = &mut self.trial else { return };
                    if last {
                        p.to = t.max(p.from + PASSAGE_MS.0);
                    } else {
                        p.from = t.min(p.to - PASSAGE_MS.0);
                    }
                    self.wish(false);
                }
                Some(Grab::Strip { t, moved, x }) => {
                    let far = moved || f32::from(at.x - x).abs() > 3.0;
                    if far {
                        self.grab = Some(Grab::Strip { t, moved: true, x });
                        // the moment that was grabbed stays under the pointer
                        self.seek(t - (frac(b, at).0 - 0.5) * span);
                    }
                }
                Some(Grab::Vertex { was, room, from, to }) => {
                    if to.is_some() || (at - from).magnitude() > 3.0 {
                        // it goes as far as the pointer went, from where it was.
                        // With Shift the moment is held and only the depth moves
                        let by = if shift { 0.0 } else { f32::from(at.x - from.x) as f64 * per_px };
                        let p = Action {
                            at: (was.at + by.round() as i64).clamp(room.0, room.1),
                            pos: (was.pos as f64 + level(at.y) - level(from.y)).round().clamp(0.0, 100.0) as i64,
                        };
                        self.grab = Some(Grab::Vertex { was, room, from, to: Some(p) });
                        self.draw_held(p);
                    }
                }
                _ => return,
            },
            Touch::Up => match self.grab.clone() {
                Some(Grab::Strip { t, moved: false, .. }) => {
                    self.grab = None;
                    self.seek(t);
                }
                Some(Grab::Vertex { was, to: None, .. }) => {
                    self.grab = None;
                    self.seek(was.at as f64);
                }
                Some(Grab::Vertex { was, to: Some(p), .. }) => {
                    self.grab = None;
                    // back where it came from, nothing was changed
                    if p != was {
                        self.put(Some(was), p);
                    }
                }
                Some(Grab::Strip { .. } | Grab::End { .. }) => self.grab = None,
                _ => return,
            },
            Touch::Middle { at, held: Held::Down } => {
                self.still();
                self.grab = Some(Grab::Pan { t: time(at.x) });
            }
            Touch::Middle { at, held } => {
                let Some(Grab::Pan { t }) = self.grab else { return };
                match held {
                    Held::Up => self.grab = None,
                    _ => self.seek(t - (frac(b, at).0 - 0.5) * span),
                }
            }
            Touch::Wheel { by, .. } => self.zoom(0.8f64.powf(by as f64)),
        }
        cx.notify();
    }

    fn on_overview(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let (Some(t0), Some(dur)) = (self.look.as_ref().map(|l| l.t0), self.look.as_ref().map(|l| l.dur)) else {
            return;
        };
        match t {
            Touch::Down { at, .. } | Touch::Middle { at, held: Held::Down } => {
                self.grab = Some(Grab::Overview);
                self.seek(t0 + frac(b, at).0 * dur);
            }
            Touch::Drag { at, .. } | Touch::Middle { at, held: Held::Drag } if matches!(self.grab, Some(Grab::Overview)) => {
                self.seek(t0 + frac(b, at).0 * dur)
            }
            Touch::Up | Touch::Middle { held: Held::Up, .. } if matches!(self.grab, Some(Grab::Overview)) => self.grab = None,
            Touch::Wheel { by, .. } => self.seek(self.now() - by as f64 * 1000.0),
            _ => return,
        }
        cx.notify();
    }

    fn on_gauge(&mut self, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let pos = |at| (1.0 - frac(gauge_well(b), at).1) * 100.0;
        match t {
            Touch::Down { at, .. } => {
                self.still();
                let was = self.level(self.now()).round() as i64;
                let Some(to) = self.point(self.now(), pos(at)) else { return };
                self.set_under(None);
                self.grab = Some(Grab::Gauge { was, to });
                self.draw_held(to);
            }
            Touch::Drag { at, .. } => {
                let Some(Grab::Gauge { was, to }) = self.grab else { return };
                let to = Action { pos: pos(at).round().clamp(0.0, 100.0) as i64, ..to };
                self.grab = Some(Grab::Gauge { was, to });
                self.draw_held(to);
            }
            Touch::Up => {
                let Some(Grab::Gauge { was, to }) = self.grab else { return };
                self.grab = None;
                if to.pos != was {
                    self.put(None, to);
                } else if let Some(l) = &mut self.look {
                    // let go at the level it had: the script needs no point there
                    l.actions = std::mem::take(&mut self.under);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn on_knob(&mut self, k: &'static Knob, t: Touch, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let Kind::Num { lo, hi, step, clear, .. } = &k.kind else { return };
        let (lo, hi, step, clear, house) = (*lo, *hi, *step, *clear, self.house);
        let to = |at| knobs::snap(lo + slid(b, at) * (hi - lo), lo, hi, step);
        match t {
            Touch::Down { clicks: 2, .. } => {
                self.grab = None;
                self.change(true, |t| clear(&mut t.params));
            }
            Touch::Down { at, .. } if groove(b).contains(&at) => {
                let stepped = self.change(true, |t| k.kind.turn(&mut t.params, to(at), &house));
                self.grab = Some(Grab::Knob { name: k.name, stepped });
            }
            Touch::Drag { at, .. } => {
                let Some(Grab::Knob { name, stepped }) = self.grab.clone().filter(|g| matches!(g, Grab::Knob { name, .. } if *name == k.name)) else { return };
                let stepped = self.change(!stepped, |t| k.kind.turn(&mut t.params, to(at), &house)) || stepped;
                self.grab = Some(Grab::Knob { name, stepped });
            }
            Touch::Up if matches!(self.grab, Some(Grab::Knob { name, .. }) if name == k.name) => self.grab = None,
            _ => return,
        }
        cx.notify();
    }
}

impl Bench {
    /// Between which moments a vertex can be moved: as far as the two beside it.
    fn room(&self, a: Action) -> (i64, i64) {
        let Some(l) = &self.look else { return (a.at, a.at) };
        let i = l.actions.partition_point(|b| b.at < a.at);
        let end = |t: f64| pin_time(Some(l), t).unwrap_or(a.at);
        let from = i.checked_sub(1).map_or(end(f64::MIN), |i| l.actions[i].at + POINT_TOL_MS);
        let to = l.actions.get(i + 1).map_or(end(f64::MAX), |b| b.at - POINT_TOL_MS);
        // so close to one that there is none: only its level moves
        if (from..=to).contains(&a.at) { (from, to) } else { (a.at, a.at) }
    }
}

/// Room above the lines for the rare spans' band, and below for the time.
const AIR: (f32, f32) = (16.0, 24.0);

/// Where on the strip the lines are.
fn plot(b: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(b.origin.x, b.origin.y + px(AIR.0)),
        size(b.size.width, (b.size.height - px(AIR.0 + AIR.1)).max(raw(1.0))),
    )
}

/// Where a passage begins and ends on the strip, top to bottom.
fn p_top(b: Bounds<Pixels>) -> Pixels {
    b.origin.y + px(4.0)
}
fn p_foot(b: Bounds<Pixels>) -> Pixels {
    b.origin.y + b.size.height - px(AIR.1)
}

fn gauge_well(b: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(b.origin.x + px(PAD), b.origin.y + px(CTL)),
        size(b.size.width - px(2.0 * PAD), (b.size.height - px(2.0 * CTL)).max(px(1.0))),
    )
}

/// Everything the strip needs, taken out of the view: painting borrows nothing.
struct Ink {
    sk: Skin,
    now: f64,
    span: f64,
    actions: Vec<Action>,
    rival: Vec<Action>,
    pins: Vec<i64>,
    cuts: Vec<f64>,
    filler: Vec<[i64; 2]>,
    rare: Vec<[i64; 2]>,
    /// What other models wrote, and the passage that is only looked at.
    passages: Vec<Passage>,
    trial: Option<Passage>,
    /// The speed from which a move is near the limit, while that is of interest.
    limit: Option<f64>,
    conf: Vec<(f64, f32)>,
}

/// The part of a script that shows between two moments, with one vertex of run
/// on either side so a line does not start in the middle of nowhere.
fn seen(a: &[Action], t0: f64, t1: f64) -> Vec<Action> {
    let i = a.partition_point(|a| (a.at as f64) < t0).saturating_sub(1);
    let j = (a.partition_point(|a| (a.at as f64) <= t1) + 1).min(a.len());
    a[i.min(j)..j].to_vec()
}

pub fn quad(window: &mut Window, x: Pixels, y: Pixels, w: Pixels, h: Pixels, c: Rgba) {
    window.paint_quad(fill(Bounds::new(point(x, y), size(w.max(px(0.0)), h.max(px(0.0)))), c));
}

impl Ink {
    fn strip(self, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let sk = &self.sk;
        let p = plot(b);
        let t0 = self.now - self.span / 2.0;
        let x = |t: f64| p.origin.x + p.size.width * (((t - t0) / self.span) as f32);
        let y = |v: f64| p.origin.y + p.size.height * ((1.0 - v / 100.0) as f32);
        let hair = sk.hair();
        let (left, right) = (b.origin.x, b.origin.x + b.size.width);
        let clip = move |v: Pixels| v.max(left).min(right);
        quad(window, b.origin.x, b.origin.y, b.size.width, b.size.height, sk.shade);
        for v in [0.0, 25.0, 50.0, 75.0, 100.0] {
            quad(window, p.origin.x, y(v), p.size.width, hair, fade(sk.edge, if v == 50.0 { 0.6 } else { 0.35 }));
        }
        // time, on whichever round step leaves room to print it
        let step = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0]
            .into_iter()
            .find(|s| f32::from(p.size.width) as f64 * s * 1000.0 / self.span > 64.0 * super::skin::zoom() as f64)
            .unwrap_or(60.0)
            * 1000.0;
        let mut t = (t0 / step).ceil().max(0.0) * step;
        while t < t0 + self.span {
            quad(window, x(t), p.origin.y, hair, p.size.height, fade(sk.edge, 0.35));
            let s = if step < 1000.0 { clock(t, 1) } else { clock(t, 0) };
            print(sk, s, point(x(t), b.origin.y + b.size.height - px(14.0)), sk.ink_soft, TextAlign::Center, window, cx);
            t += step;
        }
        for (spans, c, top, h) in [
            (&self.filler, fade(sk.warn, 0.14), p.origin.y, p.size.height),
            (&self.rare, sk.danger, b.origin.y, px(4.0)),
        ] {
            for s in spans.iter() {
                let (a, z) = (clip(x(s[0] as f64)), clip(x(s[1] as f64)));
                quad(window, a, top, z - a, h, c);
            }
        }
        for (p, held) in self.passages.iter().map(|p| (p, false)).chain(self.trial.iter().map(|p| (p, true))) {
            let (a, z) = (x(p.from as f64), x(p.to as f64));
            quad(window, clip(a), p_top(b), clip(z) - clip(a), p_foot(b) - p_top(b), fade(sk.rival, if held { 0.16 } else { 0.08 }));
            let stroke = sk.snap(px(if held { 2.0 } else { 1.0 }));
            for (at, start) in [(a, true), (z, false)] {
                let left = sk.snap(at - if held { stroke / 2.0 } else { stroke });
                quad(window, left, p_top(b), stroke, p_foot(b) - p_top(b), sk.rival);
                if held {
                    // The grip sits inside, flush with the outside of its line.
                    let width = sk.snap(px(8.0));
                    let x = if start { left } else { left + stroke - width };
                    let grip = Bounds::new(point(x, p_top(b)), size(width, px(24.0)));
                    cap(window, grip, sk, sk.rival, false);
                }
            }
            let room = f32::from(clip(z) - clip(a));
            if room > 72.0 * super::skin::zoom() {
                let from = clip(a) + px(if held { 14.0 } else { 6.0 });
                print(sk, p.pack.clone(), point(from, p_top(b) + px(10.0)), sk.rival, TextAlign::Left, window, cx);
            }
        }
        for c in &self.cuts {
            quad(window, sk.snap(x(*c)), p.origin.y, sk.snap(px(1.0)), p.size.height, fade(sk.ink_soft, 0.55));
        }
        // how sure the goblins are, as a floor of light under the lines
        for w in self.conf.windows(2) {
            let (a, z) = (clip(x(w[0].0)), clip(x(w[1].0)));
            quad(window, a, b.origin.y + b.size.height - px(4.0), z - a + px(0.5), px(4.0), mix(sk.shade, sk.hi, w[0].1));
        }
        let line = |pts: &[Action], c: Rgba, w: f32, dash: bool, window: &mut Window| {
            let mut path = PathBuilder::stroke(px(w));
            if dash {
                path = path.dash_array(&[px(6.0), px(4.0)]);
            }
            for (i, a) in pts.iter().enumerate() {
                let at = point(x(a.at as f64), y(a.pos as f64));
                if i == 0 {
                    path.move_to(at)
                } else {
                    path.line_to(at)
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, c);
            }
        };
        if self.rival.len() > 1 {
            line(&self.rival, sk.rival, 1.5, self.span < 40_000.0, window);
        }
        for w in self.actions.windows(2) {
            line(w, heat(speed(&w[0], &w[1])), 2.5, false, window);
        }
        if let Some(limit) = self.limit {
            for w in self.actions.windows(2).filter(|w| speed(&w[0], &w[1]) >= limit) {
                let (a, z) = (clip(x(w[0].at as f64)), clip(x(w[1].at as f64)));
                quad(window, a, p.origin.y + p.size.height + px(2.0), z - a, px(3.0), sk.warn);
            }
        }
        let room = f32::from(p.size.width) / self.actions.len().max(1) as f32 > 9.0;
        for a in &self.actions {
            let mine = self.pins.contains(&a.at);
            let at = point(x(a.at as f64), y(a.pos as f64));
            if mine {
                let dot = centered(sk, at, 8.0, 8.0);
                window.paint_quad(fill(dot.dilate(sk.snap(px(1.0))), sk.bg));
                window.paint_quad(fill(dot, sk.warn));
            } else if room {
                window.paint_quad(fill(centered(sk, at, 5.0, 5.0), sk.ink));
            }
        }
        let mid = b.origin.x + b.size.width / 2.0;
        // down to the times, not through them
        marker(window, sk, Bounds::new(b.origin, size(b.size.width, b.size.height - px(AIR.1))), mid, px(2.0), sk.hi_bright);
    }
}

fn overview(sk: &Skin, l: &Look, now: f64, span: f64, pins: &[i64], b: Bounds<Pixels>, window: &mut Window) {
    quad(window, b.origin.x, b.origin.y, b.size.width, b.size.height, sk.shade);
    let w = f32::from(b.size.width).max(1.0);
    if l.dur <= 0.0 {
        return;
    }
    let line = Bounds::new(b.origin, size(b.size.width, b.size.height - px(8.0)));
    super::trace::paint(window, line, &l.actions, l.t0, l.dur);
    let x = |t: f64| b.origin.x + raw(((t - l.t0) / l.dur) as f32 * w);
    let h = sk.snap(px(6.0));
    let marks = Bounds::new(point(b.left(), b.bottom() - h), size(b.size.width, h));
    for d in &l.diffs {
        marker(window, sk, marks, x(d[0] as f64) + px(1.0), px(2.0), sk.rival);
    }
    for p in pins {
        marker(window, sk, marks, x(*p as f64) + px(0.5), px(3.0), sk.warn);
    }
    let half = raw((span / l.dur) as f32 * w / 2.0);
    quad(window, x(now) - half, b.origin.y, half * 2.0, b.size.height, fade(sk.ink, 0.12));
    marker(window, sk, b, x(now), px(2.0), sk.hi_bright);
}

impl Bench {
    fn gauge(&self, sk: &Skin, now: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let (a, b_) = match &self.look {
            Some(l) => (
                Some(level_at(&l.actions, now)),
                (!l.rival.is_empty()).then(|| level_at(&l.rival, now)),
            ),
            None => (None, None),
        };
        let sk2 = sk.clone();
        let ink = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let sk = &sk2;
            let w = gauge_well(b);
            quad(window, w.origin.x, w.origin.y, w.size.width, w.size.height, sk.shade);
            for i in 0..=20 {
                // Both endpoint ticks belong inside the well.
                let y = (w.origin.y + w.size.height * (i as f32 / 20.0)).min(w.bottom() - sk.hair());
                let long = i % 5 == 0;
                quad(window, w.origin.x, y, if long { px(12.0) } else { px(6.0) }, sk.hair(), sk.edge);
                quad(window, w.origin.x + w.size.width - px(6.0), y, px(6.0), sk.hair(), sk.edge);
            }
            let mid = b.origin.x + b.size.width / 2.0;
            let show = |v: f64| format!("{:03}", v.round() as i64);
            if let Some(v) = a {
                let y = w.origin.y + w.size.height * (1.0 - (v / 100.0) as f32);
                let foot = w.origin.y + w.size.height;
                quad(window, w.origin.x + px(16.0), y, w.size.width - px(32.0), foot - y, sk.hi_dim);
                // the handle: something to take hold of, and it is
                let knob = Bounds::new(point(w.origin.x + px(5.0), y - px(8.0)), size(w.size.width - px(10.0), px(16.0)));
                cap(window, knob, sk, sk.hi_bright, false);
                print(sk, show(v), point(mid, b.origin.y + px(CTL / 2.0)), sk.hi_bright, TextAlign::Center, window, cx);
            }
            if let Some(v) = b_ {
                let y = w.origin.y + w.size.height * (1.0 - (v / 100.0) as f32);
                for (dy, h) in [(-4.0, 2.0), (2.0, 2.0)] {
                    quad(window, w.origin.x, y + px(dy), w.size.width, px(h), sk.rival);
                }
                let foot = b.origin.y + b.size.height - px(CTL / 2.0);
                print(sk, show(v), point(mid, foot), sk.rival, TextAlign::Center, window, cx);
            }
        };
        div().relative().flex_none().w(px(72.0)).h_full().bg(sk.panel).child(
            surface("gauge", &cx.entity(), false, ink, |b, t, at, _, cx| b.on_gauge(t, at, cx)).size_full(),
        )
    }

    fn picture(&mut self, sk: &Skin, now: f64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let screen = div().relative().flex_1().min_w_0().h_full().bg(sk.shade);
        let Some(p) = &mut self.player else {
            let error = self.look.as_ref().and_then(|l| l.error.clone());
            let busy = error.is_none().then(|| div().w(px(160.0)).child(demo::wait("bench", Duration::ZERO, sk, cx)));
            let words = match error {
                Some(e) => e,
                None => t!("bench.opening").to_string(),
            };
            return screen.flex().flex_col().items_center().justify_center().gap(px(16.0)).p(px(24.0))
                .child(demo::show("bench", Mood::Work).w(px(320.0)).h(px(SCREEN)))
                .child(sk.prose(words))
                .children(busy);
        };
        let (img, aspect) = (p.picture(window), p.aspect());
        let failed = p.error();
        let pending = img.is_none() && failed.is_none();
        let view = self.look.as_ref().and_then(|l| l.crop.as_ref().map(|c| (c, l.t0)));
        let rect = view.filter(|_| self.crop).and_then(|(c, t0)| {
            let i = c.segs.partition_point(|s| s.t_ms <= now - t0).checked_sub(1)?;
            let s = &c.segs[i];
            Some((s.x as f32, s.y as f32, s.w as f32, s.h as f32))
        });
        let overlay = sk.clone();
        let screen = screen.child(
            gpui::canvas(
                |_, _, _| {},
                move |b: Bounds<Pixels>, _, window: &mut Window, cx| {
                    let at = player::fit(b, aspect);
                    if let Some(img) = img {
                        player::show(window, cx, at, img);
                    }
                    if let Some(r) = rect {
                        super::crop::mask(window, &overlay, at, r, overlay.warn);
                    }
                },
            )
            .absolute()
            .size_full(),
        ).children(pending.then(|| demo::awaited("video", sk, cx)));
        let screen = match failed {
            Some(e) => screen.child(div().absolute().top_2().left_2().px(px(GAP)).py(px(4.0)).bg(sk.bg).child(sk.label(e).text_color(sk.danger))),
            None => screen,
        };
        if !self.crop {
            return screen;
        }
        let words = match view {
            Some((c, _)) => t!("bench.crop.reading", zoom = format!("{:.2}", c.zoom), esc = format!("{:.1}", c.escape_share * 100.0)),
            None => t!("bench.crop.whole").to_string(),
        };
        screen.child(div().absolute().bottom(px(PAD)).left(px(PAD)).h(px(24.0)).flex().items_center().px(px(GAP)).bg(fade(sk.bg, 0.8)).child(sk.label(words)))
    }

    fn transport(&self, sk: &Skin, now: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.player.as_ref();
        let playing = p.is_some_and(|p| p.playing());
        let rate = p.map_or(1.0, |p| p.rate());
        let l = self.look.as_ref();
        let end = l.map_or(0.0, |l| l.t0 + l.dur);
        // where the window is narrow the switches go on a line of their own
        let gap = if self.points { 6.0 } else { GAP };
        let mut row = div().flex().flex_wrap().flex_none().items_center().gap_x(px(gap)).gap_y(px(4.0)).px(px(PAD)).py(px((BAR - CTL) / 2.0)).min_h(px(BAR))
            .child(sk.sign("prev", Mark::Back, Tone::Plain).on_click(act(cx, "prev")).tooltip(hint::<Self>("prev", t!("bench.key.reversal"))))
            .child(
                sk.sign("play", if playing { Mark::Stop } else { Mark::Right }, Tone::Go)
                    .on_click(act(cx, "play"))
                    .tooltip(hint::<Self>("play", t!("bench.key.play"))),
            )
            .child(sk.sign("next", Mark::Forward, Tone::Plain).on_click(act(cx, "next")).tooltip(hint::<Self>("next", t!("bench.key.reversal"))))
            .child(sk.digits(super::running_clock(now, 3, end), 20.0).pl(px(4.0)))
            .child(sk.label(format!("/ {}", clock(end, 0))).when(!self.points, |d| d.pr(px(GAP))));
        const RATES: [f64; 4] = [0.25, 0.5, 1.0, 2.0];
        // slowed down is said wherever it was asked for
        let rates = (self.points || (rate - 1.0).abs() > 1e-6).then(|| sk.choice(
            "rate",
            None,
            RATES.map(|r| (r, SharedString::from(format!("×{r}")))),
            RATES.iter().position(|r| (r - rate).abs() < 1e-6),
            cx,
            |b: &mut Self, r, _, _| {
                if let Some(p) = &mut b.player {
                    p.set_rate(r);
                }
            },
        ));
        row = row.children(rates);
        for (id, words, on, shown) in [
            ("loud", (if self.loud { Icon::Loud } else { Icon::Mute }, t!("bench.sound")), self.loud, true),
            ("crop", (Icon::Crop, t!("bench.crop")), self.crop, self.points || self.crop),
        ] {
            row = row.children(shown.then(|| sk.check(id, words, on).when(!self.points, |d| d.ml(px(GAP))).on_click(act(cx, id))));
        }
        // A 100-position move in one millisecond needs six digits. Pad after
        // the units with digit-width spaces so the label stays next to the value.
        let reading = |key, value: f64| {
            let n = format!("{value:03.0}");
            let mut s = t!(key, n = n);
            s.extend((n.len()..6).map(|_| '\u{2007}'));
            s
        };
        let limit = limit(&self.script().desk.lock().unwrap().take.params);
        let going = l.filter(|_| self.points).map(|l| (pace(&l.actions, now), travel(&l.actions, now - 1000.0, now)));
        let near = going.zip(limit).is_some_and(|(g, limit)| g.0 >= limit);
        let figure = |id: &'static str, s: String, help: &'static str| sk.label(s).measured(id).tooltip(tip(help));
        row.children(going.map(|g| figure("speed", reading("bench.speed", g.0), t!("bench.speed.title")).when(near, |d| d.text_color(sk.warn))))
            .children(going.map(|g| figure("travel", reading("bench.travel", g.1), t!("bench.travel.title"))))
            .children(going.zip(limit).map(|_| figure("near", t!("bench.nearlimit").to_string(), t!("bench.nearlimit.title"))
                .text_color(sk.warn).when(!near, |d| d.invisible())))
            .child(div().flex_1())
            .child(sk.check("points", t!("bench.points"), self.points).on_click(act(cx, "points")).tooltip(hint::<Self>("points", t!("bench.points.title"))))
    }

    fn tracker(&mut self, sk: &Skin, now: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.look.as_ref();
        let n = l.map_or(0, |l| l.actions.len());
        let row = l.map_or(0, |l| l.actions.partition_point(|a| a.at as f64 <= now + 1.0).saturating_sub(1));
        if row != self.row {
            self.row = row;
            self.list.scroll_to_item(row, ScrollStrategy::Center);
        }
        let has_b = l.is_some_and(|l| !l.rival.is_empty());
        let head = div().flex().flex_none().items_center().gap(px(GAP)).px(px(PAD)).h(px(CTL))
            .child(sk.label(t!("bench.col.time")).w(px(80.0)))
            .child(sk.label(t!("bench.col.pos")).w(px(32.0)))
            .child(sk.label(t!("bench.col.speed")).w(px(48.0)))
            .child(sk.label(if has_b { t!("bench.col.rival") } else { "" }).text_color(sk.rival));
        let list = gpui::uniform_list(
            "tracker",
            n,
            cx.processor(move |b: &mut Self, range: std::ops::Range<usize>, window, cx| {
                let sk = Skin::now(window, cx);
                let pins: Vec<i64> = b.take().edits.set().iter().map(|p| p.at).collect();
                let Some(l) = &b.look else { return Vec::new() };
                range
                    .filter_map(|i| {
                        let a = *l.actions.get(i)?;
                        let v = if i == 0 { 0.0 } else { speed(&l.actions[i - 1], &a) };
                        let up = i == 0 || a.pos >= l.actions[i - 1].pos;
                        let (here, mine) = (i == b.row, pins.contains(&a.at));
                        let ink = if mine { sk.warn } else if here { sk.hi_bright } else { sk.ink };
                        let mut row = div()
                            .measured(i)
                            .flex()
                            .gap(px(GAP))
                            .px(px(PAD))
                            .h(px(20.0))
                            .w_full()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(sk.panel2))
                            .child(sk.number(clock(a.at as f64, 3)).w(px(80.0)).text_color(if here { sk.hi_bright } else { sk.ink_soft }))
                            .child(sk.number(format!("{:03}", a.pos)).w(px(32.0)).text_color(ink))
                            .child(
                                div().flex().flex_none().items_center().gap(px(4.0)).w(px(48.0))
                                    .child(super::skin::mark(if up { Mark::Up } else { Mark::Down }, heat(v.max(120.0))))
                                    .child(sk.number(format!("{:03}", v.round() as i64)).text_color(heat(v.max(120.0)))),
                            );
                        if !l.rival.is_empty() {
                            let r = level_at(&l.rival, a.at as f64);
                            let far = (r - a.pos as f64).abs() >= 12.0;
                            row = row.child(
                                sk.number(format!("{:03}", r.round() as i64))
                                    .text_color(if far { sk.rival } else { fade(sk.ink_soft, 0.8) }),
                            );
                        }
                        if here {
                            row = sk.here(row);
                        }
                        Some(row.on_click(cx.listener(move |b, _, _, cx| {
                            b.still();
                            b.seek(a.at as f64);
                            cx.notify();
                        })))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .flex_1();
        sk.plate().flex().flex_col().flex_none().w(px(if has_b { 248.0 } else { 200.0 })).h_full()
            .child(head)
            .child(sk.well().flex().flex_col().flex_1().min_h_0().child(list))
    }

    fn rack(&self, sk: &Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let desk = self.script().desk.lock().unwrap().clone();
        let take = &desk.take;
        let ready = self.ready();
        let (awake, waiting) = (sk, sk.stopping(false));
        let sk = if ready { sk } else { &waiting };
        // two edges for all of it: the names start on one, and every control
        // runs from the second to the far side of the column
        let mut col = div().measured("rack").flex().flex_col().gap(px(GAP)).px(px(PAD)).pb(px(PAD)).overflow_y_scroll().track_scroll(&self.rack).flex_1().min_h_0();
        let head = |s: &'static str, ink| div().flex().flex_none().items_center().h(px(BAR)).child(sk.title(s).text_color(ink).flex_1());

        let drafted = desk.take == desk.base;
        col = col.child(
            head(t!("bench.style"), sk.ink)
                .children((!drafted).then(|| sk.quiet("reset", (Icon::Back, t!("bench.reset"))).mr(px(-GAP)).on_click(act(cx, "reset")))),
        );
        if self.names.len() > 1 {
            col = col.child(
                self.named(sk, "k-model", t!("bench.script"), bt("help", "model.body"))
                    .child(self.picker.field(sk, &self.names, &take.pack, cx, |b| &mut b.picker, Self::set_model)),
            );
        }
        // under the model they are taken from it
        for (i, p) in take.edits.passages.iter().enumerate() {
            let (p, from) = (p.clone(), p.from as f64);
            let when = format!("{} – {}", clock(from, 1), clock(p.to as f64, 1));
            col = col.child(
                div().flex().flex_none().items_center().gap(px(GAP)).h(px(CTL))
                    .child(
                        sk.reach(div().measured(("passage", i)), Vec::new()).flex().flex_1().min_w_0().h_full().items_center().gap(px(GAP)).cursor_pointer().rounded(px(super::skin::ROUND)).pl(px(14.0))
                            .hover(|d| d.bg(sk.panel2))
                            .child(sk.label(when).flex_none())
                            .child(sk.label(p.pack.clone()).text_color(sk.rival).min_w_0().overflow_hidden().text_ellipsis())
                            .tooltip(tip(t!("bench.passage.go")))
                            .on_click(cx.listener(move |b, _, _, cx| {
                                b.still();
                                b.seek(from);
                                cx.notify();
                            })),
                    )
                    .child(sk.tool(("unpassage", i), Icon::Back).tooltip(tip(t!("bench.passage.remove"))).on_click(cx.listener(move |b, _, _, cx| {
                        b.change(true, |t| t.edits.passages.retain(|q| *q != p));
                        cx.notify();
                    }))),
            );
        }
        // a closed drawer says how many in it are changed: nothing that has a
        // say may hide
        for g in GROUPS {
            let (first, finer) = (&g.knobs[0], &g.knobs[1..]);
            let open = self.drawers.iter().any(|d| d == first.name);
            let inside = finer.iter().filter(|k| changed(k, &take.params)).count();
            col = col.child(self.knob(sk, first, Some((open, inside)), take, cx));
            // without smoothing there is no speed to smooth at
            for k in finer.iter().filter(|k| open && (k.name != "cutease" || (k.live)(&take.params))) {
                col = col.child(self.knob(sk, k, None, take, cx));
            }
        }

        // what lies under the script. The buttons that need something there
        // come with it
        let rivals = self.rivals();
        let on = rivals.iter().position(|r| *r == desk.rival);
        let some = rivals.len() > 1;
        let named = rivals.into_iter().map(|r| {
            let words = match &r {
                Rival::None => t!("bench.compare.none").to_string(),
                Rival::Model(m) => m.clone(),
                Rival::Pinned => t!("bench.compare.pinned").to_string(),
                Rival::Before => t!("bench.compare.before").to_string(),
                Rival::File(p) => p.file_stem().unwrap_or_default().to_string_lossy().chars().take(20).collect(),
            };
            (r, words.into())
        });
        // the same place on every screen: what comes after this
        let last = self.idx + 1 == self.scripts.len();
        let sk = awake;
        // the question that is open comes before the next script, on the same keys
        let foot = div().flex().flex_col().flex_none().child(sk.seam()).child(if let Some(p) = &self.trial {
            div().p(px(PAD)).flex().flex_col().gap(px(GAP))
                .child(
                    div().flex().items_center().gap(px(GAP))
                        .child(sk.bold(sk.text(format!("{} – {}", clock(p.from as f64, 1), clock(p.to as f64, 1)))).flex_none())
                        .child(sk.text(p.pack.clone()).text_color(sk.rival).min_w_0().overflow_hidden().text_ellipsis()),
                )
                .child(sk.prose(t!("bench.here.hint")))
                .child(
                    div().flex().gap(px(GAP))
                        .child(sk.main("discard", (Icon::Back, t!("bench.here.discard")), Tone::Plain).flex_1().on_click(act(cx, "back")).tooltip(hint::<Self>("back", t!("bench.here.discard"))))
                        .child(sk.main("apply", (Icon::Check, t!("bench.here.apply")), Tone::Go).flex_1().on_click(act(cx, "onward")).tooltip(hint::<Self>("onward", t!("bench.here.apply")))),
                )
        } else {
            div().p(px(PAD)).child(
                sk.main("onward", if last { (Icon::Check, t!("bench.done")) } else { (Icon::Onward, t!("bench.next")) }, Tone::Go)
                    .on_click(act(cx, "onward"))
                    .tooltip(hint::<Self>("onward", t!("bench.next.title"))),
            )
        });
        let plate = |col: gpui::Stateful<Div>| sk.plate().flex().flex_col().flex_none().w(px(SIDE)).h_full()
            .child(
                div().relative().flex().flex_col().flex_1().min_h_0()
                    .child(col.when(!ready, |d| d.opacity(super::skin::OFF)))
                    .children((!ready).then(|| div().absolute().inset_0().block_mouse_except_scroll())),
            )
            .child(foot);
        let half = |b: gpui::Stateful<Div>| b.flex_1().px(px(4.0)).justify_center();
        let sk = if ready { sk } else { &waiting };
        col = col.child(sk.fold("versus", t!("bench.compare"), self.versus).mt(px(GAP)).on_click(act(cx, "versus")).tooltip(hint::<Self>("versus", t!("bench.compare.title"))));
        if !self.versus {
            return plate(col);
        }
        col = col.children(some.then(|| sk.choice("rival", Some(FULL), named, on, cx, |b: &mut Self, r, _, _| b.against(r)).w_full()));
        if let Rival::Model(m) = &desk.rival {
            col = col.child(
                sk.button("here", (Icon::Robot, t!("bench.here", model = m)), if self.trial.is_some() { Tone::Off } else { Tone::Plain }).w_full().justify_center()
                    .on_click(act(cx, "here"))
                    .tooltip(hint::<Self>("here", t!("bench.here.title"))),
            );
        }
        col = col.child(
                div().flex().flex_none().gap(px(GAP))
                    .child(half(sk.button("keep", (Icon::Copy, t!("bench.keep")), Tone::Plain)).on_click(act(cx, "keep")).tooltip(hint::<Self>("keep", t!("bench.keep.title"))))
                    .child(half(sk.button("rival-file", (Icon::Folder, t!("bench.compare.file")), Tone::Plain)).on_click(cx.listener(|b, _, window, cx| b.open_file(window, cx)))),
        );
        if desk.rival != Rival::None {
            col = col.child(
                div().flex().flex_none().gap(px(GAP))
                    .child(half(sk.button("swap", (Icon::Swap, t!("bench.swap")), Tone::Plain)).on_click(act(cx, "swap")).tooltip(hint::<Self>("swap", t!("bench.swap.title"))))
                    .child(
                        div().flex().flex_1().items_center()
                            .child(sk.sign("diff-", Mark::Left, Tone::Plain).w(px(CTL)).on_click(act(cx, "diff-")).tooltip(hint::<Self>("diff-", t!("bench.key.diff"))))
                            .child(div().flex_1().flex().justify_center().child(sk.label(t!("bench.differences"))))
                            .child(sk.sign("diff+", Mark::Right, Tone::Plain).w(px(CTL)).on_click(act(cx, "diff+")).tooltip(hint::<Self>("diff+", t!("bench.diff.next")))),
                    ),
            );
        }
        plate(col)
    }

    /// A name on the first edge, and room for its control from the second on.
    fn named(&self, sk: &Skin, id: &str, name: &'static str, help: &'static str) -> Div {
        div().flex().flex_none().items_center().gap(px(GAP)).min_h(px(CTL)).child(
            sk.label(name).measured(SharedString::from(id.to_string())).w(px(NAME)).flex_none().whitespace_normal().tooltip(tip(help)),
        )
    }

    /// One control. The first of a group has a drawer, `Some` of whether it is
    /// open and how many in it are changed; the names of those in it start where
    /// the first one's does.
    fn knob(&self, sk: &Skin, k: &'static Knob, drawer: Option<(bool, usize)>, t: &Take, cx: &mut Context<Self>) -> impl IntoElement {
        let live = (k.live)(&t.params);
        // a number that means nothing now is not turned by accident either
        let quiet = if live { sk.clone() } else { sk.stopping(false) };
        let shut = || div().absolute().inset_0().block_mouse_except_scroll();
        let (words, help) = (sk.label(bt("knob", k.name)), bt("help", &format!("{}.body", k.help)));
        let id = SharedString::from(format!("k-{}", k.name));
        const SIGN: f32 = 14.0;
        let name = match drawer {
            Some((open, inside)) => sk.reach(div().measured(id), Vec::new()).flex().items_center().cursor_pointer().rounded(px(super::skin::ROUND))
                .hover(|d| d.bg(sk.panel2))
                .child(div().w(px(SIGN)).flex_none().child(super::skin::mark(if open { Mark::Down } else { Mark::Shut }, sk.hi)))
                .child(words.text_color(sk.ink))
                .children((inside > 0 && !open).then(|| {
                    div().measured(SharedString::from(format!("n-{}", k.name))).flex_none().h(px(18.0)).ml(px(3.0))
                        .child(sk.label(inside.to_string()).text_size(px(10.0)).text_color(sk.warn))
                }))
                .tooltip(tip(match inside {
                    0 => format!("{help}\n\n{}", t!("bench.fine.title")),
                    n => format!("{help}\n\n{}\n\n{}", t!("bench.fine.changed", n = n), t!("bench.fine.title")),
                }))
                .on_click(cx.listener(move |b, _, _, cx| {
                    let n = b.drawers.len();
                    b.drawers.retain(|d| d != k.name);
                    if b.drawers.len() == n {
                        b.drawers.push(k.name.to_string());
                    }
                    cx.notify();
                })),
            None => div().measured(id).flex().items_center().pl(px(SIGN)).child(words).tooltip(tip(help)),
        };
        let sk = &quiet;
        let row = div().relative().flex().flex_none().items_center().gap(px(GAP)).min_h(px(CTL))
            .child(name.w(px(NAME)).h(px(CTL)).flex_none().when(!live, |d| d.opacity(super::skin::OFF)));
        let dim = |d: Div| d.when(!live, |d| d.opacity(super::skin::OFF));
        let held = div().relative().flex().flex_1().min_w_0().items_center().gap(px(GAP));
        let held = match &k.kind {
            Kind::Pick { opts, get, .. } => {
                let cur = get(&t.params);
                held.child(sk.choice(
                    k.name,
                    Some(FIELD),
                    opts.iter().map(|o| (*o, super::capital(bt("preset", o)).into())),
                    opts.iter().position(|o| *o == cur),
                    cx,
                    move |b: &mut Self, o: &'static str, _, _| b.pick(k, o),
                ).w_full())
            }
            Kind::Num { lo, hi, get, own, .. } => {
                let v = get(&t.params, &self.house);
                let share = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
                let (own, sk2) = (own(&t.params), sk.clone());
                let words = shown(k, v);
                let ink = move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                    slider(&sk2, b, share, own, words, window, cx);
                };
                let step = |d: f64| {
                    cx.listener(move |b: &mut Self, _: &gpui::ClickEvent, _, cx| {
                        b.step_num(k.name, d);
                        cx.notify();
                    })
                };
                let small = |id: String, m: Mark| {
                    sk.press(SharedString::from(id), Tone::Plain).tab_stop(false).w(px(CTL)).h(px(CTL)).justify_center().child(super::skin::mark(m, sk.ink))
                };
                held.child(small(format!("{}-less", k.name), Mark::Less).on_click(step(-1.0)))
                    .child(
                        sk.reach(div().measured(SharedString::from(format!("{}-slide", k.name))), Vec::new())
                            .on_key_down(cx.listener(move |b: &mut Self, e: &KeyDownEvent, _, cx| {
                                let d = match e.keystroke.key.as_str() {
                                    "left" => -1.0,
                                    "right" => 1.0,
                                    _ => return,
                                };
                                b.step_num(k.name, if e.keystroke.modifiers.shift { d * 10.0 } else { d });
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .flex_1().h(px(CTL)).cursor_pointer().child(
                            surface(k.name, &cx.entity(), false, ink, move |b, t, at, _, cx| b.on_knob(k, t, at, cx)).size_full(),
                        ),
                    )
                    .child(small(format!("{}-more", k.name), Mark::More).on_click(step(1.0)))
            }
        };
        row.child(dim(held).children((!live).then(shut)))
    }

    /// Points placed and taken out by hand.
    fn edited(&self) -> bool {
        !self.script().desk.lock().unwrap().take.edits.is_empty()
    }

    fn head(&self, sk: &Skin, now: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.look.as_ref();
        let sure = l.and_then(|l| {
            let i = l.conf.partition_point(|c| c.0 <= now).checked_sub(1)?;
            Some(format!("{:.0}%", l.conf[i].1 * 100.0))
        });
        let n = l.map_or(0, |l| l.actions.len());
        let edited = self.edited();
        let many = self.scripts.len() > 1;
        div().flex().flex_none().items_center().gap(px(GAP)).px(px(PAD)).h(px(BAR))
            .when(many, |d| {
                d.child(sk.sign("script-", Mark::Left, if self.idx == 0 { Tone::Off } else { Tone::Plain }).on_click(act(cx, "script-")))
                    .child(sk.label(format!("{}/{}", self.idx + 1, self.scripts.len())))
                    .child(sk.sign("script+", Mark::Right, if self.idx + 1 == self.scripts.len() { Tone::Off } else { Tone::Plain }).on_click(act(cx, "script+")))
            })
            .child(sk.bold(sk.text(self.script().name.clone())).flex_1().min_w_0().overflow_hidden().text_ellipsis())
            .children(self.styler.busy().then(|| div().w(px(80.0)).child(demo::wait("styling", Duration::from_millis(250), sk, cx))))
            .children(edited.then(|| sk.label(t!("bench.edits")).text_color(sk.warn)))
            .children(self.points.then(|| sk.label(t!("bench.conf", pct = format!("{:\u{2007}>4}", sure.as_deref().unwrap_or("--"))))))
            .children(self.points.then(|| sk.label(t!("bench.actions", n = n)).pl(px(GAP)).text_color(sk.ink_soft)))
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/bench.rs");

impl Render for Bench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sk = Skin::now(window, cx);
        let again = self.player.as_mut().is_some_and(|p| p.tick());
        if again {
            window.request_animation_frame();
        }
        let now = self.now();
        let desk = self.script().desk.lock().unwrap().clone();
        let span = desk.span_s * 1000.0;
        let held = match self.grab {
            Some(Grab::Vertex { to, .. }) => to,
            Some(Grab::Gauge { to, .. }) => Some(to),
            _ => None,
        };
        let pins: Vec<i64> = desk.take.edits.set().iter().chain(&held).map(|p| p.at).collect();
        let (t0, t1) = (now - span / 2.0, now + span / 2.0);
        let ink = self.look.as_ref().map(|l| {
            let within = |s: &[[i64; 2]]| -> Vec<[i64; 2]> {
                s.iter().filter(|s| s[1] as f64 > t0 && (s[0] as f64) < t1).copied().collect()
            };
            Ink {
                sk: sk.clone(),
                now,
                span,
                actions: seen(&l.actions, t0, t1),
                rival: seen(&l.rival, t0, t1),
                pins: pins.clone(),
                cuts: l.cuts.iter().filter(|c| **c > t0 && **c < t1).copied().collect(),
                filler: within(&l.filler),
                rare: within(&l.artifacts),
                passages: desk.take.edits.passages.clone(),
                trial: self.trial.clone(),
                limit: limit(&desk.take.params).filter(|_| self.points),
                conf: {
                    let i = l.conf.partition_point(|c| c.0 < t0).saturating_sub(1);
                    let j = (l.conf.partition_point(|c| c.0 <= t1) + 1).min(l.conf.len());
                    l.conf[i.min(j)..j].to_vec()
                },
            }
        });
        let me = cx.entity();
        let strip = surface(
            "strip",
            &me,
            true,
            move |b, window, cx| {
                if let Some(i) = ink {
                    window.with_content_mask(Some(gpui::ContentMask { bounds: b }), |w| i.strip(b, w, cx));
                }
            },
            |b, t, at, _, cx| b.on_strip(t, at, cx),
        );
        let (view, sk2) = (me.clone(), sk.clone());
        let over = surface(
            "overview",
            &me,
            true,
            move |b, window, cx| {
                if let Some(l) = &view.read(cx).look {
                    overview(&sk2, l, now, span, &pins, b, window);
                }
            },
            |b, t, at, _, cx| b.on_overview(t, at, cx),
        );
        // the video gives way before the strip does: timing is read off both,
        // and a strip too low to read is no strip
        let body = div().flex().size_full().min_h_0()
            .child(
                div().flex().flex_col().flex_1().min_w_0().h_full()
                    .child(self.head(&sk, now, cx))
                    .child(
                        div().flex().flex_1().min_h_0()
                            .child(div().flex().flex_1().min_w_0()
                                .child(sk.well().flex().flex_1().min_w_0().p(px(PAD)).child(self.picture(&sk, now, window, cx)))
                                .children(self.points.then(|| self.gauge(&sk, now, cx))))
                            .children(self.points.then(|| self.tracker(&sk, now, cx))),
                    )
                    .child(self.transport(&sk, now, cx))
                    .child(sk.well().flex_none().h(px(44.0)).cursor_pointer().child(over.size_full()))
                    .child(sk.seam())
                    .child(sk.well().flex_none().h(px(208.0)).child(strip.size_full())),
            )
            .child(self.rack(&sk, cx));
        let said = self.said.as_ref().map(|s| super::snack(&sk, s.0.clone(), None));
        frame(self, &sk, cx, div().relative().size_full().child(body).children(said))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A style is told by what is different about it, and the house's own has
    /// nothing to tell.
    #[test]
    fn a_style_is_told_by_what_is_changed() {
        let mut p = crate::style::Params::default();
        assert_eq!(told(&p), "");
        (p.intensity, p.max_speed) = (1.5, 0.0);
        assert_eq!(told(&p), format!("{} 1.50, {} {}", bt("knob", "intensity"), bt("knob", "maxspeed"), t!("common.off")));
        // a switch and a preset say it once, without the numbers they set
        let mut p = crate::style::Params { cut_ease: 0.0, ..Default::default() };
        crate::style::FillerPreset::Bursts.apply(&mut p);
        let words = |knob, preset| format!("{} {}", bt("knob", knob), bt("preset", preset));
        assert_eq!(told(&p), format!("{}, {}", words("cutsmooth", "off"), words("filler", "bursts")));
    }

    #[test]
    fn pins_stop_at_the_first_and_last_playable_millisecond() {
        let mut l = Look { dur: 1000.9, ..Default::default() };
        assert_eq!(pin_time(None, 0.0), None);
        assert_eq!(pin_time(Some(&Look::default()), 0.0), None);
        assert_eq!(pin_time(Some(&l), -250.0), Some(0));
        assert_eq!(pin_time(Some(&l), 1250.0), Some(1000));
        l.t0 = 500.5;
        assert_eq!(pin_time(Some(&l), 50.0), Some(501));
        assert_eq!(pin_time(Some(&l), 1234.6), Some(1235));
        assert_eq!(pin_time(Some(&l), 1700.0), Some(1501));
    }

    #[test]
    fn the_strip_keeps_a_vertex_either_side_of_what_shows() {
        let a: Vec<Action> = (0..10).map(|i| Action { at: i * 1000, pos: 50 }).collect();
        let s = seen(&a, 3500.0, 5500.0);
        assert_eq!(s.iter().map(|a| a.at).collect::<Vec<_>>(), [3000, 4000, 5000, 6000]);
        assert!(seen(&[], 0.0, 1.0).is_empty());
        assert_eq!(seen(&a, 20_000.0, 30_000.0).len(), 1);
    }

    #[test]
    fn speed_and_travel_are_read_off_the_script() {
        let a = [Action { at: 0, pos: 0 }, Action { at: 500, pos: 100 }, Action { at: 1000, pos: 40 }, Action { at: 3000, pos: 40 }];
        assert_eq!((pace(&a, 250.0), pace(&a, 700.0), pace(&a, 2000.0), pace(&a, 9000.0), pace(&[], 1.0)), (200.0, 120.0, 0.0, 0.0, 0.0));
        assert_eq!(travel(&a, 0.0, 1000.0), 160.0);
        assert!((travel(&a, 250.0, 750.0) - 80.0).abs() < 1e-9);
        assert_eq!((travel(&a, -1000.0, 0.0), travel(&a, 1500.0, 2500.0), travel(&[], 0.0, 1000.0)), (0.0, 0.0, 0.0));
        let p = crate::style::Params::default();
        assert_eq!(limit(&crate::style::Params { max_speed: 0.0, ..p }), None);
        assert_eq!(limit(&crate::style::Params { max_speed: 400.0, ..p }), Some(380.0));
    }
}
