//! The board: every video of the batch, and where it stands.
//!
//! It is read from across the room and after two hours away, so its first two
//! lines answer what one comes for: how long it still takes, and whether
//! anything here needs me -- with one button that goes through all that does.

use super::Measured;
use super::Instant;
use std::time::Duration;

use gpui::{
    div, prelude::*, Context, EventEmitter, FocusHandle,
    Rgba, ScrollStrategy, UniformListScrollHandle, Window,
};

use super::engine::{Engine, Job, JobState, Phase, Summary};
use super::demo::{self, Mood};
use super::stage::{self, Act};
use super::trace::{trace, Traces};
use super::skin::{cmd, px, Cmd, Icon, Skin, Tone, BAR, GAP, PAD, ROW, SIDE};
use super::{about, act, clock, frame, hint, human, tip, Screen};
use crate::lang::{fill, t as word};
use crate::settings::Keep;
use crate::t;

pub enum Open {
    Bench(u64),
    Aim(u64),
    Crop(u64),
    /// Change the crop of one that is over.
    Recrop(u64),
    /// Delete the large working files of one that is over.
    Free(u64),
    /// What the working files take.
    Files,
    Den,
}

/// How long it can be asked back.
const REGRET: Duration = Duration::from_secs(8);

pub struct Board {
    focus: FocusHandle,
    /// The one thing to do with the video the cursor is on.
    main: FocusHandle,
    engine: Engine,
    pub at: usize,
    list: UniformListScrollHandle,
    /// Taken off the list, and thrown away once nobody has asked for it back.
    gone: Option<(String, Instant)>,
    pub traces: Traces,
    /// The stages of the one selected are spelled out.
    details: bool,
    /// Asked once whether the files of this one are to go.
    sure: Option<u64>,
    /// Only the scripts named by the first click may be replaced together.
    replace: Vec<u64>,
}

impl EventEmitter<Open> for Board {}

/// What the count of a kind of video goes by, and which ones are of it.
const KINDS: [(Icon, &str, fn(Phase) -> bool); 6] = [
    (Icon::Ask, "board.sum.needs", |p| p.needs_you()),
    (Icon::Play, "board.sum.working", |p| p == Phase::Working),
    (Icon::Clock, "board.sum.waiting", |p| matches!(p, Phase::Waiting | Phase::Checking)),
    (Icon::Done, "board.sum.ready", |p| p == Phase::Ready),
    (Icon::Failed, "board.sum.failed", |p| p == Phase::Failed),
    (Icon::Next, "board.sum.other", |p| matches!(p, Phase::Skipped | Phase::Stopped)),
];

const CMDS: &[Cmd] = &[
    cmd("up", &["up"], "cmd.move"),
    cmd("down", &["down"], ""),
    cmd("home", &["home"], "cmd.ends"),
    cmd("end", &["end"], ""),
    cmd("open", &["enter", "right"], "cmd.openjob"),
    cmd("next", &["space", "j"], "board.act.next"),
    cmd("ride", &["g"], "board.act.ride"),
    cmd("lift", &["shift-up"], "board.act.order"),
    cmd("sink", &["shift-down"], ""),
    cmd("remove", &["delete"], "board.act.remove"),
    cmd("undo", &["ctrl-z"], "bench.key.undo"),
    cmd("den", &["escape", "left"], "cmd.tovideos"),
];

impl Board {
    pub fn new(engine: Engine, window: &mut Window, cx: &mut Context<Self>) -> Board {
        cx.spawn_in(window, async move |this, cx| {
            let mut known = (0, None);
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let ok = this.update(cx, |b, cx| {
                    if b.gone.as_ref().is_some_and(|g| g.1.elapsed() > REGRET || !b.engine.taken_off()) {
                        b.settle();
                        cx.notify();
                    }
                    let now = (b.engine.pulse(), b.engine.left_s().map(about));
                    if known != now {
                        known = now;
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    return;
                }
            }
        })
        .detach();
        // a batch come back to opens on what is to be done with it
        let at = Self::pending(&engine.jobs()).map_or(0, |(i, _)| i);
        Board {
            focus: cx.focus_handle(),
            main: cx.focus_handle().tab_index(0),
            engine,
            at,
            list: UniformListScrollHandle::new(),
            gone: None,
            traces: Traces::default(),
            details: false,
            sure: None,
            replace: Vec::new(),
        }
    }

    fn here(&self) -> Option<std::sync::Arc<Job>> {
        self.engine.jobs().get(self.at).cloned()
    }

    fn go(&mut self, i: usize) {
        self.at = i.min(self.engine.jobs().len().saturating_sub(1));
        self.sure = None;
        self.replace.clear();
        self.list.scroll_to_item(self.at, ScrollStrategy::Nearest);
    }

    /// What wants a person: the first question, then the first script nobody has
    /// looked at.
    fn pending(jobs: &[std::sync::Arc<Job>]) -> Option<(usize, Phase)> {
        let find = |f: &dyn Fn(&JobState) -> bool| jobs.iter().position(|j| f(&j.st.lock().unwrap()));
        find(&|st| st.phase.needs_you())
            .or_else(|| find(&|st| st.phase == Phase::Ready && !st.seen))
            .map(|i| (i, jobs[i].phase()))
    }

    /// Go there and do it. With nothing of the kind, on to what went wrong.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Self::pending(&self.engine.jobs()) {
            Some((i, _)) => {
                self.go(i);
                self.open(window, cx);
            }
            None => self.go_to(|p| p == Phase::Failed),
        }
    }

    /// The next one of a kind, round and round.
    fn go_to(&mut self, kind: impl Fn(Phase) -> bool) {
        let jobs = self.engine.jobs();
        let n = jobs.len();
        if let Some(i) = (1..=n).map(|k| (self.at + k) % n).find(|i| kind(jobs[*i].phase())) {
            self.go(i);
        }
    }

    /// The first one there is still something to do with: where a batch that
    /// was just started is looked at.
    pub fn go_to_work(&mut self) {
        if let Some(i) = self.engine.jobs().iter().position(|j| !j.phase().over()) {
            self.go(i);
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.here() else { return cx.emit(Open::Den) };
        match j.phase() {
            Phase::NeedsAim => cx.emit(Open::Aim(j.id)),
            Phase::NeedsCrop => cx.emit(Open::Crop(j.id)),
            Phase::Ready => cx.emit(Open::Bench(j.id)),
            // this one costs a script: the first Enter shows the button that
            // says so, the next presses it
            Phase::Skipped => window.focus(&self.main, cx),
            Phase::Failed | Phase::Stopped => self.engine.retry(j.id, false),
            _ => {}
        }
    }

    /// Take these off the list, and say so for as long as it can be undone.
    fn put_away(&mut self, ids: Vec<u64>, words: String) {
        let n = self.engine.take_off(&ids);
        if n > 0 {
            let words = if n > ids.len() { t!("board.removed.many", n = n) } else { words };
            self.gone = Some((words, Instant::now()));
            self.go(self.at);
        }
    }

    /// Whether it has a notice of its own up.
    pub fn speaking(&self) -> bool {
        self.gone.is_some()
    }

    /// Nobody asked for them back.
    fn settle(&mut self) {
        self.gone = None;
        self.engine.forget();
    }

    fn colour(sk: &Skin, p: Phase) -> Rgba {
        match p {
            Phase::Working => sk.hi_bright,
            Phase::NeedsAim | Phase::NeedsCrop => sk.warn,
            Phase::Ready => sk.hi,
            Phase::Failed => sk.danger,
            _ => sk.ink_soft,
        }
    }

    /// The sign of a video in this state.
    fn sign(p: Phase) -> Icon {
        match p {
            Phase::Checking | Phase::Waiting => Icon::Clock,
            Phase::Working => Icon::Play,
            Phase::NeedsAim => Icon::Aim,
            Phase::NeedsCrop => Icon::Crop,
            Phase::Ready => Icon::Done,
            Phase::Skipped => Icon::Next,
            Phase::Failed => Icon::Failed,
            Phase::Stopped => Icon::Stop,
        }
    }

    /// What is being done to the one on the card, in words for somebody who
    /// does not know how it is made.
    fn doing(st: &JobState) -> &'static str {
        st.stage
            .as_ref()
            .and_then(|(key, _)| crate::lang::try_t(&key.replace("console.", "board.")))
            .unwrap_or_else(|| word(st.phase.key()))
    }

    // Reserve the same six monospace cells (999.9×) even before the first sample.
    fn speed_reading(rate: &str) -> String {
        format!("{rate:>6}")
    }

    fn speed(st: &JobState) -> Option<String> {
        match st.speed() {
            Some(x) if x > 0.0 && x < 0.05 => Some("<0.1×".into()),
            Some(x) => Some(format!("{x:.1}×")),
            None if st.phase == Phase::Working => Some("—".into()),
            None => None,
        }
    }

    /// What to call the one thing to do with a video in this state.
    fn verb(p: Phase) -> Option<(Icon, &'static str)> {
        Some(match p {
            Phase::NeedsAim => (Icon::Aim, t!("board.act.aim")),
            Phase::NeedsCrop => (Icon::Crop, t!("board.act.crop")),
            Phase::Ready => (Icon::Edit, t!("board.act.bench")),
            Phase::Failed | Phase::Stopped => (Icon::Again, t!("board.act.retry")),
            Phase::Skipped => (Icon::Again, t!("board.act.overwrite")),
            _ => return None,
        })
    }

    /// Do it.
    fn act_on(&mut self, id: u64, p: Phase, window: &mut Window, cx: &mut Context<Self>) {
        match p {
            Phase::Skipped => {
                self.engine.retry(id, true);
                window.focus(&self.focus, cx);
            }
            _ => self.open(window, cx),
        }
    }

    /// What the scene behind it all is about: the video the cursor is on.
    fn act(&mut self, cx: &mut Context<Self>) -> Option<Act> {
        let Some(j) = self.here() else { return Some(Act::Goblin(Mood::Sleep)) };
        Some(match j.phase() {
            Phase::Ready => return self.traces.get(&j.video.with_extension("funscript"), cx, |b| &mut b.traces).map(Act::Script),
            Phase::Working if stage::seeing() => Act::Seeing,
            Phase::Working => Act::Goblin(Mood::Work),
            Phase::Failed => Act::Goblin(Mood::Worry),
            Phase::Waiting | Phase::Skipped | Phase::Stopped => Act::Goblin(Mood::Sleep),
            _ => Act::Goblin(Mood::Idle),
        })
    }

    fn card(&mut self, sk: &Skin, j: &Job, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, script) = (j.id, j.video.with_extension("funscript"));
        let line = if j.phase() == Phase::Ready { self.traces.get(&script, cx, |b| &mut b.traces) } else { None };
        let left = self.engine.left_of(j);
        let st = j.st.lock().unwrap();
        let phase = st.phase;
        let mut col = div().measured("card").flex().flex_col().gap(px(PAD)).min_h_0()
            // the column cuts at its edge, and a button in it reaches past the text
            .mx(px(-GAP)).px(px(GAP)).overflow_y_scroll();
        if let Some(l) = line {
            col = col.child(sk.slot().w_full().h(px(72.0)).flex_none().p(px(GAP)).child(trace(l, None).size_full()));
        }
        let state = if phase == Phase::Working { Self::doing(&st) } else { word(phase.key()) };
        col = col.child(sk.text(j.name.clone()).whitespace_normal()).child(
            div().flex().items_center().gap(px(GAP))
                .child(sk.told(Self::sign(phase), state, Self::colour(sk, phase)).flex_1().min_w_0())
                .children(left.filter(|_| phase == Phase::Working).map(|s| sk.label(t!("board.left", t = about(s))))),
        );
        let speed = Self::speed(&st);
        if let Some(rate) = speed.as_ref() {
            let (label, detail) = if phase == Phase::Working {
                let progress = st.stage_fraction().filter(|_| st.dur_ms > 0.0)
                    .map(|f| format!("{} / {}", super::running_clock(f * st.dur_ms, 0, st.dur_ms), clock(st.dur_ms, 0)));
                (t!("board.speed.stage"), progress)
            } else {
                let elapsed = (st.took_s >= 1.0).then(|| t!("board.ready.facts", t = clock(st.took_s * 1000.0, 0)));
                (t!("board.speed.overall"), elapsed)
            };
            col = col.child(
                div().measured("speed").flex().flex_none().items_center().gap(px(GAP))
                    .child(sk.digits(Self::speed_reading(rate), 16.0)).child(sk.label(label).flex_1())
                    .children(detail.map(|s| sk.number(s).text_color(sk.ink_soft))),
            );
        }
        col = col.children(match phase {
            Phase::Ready if speed.is_none() && st.took_s >= 1.0 => Some(t!("board.ready.facts", t = clock(st.took_s * 1000.0, 0))),
            Phase::Skipped => Some(t!("board.skipped.why").to_string()),
            Phase::NeedsCrop => Some(t!("board.crop.why").to_string()),
            Phase::NeedsAim => Some(t!("board.aim.why").to_string()),
            _ => None,
        }.map(|s| sk.prose(s)));
        if phase == Phase::Ready && st.unchecked {
            col = col.child(sk.prose(t!("board.unchecked")).text_color(sk.warn));
        }
        if let Some(k) = st.kept.as_ref().filter(|_| phase == Phase::Ready) {
            col = col.child(sk.prose(t!("board.kept", name = k)));
        }
        if let Some(f) = &st.failure {
            if let Some(s) = &f.stage {
                col = col.child(sk.prose(t!("board.why.during", stage = s)).text_color(sk.warn));
            }
            for (i, c) in f.causes.iter().enumerate() {
                col = col.child(if i == 0 {
                    sk.prose(c.clone()).text_color(sk.danger)
                } else {
                    sk.prose(t!("board.why.because", cause = c))
                });
            }
        }
        for (key, info) in st.log.iter().filter(|_| self.details) {
            let name = if key.is_empty() { "" } else { word(key) };
            col = col.child(
                div().flex().flex_col()
                    .child(sk.prose(super::capital(name)).text_color(sk.ink))
                    .child(sk.prose(info.clone())),
            );
        }
        // what can be had back for it, once nobody works on it
        let takes = st.print.as_ref().map_or(0, |p| self.engine.census().of(p));
        if phase.over() && takes > 0 {
            let sure = self.sure == Some(id);
            let (words, cost) = if sure {
                (t!("root.files.sure", size = human(takes)), "")
            } else {
                (t!("board.act.free").to_string(), if phase == Phase::Ready { t!("board.tip.free.ready") } else { t!("board.tip.free") })
            };
            let free = sk.quiet("free", (Icon::Broom, words)).mr(px(-GAP)).when(sure, |d| d.text_color(sk.danger))
                .when(!sure, |d| d.tooltip(tip(cost)))
                .on_click(cx.listener(move |b, _, _, cx| {
                    b.replace.clear();
                    if b.sure.take() == Some(id) {
                        cx.emit(Open::Free(id));
                    } else {
                        b.sure = Some(id);
                    }
                    cx.notify();
                }));
            col = col.child(
                div().flex().flex_wrap().items_center().justify_between().flex_none()
                    .child(sk.label(t!("board.files", size = human(takes))))
                    .child(free),
            );
        }
        let vr = matches!(phase, Phase::Ready | Phase::NeedsCrop | Phase::Failed | Phase::Stopped) && st.cfg.as_ref().is_some_and(|c| !c.skip);
        let (logged, cropped) = (!st.log.is_empty(), st.opts.autocrop);
        drop(st);

        let keeps = self.engine.keep() != Keep::Nothing;
        // what works on any video sits in one row, each thing in its place
        let tool = |id: &'static str, i: Icon, words: &'static str| sk.tool(id, i).on_click(act(cx, id)).tooltip(hint::<Self>(id, words));
        let tools = div().flex().items_center().mx(px(-6.0))
            .child(tool("reveal", Icon::Folder, t!("board.act.reveal")))
            .children(logged.then(|| tool("details", Icon::Info, t!("board.act.details")).when(self.details, |d| d.text_color(sk.hi_bright))))
            .children((phase == Phase::Failed).then(|| tool("log", Icon::Log, t!("board.act.log"))))
            .children((phase == Phase::Ready && stage::animated()).then(|| tool("ride", Icon::Ride, t!("board.tip.ride"))))
            .child(div().flex_1())
            .children((!phase.over()).then(|| tool("stop", Icon::Stop, t!("board.act.stop"))))
            .children((phase != Phase::Working).then(|| tool("remove", Icon::Trash, if keeps { t!("board.tip.remove.keep") } else { t!("board.tip.remove") })));
        let other = match phase {
            Phase::Ready if cropped => Some((t!("board.act.recrop"), t!("board.tip.recrop"))),
            Phase::Skipped => Some((t!("board.act.recrop.replace"), t!("board.tip.recrop.replace"))),
            Phase::Failed | Phase::Stopped => Some((t!("board.act.recrop"), t!("board.tip.recrop.first"))),
            _ => None,
        };
        let other = match other {
            Some((words, why)) => Some(sk.quiet("recrop", (Icon::Crop, words)).on_click(act(cx, "recrop")).tooltip(hint::<Self>("recrop", why))),
            None => (phase == Phase::NeedsCrop).then(|| sk.quiet("trust", (Icon::Wand, t!("board.act.trust"))).on_click(cx.listener(move |b, _, _, _| {
                let _ = b.engine.cropped(id, crate::cropedit::Answer::Keep);
            }))),
        };
        // of questions about crops it is the answer without a look that can be
        // given to all; of anything else, what the main button does
        let alike = self.engine.alike(phase);
        let n = alike.len();
        if phase != Phase::Skipped || self.replace != alike {
            self.replace.clear();
        }
        let all = (n > 1).then(|| {
            let sure = !self.replace.is_empty();
            let words = match phase {
                Phase::NeedsCrop => t!("board.act.trust.all", n = n),
                Phase::Skipped if sure => t!("board.act.overwrite.sure", n = n),
                Phase::Skipped => t!("board.act.overwrite.all", n = n),
                _ => t!("board.act.alike", n = n),
            };
            sk.quiet("alike", (Icon::Shots, words))
                .when(sure, |d| d.text_color(sk.danger))
                .on_click(cx.listener(move |b, _, _, cx| {
                    if phase == Phase::Skipped && !sure {
                        b.sure = None;
                        b.replace = alike.clone();
                    } else {
                        b.replace.clear();
                        b.engine.same_for_all(phase, &alike);
                    }
                    cx.notify();
                }))
        });
        let mut acts = div().flex().flex_col().flex_none().gap(px(GAP)).child(tools);
        if other.is_some() || all.is_some() || vr {
            acts = acts.child(div().flex().flex_wrap().mx(px(-GAP)).children(other).children(all)
                .children(vr.then(|| sk.quiet("reaim", (Icon::Aim, t!("board.act.reaim")))
                    .on_click(act(cx, "reaim")))));
        }
        if let Some(words) = Self::verb(phase) {
            // amber is for what waits, and the bright one for the next thing
            // to do, which is at the head of the list
            let tone = if phase.needs_you() { Tone::Wants } else { Tone::Plain };
            acts = acts.child(sk.main("do", words, tone).relative().children(phase.needs_you().then(stage::here)).track_focus(&self.main.clone().tab_stop(sk.stops)).on_click(cx.listener(move |b, _, window, cx| b.act_on(id, phase, window, cx))));
        }
        // what it is above, what can be done with it below, always in one place
        div().flex().flex_col().flex_none().justify_between().w(px(SIDE)).h_full().gap(px(GAP))
            .child(sk.side_slab().flex().flex_col().min_h_0().child(col))
            .child(sk.side_slab().flex_none().child(acts))
    }

    /// The first line: how far it is, and the next thing for a person.
    fn head(&self, sk: &Skin, s: &Summary, jobs: &[std::sync::Arc<Job>], cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.engine.held();
        let row = div().flex().flex_none().items_center().gap(px(GAP)).px(px(PAD)).h(px(BAR));
        if let Some(g) = &self.gone {
            // said where the count is, so that it covers no row
            return row
                .child(sk.title(g.0.clone()).flex_shrink(1.0).min_w_0().overflow_hidden().text_ellipsis())
                .child(sk.quiet("undo", (Icon::Back, t!("bench.key.undo"))).text_color(sk.hi_bright).on_click(act(cx, "undo")));
        }
        let going = s.going() > 0;
        let says = if jobs.is_empty() {
            t!("root.board").to_string()
        } else if going && held {
            t!("board.says.held").to_string()
        } else if going && self.engine.bundle().is_none() && self.engine.sick().is_none() {
            t!("board.says.waking").to_string()
        } else if going {
            t!("board.says.far", n = s.through, of = s.of)
        } else if s.needs_you > 0 {
            t!("board.says.needs").to_string()
        } else if s.failed > 0 {
            t!("root.note.failed", n = s.ready, k = s.failed)
        } else {
            t!("board.says.done").to_string()
        };
        let left = self.engine.left_s().filter(|_| going).map(|s| t!("board.left", t = about(s)));
        let next = Self::pending(jobs).map(|(_, p)| {
            let (one, many, n, tone) = if p.needs_you() {
                ("board.act.answer", "board.act.answer.all", s.needs_you, Tone::Wants)
            } else {
                ("board.act.review", "board.act.review.all", s.unseen, Tone::Go)
            };
            let words = if n == 1 { word(one).to_string() } else { fill(word(many), &[("n", &n.to_string())]) };
            // the one beside the list is nearer if it is the same one
            let mark = p.needs_you() && !self.here().is_some_and(|j| j.phase().needs_you());
            sk.button("next", (if p.needs_you() { Icon::Ask } else { Icon::Eye }, words), tone)
                .relative()
                .children(mark.then(stage::here))
                .on_click(act(cx, "next"))
                .tooltip(hint::<Self>("next", t!("board.act.next")))
        });
        let hold = if held {
            sk.button("hold", (Icon::Play, t!("board.act.go")), Tone::Go)
        } else {
            sk.sign("hold", Icon::Pause, Tone::Plain).tooltip(hint::<Self>("hold", format!("{}\n\n{}", t!("board.act.hold"), t!("board.tip.hold"))))
        };
        row.child(sk.title(says))
            .children(left.map(|l| sk.label(l).flex_shrink(1.0).min_w_0().overflow_hidden().text_ellipsis()))
            .child(div().flex_1())
            .children(next)
            .children(((held && going) || s.waiting > 0).then(|| hold.on_click(act(cx, "hold"))))
    }

    /// The second: how many there are of what, each a way to the next of them.
    fn counts(&self, sk: &Skin, s: &Summary, cx: &mut Context<Self>) -> impl IntoElement {
        let n = [s.needs_you, s.working, s.waiting, s.ready, s.failed, s.other];
        let ink = [sk.warn, sk.hi_bright, sk.ink_soft, sk.hi, sk.danger, sk.ink_soft];
        let mut row = div().flex().flex_none().items_center().h(px(ROW)).pl(px(PAD - GAP)).pr(px(4.0));
        for (i, (icon, key, kind)) in KINDS.into_iter().enumerate().filter(|k| n[k.0] > 0) {
            row = row.child(
                sk.quiet(("kind", i), (icon, n[i].to_string())).gap(px(6.0)).text_color(ink[i])
                    .tooltip(tip(fill(word(key), &[("n", &n[i].to_string())])))
                    .on_click(cx.listener(move |b, _, _, cx| {
                        b.go_to(kind);
                        cx.notify();
                    })),
            );
        }
        let finished = self.engine.jobs().iter().any(|j| matches!(j.phase(), Phase::Ready | Phase::Skipped));
        let size = self.engine.census().total();
        let files = (size > 0).then(|| {
            sk.quiet("files", (Icon::Disk, human(size))).gap(px(6.0)).tooltip(tip(t!("board.tip.files")))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Open::Files)))
        });
        let goes = if self.engine.keep() == Keep::Nothing { t!("board.tip.clear") } else { t!("board.tip.clear.keep") };
        row.child(div().flex_1()).children(files).children(finished.then(|| {
            sk.tool("clear", Icon::Broom).on_click(act(cx, "clear")).tooltip(hint::<Self>(
                "clear",
                format!("{}\n\n{goes}", t!("board.act.clear")),
            ))
        }))
    }

    /// One video: what state it is in, its name, one lane for the whole life of
    /// it -- that fills while the script is made, and then the script lies in it
    /// -- and at the end the one thing left to know or to do.
    fn row(&mut self, i: usize, j: &std::sync::Arc<Job>, sk: &Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let line = if j.phase() == Phase::Ready { self.traces.get(&j.video.with_extension("funscript"), cx, |b| &mut b.traces) } else { None };
        let left = self.engine.left_of(j);
        let st = j.st.lock().unwrap();
        let (id, phase) = (j.id, st.phase);
        let fresh = phase == Phase::Ready && !st.seen;
        let lane = div().flex_1().min_w_0().h(px(20.0)).flex().items_center();
        let note = |s: gpui::SharedString| sk.prose(s).whitespace_nowrap().overflow_hidden().text_ellipsis();
        let lane = match phase {
            Phase::Working if st.far() > 0.0 => lane.child(demo::bar(sk, st.far())),
            Phase::Working => lane.child(demo::wait("lane", Duration::ZERO, sk, cx)),
            Phase::Ready => lane.children(line.map(|l| trace(l, None).size_full())),
            Phase::Failed => lane.children(st.failure.as_ref().and_then(|f| f.causes.first().cloned()).map(|w| note(w.into()).text_color(sk.danger))),
            Phase::Skipped | Phase::Stopped => lane.child(note(word(phase.key()).into())),
            _ => lane,
        };
        let long = (st.dur_ms > 0.0).then(|| clock(st.dur_ms, 0));
        let end = div().flex_none().w(px(128.0)).flex().justify_end();
        let end = match (Self::verb(phase), left) {
            (Some(words), _) if phase.needs_you() => end.child(
                // the button that glows is the one at the head, which does them all
                sk.quiet(("do", i), words.1).mr(px(-GAP)).text_color(sk.warn)
                    .on_click(cx.listener(move |b, _, window, cx| {
                        b.go(i);
                        b.act_on(id, phase, window, cx);
                    })),
            ),
            (_, Some(s)) if phase == Phase::Working => end.child(sk.label(t!("board.left", t = about(s))).text_color(sk.hi_bright)),
            _ => end.children(long.map(|l| sk.number(l).text_color(sk.ink_soft))),
        };
        let row = div().measured(id as usize).flex().items_center().gap(px(PAD)).px(px(PAD)).h(px(ROW)).w_full().cursor_pointer()
            .when(i != self.at, |s| s.hover(|s| s.bg(sk.panel)))
            .when(i == self.at, |s| sk.here(s))
            .child(sk.icon(Self::sign(phase)).measured(("sign", i)).text_color(Self::colour(sk, phase)).tooltip(tip(word(phase.key()))))
            .child(
                div().flex_1().min_w_0().flex().items_center().gap(px(GAP))
                    .child(sk.text(j.name.clone()).min_w_0().overflow_hidden().text_ellipsis()
                        .text_color(if phase.over() && !fresh { sk.ink_soft } else { sk.ink }))
                    .children(fresh.then(|| sk.label(t!("board.new")).text_color(sk.hi_bright))),
            )
            .child(lane)
            .children(Self::speed(&st).map(|s| {
                let title = if phase == Phase::Working { t!("board.speed.stage") } else { t!("board.speed.overall") };
                sk.number(Self::speed_reading(&s)).measured(("speed", i)).text_color(Self::colour(sk, phase)).tooltip(tip(title))
            }))
            .child(end);
        drop(st);
        row.on_click(cx.listener(move |b, e: &gpui::ClickEvent, window, cx| {
            window.focus(&b.focus, cx);
            b.go(i);
            if e.click_count() == 2 && phase != Phase::Skipped {
                b.open(window, cx);
            }
            cx.notify();
        }))
    }
}

impl Screen for Board {
    const OVER_SCENE: bool = true;
    const CMDS: &'static [Cmd] = CMDS;
    fn focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let here = self.here().map(|j| j.id);
        match (id, here) {
            ("up", _) => self.go(self.at.saturating_sub(1)),
            ("down", _) => self.go(self.at + 1),
            ("home", _) => self.go(0),
            ("end", _) => self.go(usize::MAX),
            ("open", _) => self.open(window, cx),
            ("next", _) => self.next(window, cx),
            ("hold", _) => self.engine.hold(!self.engine.held()),
            ("stop", Some(j)) => self.engine.stop(j),
            ("retry", Some(j)) => self.engine.retry(j, false),
            ("lift", Some(j)) => {
                self.engine.shift(j, true);
                self.go(self.at.saturating_sub(1));
            }
            ("sink", Some(j)) => {
                self.engine.shift(j, false);
                self.go(self.at + 1);
            }
            ("remove", Some(id)) => {
                if let Some(j) = self.here().filter(|j| j.phase() != Phase::Working) {
                    self.put_away(vec![id], t!("board.removed", name = j.name));
                }
            }
            ("clear", _) => {
                let over = |j: &std::sync::Arc<Job>| matches!(j.phase(), Phase::Ready | Phase::Skipped);
                let ids: Vec<u64> = self.engine.jobs().iter().filter(|j| over(j)).map(|j| j.id).collect();
                let words = t!("board.cleared", n = ids.len());
                self.put_away(ids, words);
            }
            ("undo", _) => {
                self.gone = None;
                self.engine.put_back();
            }
            ("reveal", _) => {
                if let Some(j) = self.here() {
                    // the drive may take a while to say
                    let video = j.video.clone();
                    let look = cx.background_spawn(async move { Some(video.with_extension("funscript")).filter(|s| s.exists()).unwrap_or(video) });
                    cx.spawn(async move |_, cx| {
                        let there = look.await;
                        cx.update(|cx| super::external(cx, &there, true));
                    })
                    .detach();
                }
            }
            ("log", _) => {
                #[cfg(feature = "ui-lab")]
                let p = super::lab::work().join("synthetic.log");
                #[cfg(not(feature = "ui-lab"))]
                let p = crate::errlog::path();
                if p.exists() {
                    super::external(cx, &p, false);
                }
            }
            ("reaim", Some(id)) => {
                window.focus(&self.focus, cx);
                cx.emit(Open::Aim(id));
            }
            ("recrop", Some(id)) => {
                // the button may be gone with the next picture
                window.focus(&self.focus, cx);
                cx.emit(Open::Recrop(id));
            }
            ("ride", _) => stage::ride(window),
            ("details", _) => self.details = !self.details,
            ("den", _) => cx.emit(Open::Den),
            _ => {}
        }
    }
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sk = Skin::now(window, cx);
        let s = self.engine.summary();
        let jobs = self.engine.jobs();
        self.at = self.at.min(jobs.len().saturating_sub(1));
        let head = self.head(&sk, &s, &jobs, cx);
        let counts = self.counts(&sk, &s, cx);
        let n = jobs.len();
        let list = gpui::uniform_list(
            "board",
            n,
            cx.processor(move |b: &mut Self, range: std::ops::Range<usize>, window, cx| {
                let sk = Skin::now(window, cx);
                let jobs = b.engine.jobs();
                range
                    .filter_map(|i| Some(b.row(i, jobs.get(i)?, &sk, cx).into_any_element()))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.list)
        .size_full();
        stage::show(self.act(cx));
        let left = sk.slab().occlude().flex().flex_col().h(gpui::relative(stage::LIST)).child(head)
            // how far the whole of it is
            .children((s.going() > 0).then(|| div().flex_none().px(px(PAD)).pb(px(GAP)).child(demo::bar(&sk, s.far))))
            .child(if n == 0 {
            sk.well().flex_1().flex().flex_col().items_center().justify_center().gap(px(PAD)).p(px(PAD))
                .child(sk.prose(t!("board.empty")))
                .child(sk.button("den", (Icon::Film, t!("board.act.den")), Tone::Go).on_click(act(cx, "den")))
        } else {
            sk.well().flex_1().min_h_0().flex().flex_col().child(counts).child(sk.seam()).child(div().flex_1().min_h_0().child(list))
        });
        let mut body = div().relative().flex().size_full().min_h_0().p(px(GAP)).gap(px(GAP))
            .child(
                div().measured("scene").absolute().inset_0()
                    .on_click(act(cx, "ride")),
            )
            .child(div().relative().flex().flex_col().flex_1().min_w_0().h_full().child(left)
                .children((!stage::animated()).then(|| demo::poster(&sk))));
        if let Some(j) = jobs.get(self.at) {
            body = body.child(self.card(&sk, j, cx));
        }
        frame(self, &sk, cx, body)
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/board.rs");

#[test]
fn speed_keeps_its_column_from_the_first_sample() {
    for rate in ["—", "<0.1×", "9.9×", "10.0×", "100.0×", "999.9×"] {
        let reading = Board::speed_reading(rate);
        assert_eq!(reading.chars().count(), 6);
        assert_eq!(reading.trim_start(), rate);
    }
}
