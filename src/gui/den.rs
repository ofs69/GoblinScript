//! The den: where the videos are. Walk the folders, pick, start.

use super::Measured;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use super::Instant;
use std::time::Duration;

use gpui::{
    div, prelude::*, Context, Entity, EventEmitter, FocusHandle, Focusable, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window,
};

use super::demo::{self, Mood};
use super::stage::{self, Act};
use super::engine::{Engine, Opts, Phase};
use super::input::{Line, Typed};
use super::player;
use super::skin::{cmd, px, raw, Cmd, Icon, Mark, Skin, Tone, BAR, CTL, GAP, NAME, PAD, ROW, SCREEN, SIDE};
use super::still::{self, Still};
use super::trace::{trace, Traces};
use super::{act, frame, hint, human, Screen};
use crate::settings::Settings;
use super::folder::{self, Kinds, Listed, Probes, Row, Want};
use crate::{dl, t, ScriptKind};

/// The batch is on its way.
pub struct Started;

/// The download that is running.
struct Fetch {
    url: String,
    job: dl::Job,
    pct: f64,
    eta: String,
}

/// Links to be downloaded: one at a time, in the order they came, because
/// several at once only share the same connection.
#[derive(Default)]
struct Links {
    on: Option<Fetch>,
    /// Each with the folder that was open when it was asked for.
    next: VecDeque<(String, PathBuf)>,
    /// What became of those before, since there last was nothing to do.
    got: usize,
    lost: Vec<String>,
}

pub struct Den {
    focus: FocusHandle,
    engine: Engine,
    cur: Option<PathBuf>,
    folders: Vec<Row>,
    videos: Vec<Row>,
    /// Rows that pass the filter: index into folders, then into videos.
    rows: Vec<usize>,
    at: usize,
    /// Where a Shift-click or Shift-arrow run started.
    anchor: usize,
    /// The folder is being read.
    coming: Option<Coming>,
    /// Why it could not be.
    ill: Option<String>,
    /// What was brought in from elsewhere, and is being looked through.
    brought: Vec<mpsc::Receiver<Vec<(PathBuf, bool)>>>,
    /// Folder checkboxes read independently of the folder being browsed.
    picking: HashMap<PathBuf, Listing>,
    /// Only folders we have opened or picked. Listing a parent never probes its children.
    folder_sizes: HashMap<PathBuf, usize>,
    picked: Picks,
    /// The list of them is out, beside that of the folder.
    tray: bool,
    /// What is in it, as of that many changes to the picks.
    held: (u64, Vec<Held>),
    tray_list: UniformListScrollHandle,
    /// For the keys: one stop for all of it, and the row they act on.
    tray_focus: FocusHandle,
    tray_at: usize,
    /// Dropped all at once, for as long as they can be had back.
    gone: Option<Gone>,
    /// How often the rows have changed.
    turns: u64,
    counted: Option<(Seen, Tally)>,
    vr: BTreeSet<PathBuf>,
    filter: Entity<Line>,
    link: Entity<Line>,
    linking: bool,
    probes: Probes,
    want: Want,
    kinds: Kinds,
    /// Whose scripts are still to be read: on screen, and all of them.
    kinds_seen: Want,
    kinds_left: Want,
    /// Videos whose draft was done when last looked at.
    ready: BTreeSet<PathBuf>,
    stop: Arc<AtomicBool>,
    list: UniformListScrollHandle,
    links: Links,
    /// Asked anew for every batch: it takes scripts away.
    pub overwrite: bool,
    /// What a new batch starts with, from the command line.
    force: bool,
    pub autocrop: bool,
    pub crop_edit: bool,
    /// Empty: whatever the goblins woke up with.
    pub model: String,
    picker: super::model::Picker,
    dl_dir: Option<PathBuf>,
    #[cfg(not(feature = "ui-lab"))]
    dl_args: Vec<String>,
    said: Option<(SharedString, bool)>,
    menu: Option<Menu>,
    still: Still,
    pub traces: Traces,
}

impl EventEmitter<Started> for Den {}

/// Somebody wants to know what the working files take.
pub struct Files;
impl EventEmitter<Files> for Den {}

/// What a right click offers, and where it was. It goes by the path and not by
/// the row: the list may be read anew underneath it.
struct Menu {
    at: gpui::Point<gpui::Pixels>,
    path: PathBuf,
    what: On,
}

#[derive(Clone, Copy, PartialEq)]
enum On {
    Video,
    Folder,
    /// Beside the rows: the folder that is listed.
    Here,
}

/// A drive that answers in this time is waited for, so that an ordinary folder
/// is there at once and nothing flickers.
const QUICK: Duration = Duration::from_millis(60);

type Listing = mpsc::Receiver<std::io::Result<Listed>>;

/// A folder on its way.
struct Coming {
    rx: Listing,
    /// The row to stand on when it is here.
    land: Option<PathBuf>,
    since: Instant,
}

/// What is to be drafted, and whether a script lies beside it. It knows when it
/// was changed, so nobody counts thousands of them for every picture.
#[derive(Default)]
struct Picks {
    all: BTreeMap<PathBuf, bool>,
    turns: u64,
    counts: OnceCell<HashMap<PathBuf, usize>>,
}

impl Picks {
    /// Group once per change, even when many folder rows are visible.
    fn in_folder(&self, dir: &Path) -> usize {
        let counts = self.counts.get_or_init(|| {
            let mut counts = HashMap::new();
            for parent in self.all.keys().filter_map(|p| p.parent()) {
                *counts.entry(parent.to_path_buf()).or_default() += 1;
            }
            counts
        });
        counts.get(dir).copied().unwrap_or(0)
    }
}

/// Picks that were dropped together, which of them were marked as VR, and when.
struct Gone {
    picks: BTreeMap<PathBuf, bool>,
    vr: BTreeSet<PathBuf>,
    at: Instant,
}

/// What is still to be done in the queue.
type Given = HashMap<PathBuf, Phase>;

/// A row of the list of picks.
struct Held {
    path: PathBuf,
    what: Of,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Of {
    /// A folder, and how many of its videos follow.
    Folder(usize),
    /// A video, and whether a script lies beside it.
    Video(bool),
}

/// The picks folder by folder, each in the order it is listed in. That is the
/// order they are drafted in, too: by path alone, a folder would lie in the
/// middle of the one it is in.
fn by_folder(picked: &BTreeMap<PathBuf, bool>) -> Vec<Held> {
    let mut folders: BTreeMap<&Path, Vec<(String, &PathBuf, bool)>> = BTreeMap::new();
    for (p, s) in picked {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        folders.entry(p.parent().unwrap_or(Path::new(""))).or_default().push((name, p, *s));
    }
    let mut rows = Vec::with_capacity(picked.len() + folders.len());
    for (dir, mut videos) in folders {
        videos.sort();
        rows.push(Held { path: dir.to_path_buf(), what: Of::Folder(videos.len()) });
        rows.extend(videos.into_iter().map(|(_, p, s)| Held { path: p.clone(), what: Of::Video(s) }));
    }
    rows
}

/// What a file or a folder goes by; a drive has no name but its path.
fn called(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().to_string())
}

impl std::ops::Deref for Picks {
    type Target = BTreeMap<PathBuf, bool>;
    fn deref(&self) -> &Self::Target {
        &self.all
    }
}
impl std::ops::DerefMut for Picks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.turns += 1;
        self.counts.take();
        &mut self.all
    }
}

/// What the counts depend on: the rows, the picks, what is known of them,
/// whether scripts are replaced, and what the queue has already.
type Seen = (u64, u64, usize, usize, bool, u64);

/// What is counted over everything that is picked.
#[derive(Clone, Copy, Default)]
struct Tally {
    /// Every video in the list is picked.
    every: bool,
    /// Picked, and in another folder.
    away: usize,
    /// Picked, and in the queue already: it is not queued twice.
    queued: usize,
    /// The rest, with a script already; and how many of those by hand.
    old: usize,
    by_hand: usize,
    /// How long those to be drafted are, once all of it is known.
    long: Option<f64>,
    /// The same, of those whose length is known.
    known: f64,
    /// How long everything that is picked is, once all of it is known.
    whole: Option<f64>,
}

/// The system's own window of files, by the name it goes by there.
const REVEAL: &str = if cfg!(windows) { "den.menu.explorer" } else { "den.menu.manager" };

/// The columns of the list: the box, whether it is VR, whose script lies beside
/// it, and how long it is.
const COL: f32 = 40.0;
const VR: f32 = 48.0;
const KIND: f32 = 128.0;
const LONG: f32 = 72.0;
/// The list of picks, and what has to be left for the folder beside it to have
/// its columns: with less it is boxes and names.
const TRAY: f32 = 280.0;
const ROOMY: f32 = 540.0;

/// How long picks that were dropped can be had back.
const REGRET: Duration = Duration::from_secs(8);
/// How many of the picks that are out of sight are measured ahead.
const AHEAD: usize = 64;

const CMDS: &[Cmd] = &[
    cmd("up", &["up"], "cmd.move"),
    cmd("down", &["down"], ""),
    cmd("pageup", &["pageup"], "cmd.page"),
    cmd("pagedown", &["pagedown"], ""),
    cmd("home", &["home"], "cmd.ends"),
    cmd("end", &["end"], ""),
    cmd("runup", &["shift-up"], "cmd.range"),
    cmd("rundown", &["shift-down"], ""),
    cmd("select", &["space"], "cmd.select"),
    cmd("all", &["ctrl-a", "a"], "cmd.all"),
    cmd("clear", &["escape"], "cmd.none"),
    cmd("undo", &["ctrl-z"], "bench.key.undo"),
    cmd("tray", &["p"], "cmd.tray"),
    cmd("open", &["enter", "right"], "cmd.open"),
    cmd("back", &["left", "backspace"], "cmd.parent"),
    cmd("start", &["ctrl-enter", "s"], "cmd.start"),
    cmd("filter", &["ctrl-f", "/"], "cmd.filter"),
    cmd("link", &["ctrl-v", "l"], "cmd.link"),
    cmd("vr", &["b"], "den.isvr"),
    cmd("refresh", &["f5"], "cmd.refresh"),
    cmd("reveal", &["e"], REVEAL),
];

impl Den {
    pub fn new(engine: Engine, cli: &crate::Cli, window: &mut Window, cx: &mut Context<Self>) -> Den {
        let set = Settings::load();
        let filter = cx.new(|cx| Line::new(t!("den.filter"), cx));
        let link = cx.new(|cx| Line::new(t!("den.link"), cx));
        cx.subscribe_in(&filter, window, |d: &mut Den, l, e: &Typed, window, cx| match e {
            Typed::Changed => d.refilter(cx),
            Typed::Enter => window.focus(&d.focus, cx),
            Typed::Cancel => {
                l.update(cx, |l, cx| l.set("", cx));
                d.refilter(cx);
                window.focus(&d.focus, cx);
            }
            Typed::Passed(k) => d.run(k, window, cx),
        })
        .detach();
        cx.subscribe_in(&link, window, |d: &mut Den, _, e: &Typed, window, cx| match e {
            Typed::Enter => d.take_link(window, cx),
            Typed::Cancel => {
                d.linking = false;
                window.focus(&d.focus, cx);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let mut d = Den {
            focus: cx.focus_handle(),
            ready: ready(&engine),
            engine,
            cur: set.last_dir.as_ref().map(PathBuf::from).or_else(|| std::env::current_dir().ok()),
            folders: Vec::new(),
            videos: Vec::new(),
            rows: Vec::new(),
            at: 0,
            anchor: 0,
            coming: None,
            ill: None,
            brought: Vec::new(),
            picking: HashMap::new(),
            folder_sizes: HashMap::new(),
            picked: Picks::default(),
            tray: set.tray,
            held: (0, Vec::new()),
            tray_list: UniformListScrollHandle::new(),
            tray_focus: cx.focus_handle(),
            tray_at: 0,
            gone: None,
            turns: 0,
            counted: None,
            vr: BTreeSet::new(),
            filter,
            link,
            linking: false,
            probes: Probes::default(),
            want: Want::default(),
            kinds: Kinds::default(),
            kinds_seen: Want::default(),
            kinds_left: Want::default(),
            stop: Arc::new(AtomicBool::new(false)),
            list: UniformListScrollHandle::new(),
            links: Links::default(),
            overwrite: cli.force,
            force: cli.force,
            autocrop: !cli.no_autocrop && set.autocrop,
            crop_edit: !cli.no_crop_edit && set.crop_edit,
            model: cli.model.clone().unwrap_or_default(),
            picker: super::model::Picker::new(&set, cx),
            dl_dir: cli.dl_dir.clone(),
            #[cfg(not(feature = "ui-lab"))]
            dl_args: cli.dl_args.clone(),
            said: None,
            menu: None,
            still: Still::default(),
            traces: Traces::default(),
        };
        if !cfg!(feature = "ui-lab") {
            folder::spawn_probes(&d.want, &d.probes, &d.stop);
            folder::spawn_kinds(&d.kinds_seen, &d.kinds_left, &d.kinds, &d.stop);
        }
        d.refresh(cx);
        if d.ill.is_some() {
            // the folder of the last time is not there any more
            d.cur = std::env::current_dir().ok();
            d.refresh(cx);
        }
        // probes and downloads report from their own threads
        cx.spawn_in(window, async move |this, cx| {
            let mut seen = (0, 0, 0, None);
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                let ok = this.update(cx, |d, cx| {
                    let (probes, kinds) = (d.probes.lock().unwrap().len(), d.kinds.lock().unwrap().len());
                    let now = (probes, kinds, d.engine.mood(), d.engine.pace());
                    if std::mem::replace(&mut seen, now) != now {
                        d.finished(cx);
                        cx.notify();
                    }
                    if d.coming.is_some() || !d.brought.is_empty() {
                        cx.notify();
                    }
                    d.arrive(Duration::ZERO, cx);
                    d.finish_picks(cx);
                    d.take_up(Duration::ZERO, cx);
                    d.pump(cx);
                    d.settle(cx);
                });
                if ok.is_err() {
                    return;
                }
            }
        })
        .detach();
        d
    }

    /// A draft that is done has put a script beside its video.
    fn finished(&mut self, cx: &mut Context<Self>) {
        let now = ready(&self.engine);
        let new: Vec<PathBuf> = now.difference(&self.ready).cloned().collect();
        self.ready = now;
        for p in &new {
            if self.picked.contains_key(p) {
                self.picked.insert(p.clone(), true);
            }
            // it may have replaced one of somebody else
            self.kinds.lock().unwrap().remove(p);
            self.kinds_left.lock().unwrap().push(p.clone());
        }
        if new.iter().any(|p| p.parent() == self.cur.as_deref()) {
            self.refresh(cx);
        }
    }

    /// Read the folder again, and stay on the row.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.coming.is_none() {
            let here = self.row(self.at).map(|r| r.path.clone());
            self.read(here, cx);
        }
    }

    fn listing(&mut self, dir: Option<PathBuf>) -> Listing {
        let (tx, rx) = mpsc::channel();
        #[cfg(feature = "ui-lab")]
        self.lab_listing(tx, dir);
        #[cfg(not(feature = "ui-lab"))]
        std::thread::spawn(move || {
            let _ = tx.send(folder::list_folder(dir.as_deref()));
        });
        rx
    }

    fn read(&mut self, land: Option<PathBuf>, cx: &mut Context<Self>) {
        let rx = self.listing(self.cur.clone());
        self.coming = Some(Coming { rx, land, since: Instant::now() });
        self.arrive(QUICK, cx);
    }

    /// Take the folder that was asked for, if it is there by then.
    fn arrive(&mut self, patience: Duration, cx: &mut Context<Self>) {
        let Some(c) = &self.coming else { return };
        let got = match c.rx.recv_timeout(patience) {
            Ok(got) => got,
            Err(mpsc::RecvTimeoutError::Timeout) => return,
            Err(e) => Err(std::io::Error::other(e)),
        };
        let land = self.coming.take().and_then(|c| c.land);
        self.ill = got.as_ref().err().map(|e| e.to_string());
        (self.folders, self.videos) = got.unwrap_or_default();
        if self.ill.is_none() {
            if let Some(dir) = &self.cur {
                self.folder_sizes.insert(dir.clone(), self.videos.len());
            }
        }
        for v in &self.videos {
            // one may have been written since it was picked
            if let Some(s) = self.picked.get_mut(&v.path) {
                *s = v.scripted;
            }
        }
        let mut left = self.kinds_left.lock().unwrap();
        // those of another folder are of interest only while they are picked
        left.retain(|p| self.picked.contains_key(p));
        // popped from the back
        left.extend(self.videos.iter().rev().filter(|v| v.scripted).map(|v| v.path.clone()));
        drop(left);
        self.refilter(cx);
        if let Some(i) = land.and_then(|h| self.find(&h)) {
            self.go(i, false);
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let q = self.filter.read(cx).text.trim().to_lowercase();
        let all = self.folders.iter().chain(&self.videos);
        self.rows = all.enumerate().filter(|(_, r)| r.key.contains(&q)).map(|(i, _)| i).collect();
        self.turns += 1;
        self.go(self.at.min(self.rows.len().saturating_sub(1)), false);
        cx.notify();
    }

    fn row(&self, i: usize) -> Option<&Row> {
        let k = *self.rows.get(i)?;
        self.folders.get(k).or_else(|| self.videos.get(k - self.folders.len()))
    }
    fn is_folder(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|k| *k < self.folders.len())
    }
    fn find(&self, p: &Path) -> Option<usize> {
        (0..self.rows.len()).find(|i| self.row(*i).is_some_and(|r| r.path == p))
    }

    fn go(&mut self, i: usize, run: bool) {
        self.at = i.min(self.rows.len().saturating_sub(1));
        if !run {
            self.anchor = self.at;
        }
        self.list.scroll_to_item(self.at, ScrollStrategy::Nearest);
    }

    /// Pick everything between where the run started and here.
    fn run_to(&mut self, i: usize) {
        self.go(i, true);
        let (a, z) = (self.anchor.min(self.at), self.anchor.max(self.at));
        for k in a..=z {
            if !self.is_folder(k) {
                if let Some((p, s)) = self.row(k).map(|r| (r.path.clone(), r.scripted)) {
                    self.picked.insert(p, s);
                }
            }
        }
    }

    /// The menu of a right click.
    fn offers(&self, m: &Menu, sk: &Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let line = |id: &'static str, icon: Icon, words: &'static str| sk.quiet(id, (icon, words)).w_full().text_color(sk.ink);
        let (what, path) = (m.what, m.path.clone());
        let reveal = line("menu-reveal", Icon::Folder, crate::lang::t(REVEAL)).on_click(cx.listener(move |d, _, _, cx| {
            d.menu = None;
            match path.parent().filter(|_| what == On::Video) {
                Some(dir) => folder::reveal(dir, Some(&path)),
                None => folder::reveal(&path, None),
            }
            cx.notify();
        }));
        let path = m.path.clone();
        let play = (what == On::Video).then(|| {
            line("menu-play", Icon::Play, t!("den.menu.play")).on_click(cx.listener(move |d, _, _, cx| {
                d.menu = None;
                super::external(cx, &path, false);
                cx.notify();
            }))
        });
        let path = m.path.clone();
        let copy = line("menu-copy", Icon::Copy, t!("den.menu.copy")).on_click(cx.listener(move |d, _, _, cx| {
            d.menu = None;
            super::copy(cx, gpui::ClipboardItem::new_string(path.display().to_string()));
            cx.notify();
        }));
        let again = (what == On::Here).then(|| line("menu-refresh", Icon::Again, t!("cmd.refresh")).on_click(act(cx, "refresh")));
        gpui::deferred(
            gpui::anchored().position(m.at).snap_to_window_with_margin(px(GAP)).child(
                sk.slab().occlude().min_w(px(200.0)).p(px(4.0)).flex().flex_col()
                    .on_mouse_down_out(cx.listener(|d, _, _, cx| {
                        d.menu = None;
                        cx.notify();
                    }))
                    .child(reveal)
                    .children(play)
                    .child(copy)
                    .children(again),
            ),
        )
    }

    /// Everything that is picked, wherever it is.
    fn tray(&mut self, tally: Tally, given: std::rc::Rc<Given>, sk: &Skin, keyed: bool, cx: &mut Context<Self>) -> impl IntoElement {
        if self.held.0 != self.picked.turns {
            self.held = (self.picked.turns, by_folder(&self.picked));
            self.tray_at = self.tray_at.min(self.held.1.len().saturating_sub(1));
        }
        let n = self.picked.len();
        let head = div().flex().flex_none().items_center().gap(px(GAP)).h(px(ROW)).pl(px(PAD)).pr(px(4.0))
            .child(sk.label(t!("den.took", n = n)))
            .child(sk.number(tally.whole.filter(|_| n > 0).map_or(String::new(), |ms| super::clock(ms, 0))).flex_1().text_color(sk.ink_soft))
            .children((n > 0).then(|| sk.quiet("unpick", t!("den.tray.clear")).on_click(act(cx, "unpick")).tooltip(hint::<Self>("clear", t!("cmd.none")))));
        let list = gpui::uniform_list(
            "tray-list",
            self.held.1.len(),
            cx.processor(move |d: &mut Self, range: std::ops::Range<usize>, window, cx| {
                d.wish_held(range.clone());
                let sk = Skin::now(window, cx);
                let (probes, kinds) = (d.probes.clone(), d.kinds.clone());
                let (probes, kinds) = (probes.lock().unwrap(), kinds.lock().unwrap());
                // while it has the keys, the row they act on is the one that is marked
                let keyed = d.tray_focus.is_focused(window);
                let here = d.row(d.at).map(|r| r.path.clone());
                range
                    .filter_map(|i| {
                        let h = d.held.1.get(i)?;
                        let (path, hot) = (h.path.clone(), sk.hi_bright);
                        let here = if keyed { i == d.tray_at } else { here.as_ref() == Some(&path) };
                        let drop = sk.reach(div().measured(("drop", i)), Vec::new()).w(px(CTL)).h_full().flex_none().flex().items_center().justify_center()
                            .text_color(sk.ink_soft).hover(move |s| s.text_color(hot))
                            // Del does it for the keys
                            .tab_stop(false)
                            .child(super::skin::plain_mark(Mark::Close))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                cx.stop_propagation();
                                d.drop_held(i);
                                cx.notify();
                            }));
                        let row = div().measured(("held", i)).flex().items_center().gap(px(6.0)).h(px(ROW)).w_full().pr(px(4.0)).cursor_pointer()
                            .when(matches!(h.what, Of::Folder(_)), |s| s.bg(sk.panel))
                            .when(here, |s| sk.here(s))
                            .when(!here, |s| s.hover(|s| s.bg(sk.panel)));
                        let name = |t: gpui::Div| t.flex_1().min_w_0().overflow_hidden().text_ellipsis();
                        let row = match h.what {
                            Of::Folder(n) => row.pl(px(PAD))
                                .tooltip(super::tip(path.display().to_string()))
                                .child(sk.icon(Icon::Folder).text_color(sk.ink_soft))
                                .child(name(sk.bold(sk.text(called(&path)))))
                                .child(sk.number(n.to_string()).flex_none().text_color(sk.ink_soft)),
                            Of::Video(scripted) => {
                                let p = probes.get(&path);
                                let state = given.get(&path).map(|p| going(*p, &sk)).map(|(_, words, ink)| (words, ink));
                                let state = state.or_else(|| (scripted && !d.overwrite).then(|| (t!("board.phase.skipped"), sk.warn)));
                                let vr = if d.vr.contains(&path) { Some(sk.warn) } else { p.is_some_and(|p| p.vr).then_some(sk.ink_soft) };
                                let kind = (scripted && state.is_none()).then(|| kinds.get(&path).map_or(Icon::Unknown, |k| kind_name(*k).0));
                                let row = row.pl(px(PAD + 4.0)).tooltip(super::tip(called(&path)))
                                    .child(name(sk.text(called(&path))).when(state.is_some(), |t| t.text_color(sk.ink_soft)))
                                    .children(vr.map(|c| sk.icon(Icon::Vr).flex_none().text_color(c)))
                                    .children(kind.map(|i| sk.icon(i).flex_none().text_color(sk.ink_soft)));
                                if let Some((words, ink)) = state {
                                    row.child(sk.label(words).flex_none().text_color(ink))
                                } else {
                                    let long = p.map_or(t!("den.length.unknown").to_string(), |p| p.dur_ms.map_or("—".into(), |ms| super::clock(ms, 0)));
                                    row.child(sk.number(long).flex_none().text_color(sk.ink_soft))
                                }
                            }
                        };
                        Some(row.child(drop).on_click(cx.listener(move |d, _, _, cx| {
                            d.open_held(i, cx);
                            cx.notify();
                        })))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.tray_list)
        .size_full();
        div().measured("tray-box").flex().flex_col().flex_none().w(px(TRAY)).h_full().border_l_1().border_color(sk.edge)
            .child(head).child(sk.seam())
            .child(sk.reach(div().measured("picks"), Vec::new()).track_focus(&self.tray_focus.clone().tab_stop(sk.stops && n > 0))
                .on_key_down(cx.listener(|d, e: &gpui::KeyDownEvent, _, cx| {
                    if !e.keystroke.modifiers.modified() && d.tray_key(&e.keystroke.key, cx) {
                        cx.stop_propagation();
                    }
                }))
                .relative().flex_1().min_h_0().child(list)
                // over the rows, which would hide the ring behind them
                .children(keyed.then(|| div().absolute().inset_0().border_2().border_color(sk.ink)))
                .children((n == 0).then(|| div().absolute().inset_0().p(px(PAD)).child(sk.prose(t!("den.tray.empty"))))))
    }

    fn enter(&mut self, to: Option<PathBuf>, cx: &mut Context<Self>) {
        // coming up out of a folder lands on the folder come out of
        let from = self.cur.clone();
        self.enter_at(to, from, cx);
    }

    fn enter_at(&mut self, to: Option<PathBuf>, land: Option<PathBuf>, cx: &mut Context<Self>) {
        self.cur = to;
        // nothing of the old folder is offered under the name of the new one
        (self.folders, self.videos, self.ill) = (Vec::new(), Vec::new(), None);
        self.filter.update(cx, |l, cx| l.set("", cx));
        self.refilter(cx);
        self.go(0, false);
        self.said = None;
        self.read(land, cx);
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        let Some(cur) = self.cur.clone() else { return };
        match cur.parent() {
            Some(p) => self.enter(Some(p.to_path_buf()), cx),
            // above every root is the list of them, where there is more than one
            None if cfg!(windows) => self.enter(None, cx),
            None => {}
        }
    }

    /// Go to a video wherever it is. What the filter holds back is let through.
    fn visit(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        let dir = p.parent().map(Path::to_path_buf);
        if dir != self.cur {
            return self.enter_at(dir, Some(p), cx);
        }
        if let Some(c) = &mut self.coming {
            c.land = Some(p);
            return;
        }
        if self.find(&p).is_none() {
            self.filter.update(cx, |l, cx| l.set("", cx));
            self.refilter(cx);
        }
        if let Some(i) = self.find(&p) {
            self.go(i, false);
        }
    }

    /// Drop all picks, or those of one folder. It takes one key, and they may
    /// come from all over the place, so they can be had back.
    fn unpick(&mut self, of: Option<&Path>) {
        // A slow read must not restore picks after Clear or a tray removal.
        if let Some(dir) = of {
            self.picking.remove(dir);
        } else {
            self.picking.clear();
        }
        let gone: BTreeMap<PathBuf, bool> = match of {
            Some(dir) => self.picked.iter().filter(|p| p.0.parent() == Some(dir)).map(|p| (p.0.clone(), *p.1)).collect(),
            None => self.picked.all.clone(),
        };
        if gone.is_empty() {
            return;
        }
        self.picked.retain(|p, _| !gone.contains_key(p));
        // the mark of a video goes with its pick, and comes back with it
        let vr = self.vr.extract_if(.., |p| gone.contains_key(p)).collect();
        self.said = None;
        self.gone = Some(Gone { picks: gone, vr, at: Instant::now() });
    }

    /// Go to what is in that row of the picks.
    fn open_held(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(h) = self.held.1.get(i) else { return };
        let (path, what) = (h.path.clone(), h.what);
        self.tray_at = i;
        match what {
            Of::Video(_) => self.visit(path, cx),
            Of::Folder(_) if self.cur.as_deref() != Some(&*path) => self.enter_at(Some(path), None, cx),
            Of::Folder(_) => {}
        }
    }

    /// Take that row off the picks, a folder with all that is picked in it.
    fn drop_held(&mut self, i: usize) {
        let Some(h) = self.held.1.get(i) else { return };
        let path = h.path.clone();
        if matches!(h.what, Of::Folder(_)) {
            self.unpick(Some(&path));
        } else {
            self.said = None;
            self.picked.remove(&path);
            self.vr.remove(&path);
        }
    }

    /// The keys while the list of picks has them. `false`: it has no use for it.
    fn tray_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        const PAGE: usize = 10;
        let last = self.held.1.len().saturating_sub(1);
        let at = self.tray_at.min(last);
        self.tray_at = match key {
            "up" => at.saturating_sub(1),
            "down" => at + 1,
            "pageup" => at.saturating_sub(PAGE),
            "pagedown" => at + PAGE,
            "home" => 0,
            "end" => last,
            "enter" => {
                self.open_held(at, cx);
                at
            }
            "delete" => {
                self.drop_held(at);
                at
            }
            _ => return false,
        }
        .min(last);
        self.tray_list.scroll_to_item(self.tray_at, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    /// Nobody asked for them back.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self.gone.as_ref().is_some_and(|g| g.at.elapsed() > REGRET) {
            self.gone = None;
            cx.notify();
        }
    }

    fn toggle(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.is_folder(i) {
            let Some(dir) = self.row(i).map(|r| r.path.clone()) else { return };
            if self.picking.remove(&dir).is_some() {
                cx.notify();
                return;
            }
            let n = self.picked.in_folder(&dir);
            if n > 0 && self.folder_sizes.get(&dir) == Some(&n) {
                self.unpick(Some(&dir));
            } else {
                self.said = None;
                let rx = self.listing(Some(dir.clone()));
                self.picking.insert(dir, rx);
                self.finish_picks(cx);
            }
            return;
        }
        if let Some((p, s)) = self.row(i).map(|r| (r.path.clone(), r.scripted)) {
            if self.picked.remove(&p).is_none() {
                self.picked.insert(p, s);
            } else {
                self.vr.remove(&p);
            }
        }
    }

    /// Only the direct videos of each checked folder join the picks. A reply
    /// never moves the cursor or changes the folder currently on screen.
    fn finish_picks(&mut self, cx: &mut Context<Self>) {
        self.picking.retain(|dir, rx| {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(e) => Err(std::io::Error::other(e)),
            };
            cx.notify();
            self.said = Some(match result {
                Err(e) => (t!("den.unreadable", e = e).into(), true),
                Ok((_, videos)) => {
                    let n = videos.len();
                    self.folder_sizes.insert(dir.clone(), n);
                    if n == 0 {
                        (t!("den.novideos").into(), true)
                    } else {
                        self.kinds_left.lock().unwrap().extend(videos.iter().filter(|v| v.scripted).map(|v| v.path.clone()));
                        self.picked.extend(videos.into_iter().map(|v| (v.path, v.scripted)));
                        (t!("den.folder.picked", name = called(dir), n = n).into(), false)
                    }
                }
            });
            false
        });
    }

    /// Videos from somewhere else: dropped on the window, or chosen in the
    /// system's own dialog. A folder brings the videos in it.
    pub fn take_in(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let (tx, rx) = mpsc::channel();
        let paths = paths.to_vec();
        #[cfg(feature = "ui-lab")]
        let _ = tx.send(super::lab::gather(&paths));
        #[cfg(not(feature = "ui-lab"))]
        std::thread::spawn(move || {
            let _ = tx.send(folder::gather(&paths));
        });
        self.brought.push(rx);
        self.said = Some((t!("den.looking").into(), false));
        self.take_up(QUICK, cx);
        cx.notify();
    }

    /// Pick what was brought in, once it has been looked through.
    fn take_up(&mut self, patience: Duration, cx: &mut Context<Self>) {
        let mut found = Vec::new();
        let n = self.brought.len();
        self.brought.retain(|rx| match rx.recv_timeout(patience) {
            Ok(f) => {
                found.extend(f);
                false
            }
            Err(e) => e == mpsc::RecvTimeoutError::Timeout,
        });
        if self.brought.len() == n {
            return;
        }
        cx.notify();
        let Some((first, _)) = found.first().cloned() else {
            self.said = Some((t!("den.novideos").into(), true));
            return;
        };
        let dir = first.parent().map(Path::to_path_buf);
        if dir != self.cur {
            self.enter_at(dir, Some(first), cx);
        } else if let Some(i) = self.find(&first) {
            self.go(i, false);
        }
        self.said = Some((t!("den.took", n = found.len()).into(), false));
        self.kinds_left.lock().unwrap().extend(found.iter().filter(|f| f.1).map(|f| f.0.clone()));
        self.picked.extend(found);
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-lab")]
        let ask = super::lab::picker(false);
        #[cfg(not(feature = "ui-lab"))]
        let ask = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = ask.await {
                let _ = this.update(cx, |d, cx| d.take_in(&paths, cx));
            }
        })
        .detach();
    }

    fn take_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.link.read(cx).text.clone();
        if self.fetch(&text) {
            self.link.update(cx, |l, cx| l.set("", cx));
            self.linking = false;
            window.focus(&self.focus, cx);
        } else {
            window.focus(&self.link.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// Download these links, after those that were asked for before. All of them
    /// or none: what is not a link can be put right while the others are there.
    fn fetch(&mut self, text: &str) -> bool {
        let dir = self.dl_dir.clone().or_else(|| self.cur.clone());
        let (Some(urls), Some(dir)) = (links_in(text), &dir) else {
            let why = if dir.is_some() { t!("den.dl.notalink") } else { t!("den.dl.nofolder") };
            self.said = Some((why.into(), true));
            return false;
        };
        self.said = None;
        for url in urls {
            let l = &self.links;
            // asked for twice, it is still one video
            if l.on.as_ref().is_none_or(|f| f.url != url) && l.next.iter().all(|n| n.0 != url) {
                self.links.next.push_back((url, dir.clone()));
            }
        }
        if self.links.on.is_none() {
            self.fetch_next();
        }
        true
    }

    /// How much of the download that is running is there.
    pub fn fetched(&self) -> Option<f32> {
        self.links.on.as_ref().map(|f| f.pct as f32 / 100.0)
    }

    /// Begin with the next link. `false` when there is none.
    fn fetch_next(&mut self) -> bool {
        self.links.on = self.links.next.pop_front().map(|(url, dir)| {
            #[cfg(feature = "ui-lab")]
            let job = {
                super::lab::stub("download");
                dl::Job::lab(dir)
            };
            #[cfg(not(feature = "ui-lab"))]
            let job = dl::start(&url, &dir, &self.dl_args);
            Fetch { url, job, pct: 0.0, eta: String::new() }
        });
        self.links.on.is_some()
    }

    /// Stop the download that is running, which it does as it is let go of, and
    /// go on with the next one, or stop them all.
    fn cancel(&mut self, all: bool) {
        if all {
            self.links.next.clear();
        }
        self.said = Some((t!("den.dl.cancelled").into(), false));
        if !self.fetch_next() {
            self.links = Links::default();
        }
    }

    /// The window is going, and its downloads with it.
    pub fn hang_up(&mut self) {
        self.links = Links::default();
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.links.on else { return };
        let mut news = None;
        let done = f.job.pump(&mut |p| news = Some(p));
        if let Some(p) = news {
            (f.pct, f.eta) = (p.pct, p.eta);
        }
        cx.notify();
        let Some(done) = done else { return };
        let url = std::mem::take(&mut f.url);
        let alone = self.links.next.is_empty() && self.links.got + self.links.lost.len() == 0;
        match done {
            Ok(p) => {
                self.links.got += 1;
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.said = Some((t!("den.dl.fetched", name = name).into(), false));
                // the folder says whether it has a script
                self.picked.insert(p.clone(), false);
                // one of many does not take the cursor away from somebody who
                // is looking around meanwhile
                let land = match self.coming.take() {
                    _ if alone => Some(p),
                    Some(c) => c.land,
                    None => self.row(self.at).map(|r| r.path.clone()),
                };
                self.read(land, cx);
            }
            Err(e) if e.is::<dl::NoTool>() => {
                // nothing is wrong with the links, so they wait for the tool
                let mut back = vec![url];
                back.extend(std::mem::take(&mut self.links).next.into_iter().map(|n| n.0));
                if self.linking {
                    back.push(self.link.read(cx).text.trim().to_string());
                }
                self.link.update(cx, |l, cx| l.set(back.join(" ").trim(), cx));
                self.linking = true;
                self.said = Some((format!("{e:#}").into(), true));
                return;
            }
            Err(e) => {
                let why = if alone { format!("{e:#}") } else { format!("{url}: {e:#}") };
                self.said = Some((why.clone().into(), true));
                self.links.lost.push(why);
            }
        }
        if !self.fetch_next() {
            let Links { got, lost, .. } = std::mem::take(&mut self.links);
            let of = got + lost.len();
            match lost.len() {
                _ if of == 1 => {}
                0 => self.said = Some((t!("den.dl.fetched.many", n = of).into(), false)),
                k => self.said = Some((t!("den.dl.lost", k = k, n = of, why = lost.join("; ")).into(), true)),
            }
        }
    }

    fn selected_model(&self) -> String {
        if self.model.is_empty() {
            self.engine.bundle().map(|b| b.manifest.pack.clone()).unwrap_or_default()
        } else {
            self.model.clone()
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if !self.picking.is_empty() {
            return;
        }
        let given = self.given();
        let drafted = |h: &Held| (h.what == Of::Video(false) || self.overwrite && h.what == Of::Video(true)) && !given.contains_key(&h.path);
        let videos: Vec<PathBuf> = by_folder(&self.picked).into_iter().filter(drafted).map(|h| h.path).collect();
        if videos.is_empty() {
            if self.picked.is_empty() {
                self.said = Some((t!("den.pickfirst").into(), true));
            }
            return;
        }
        let mut set = Settings::load();
        set.last_dir = self.cur.as_ref().map(|d| d.display().to_string());
        (set.autocrop, set.crop_edit) = (self.autocrop, self.crop_edit);
        set.remember_presentation();
        set.save();
        let params = self.engine.params();
        let model = self.selected_model();
        self.engine.enqueue(videos, params, |v| Opts {
            overwrite: self.overwrite,
            autocrop: self.autocrop,
            crop_edit: self.crop_edit,
            vr: self.vr.contains(v),
            model: model.clone(),
        });
        self.picked.clear();
        self.gone = None;
        self.vr.clear();
        self.overwrite = self.force;
        self.said = None;
        cx.emit(Started);
    }

    /// The probe pool reads what is on screen, and a little past it.
    fn wish(&self, range: std::ops::Range<usize>) {
        let known = self.probes.lock().unwrap();
        let end = (range.end + folder::PROBE_LOOKAHEAD).min(self.rows.len());
        // popped from the back, so the rows on screen go last
        let mut want: Vec<PathBuf> = (range.start..end)
            .filter(|i| !self.is_folder(*i))
            .filter_map(|i| self.row(i).map(|r| r.path.clone()))
            .filter(|p| !known.contains_key(p))
            .collect();
        want.reverse();
        *self.want.lock().unwrap() = want;
        let known = self.kinds.lock().unwrap();
        let seen = range.rev().filter_map(|i| self.row(i)).filter(|r| r.scripted && !known.contains_key(&r.path));
        *self.kinds_seen.lock().unwrap() = seen.map(|r| r.path.clone()).collect();
    }

    /// The same for the list of picks, after what the folder needs. All of them
    /// are asked for in the end, a few at a time: their length is added up.
    fn wish_held(&self, range: std::ops::Range<usize>) {
        let known = self.probes.lock().unwrap();
        let rows = &self.held.1;
        let videos = |h: &[Held]| {
            h.iter().filter(|h| matches!(h.what, Of::Video(_)) && !known.contains_key(&h.path)).map(|h| h.path.clone()).take(AHEAD).collect::<Vec<_>>()
        };
        let mut first = videos(&rows[range.start.min(rows.len())..range.end.min(rows.len())]);
        first.extend(videos(rows));
        // popped from the back
        first.reverse();
        let mut want = self.want.lock().unwrap();
        first.append(&mut want);
        *want = first;
    }

    /// What the goblins have been given and are not through with.
    fn given(&self) -> Given {
        self.engine.jobs().iter().map(|j| (j.video.clone(), j.phase())).filter(|j| !j.1.over()).collect()
    }

    /// Count what is picked, if anything about it has changed.
    fn tally(&mut self, given: &Given) -> Tally {
        // the same whatever order they come in
        let there = given.keys().fold(0u64, |sum, p| {
            let mut h = std::hash::DefaultHasher::new();
            p.hash(&mut h);
            sum.wrapping_add(h.finish())
        });
        let (kinds, probes) = (self.kinds.lock().unwrap(), self.probes.lock().unwrap());
        let seen = (self.turns, self.picked.turns, kinds.len(), probes.len(), self.overwrite, there);
        if let Some((_, t)) = self.counted.as_ref().filter(|c| c.0 == seen) {
            return *t;
        }
        let shown = self.rows.iter().filter_map(|k| self.videos.get(k.checked_sub(self.folders.len())?));
        let videos = shown.clone().count();
        let picked = &self.picked.all;
        let new = || picked.iter().filter(|p| !given.contains_key(p.0));
        let old = || new().filter(|p| *p.1).map(|p| p.0);
        let drafted = || new().filter(|p| self.overwrite || !*p.1);
        let t = Tally {
            every: videos > 0 && picked.len() >= videos && shown.clone().all(|r| picked.contains_key(&r.path)),
            away: picked.keys().filter(|p| p.parent() != self.cur.as_deref()).count(),
            queued: picked.len() - new().count(),
            old: old().count(),
            by_hand: old().filter(|p| kinds.get(*p) == Some(&ScriptKind::Hand)).count(),
            known: drafted().filter_map(|p| probes.get(p.0)?.dur_ms).sum(),
            long: drafted().map(|p| probes.get(p.0).map(|p| p.dur_ms.unwrap_or(0.0))).sum(),
            whole: picked.keys().map(|p| probes.get(p).map(|p| p.dur_ms.unwrap_or(0.0))).sum(),
        };
        drop((kinds, probes));
        self.counted = Some((seen, t));
        t
    }
}

impl Drop for Den {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Screen for Den {
    const OVER_SCENE: bool = true;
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
        if self.menu.take().is_some() && id == "clear" {
            return;
        }
        const PAGE: usize = 15;
        match id {
            "up" => self.go(self.at.saturating_sub(1), false),
            "down" => self.go(self.at + 1, false),
            "pageup" => self.go(self.at.saturating_sub(PAGE), false),
            "pagedown" => self.go(self.at + PAGE, false),
            "home" => self.go(0, false),
            "end" => self.go(usize::MAX, false),
            "runup" => self.run_to(self.at.saturating_sub(1)),
            "rundown" => self.run_to(self.at + 1),
            "open" if self.is_folder(self.at) => {
                let to = self.row(self.at).map(|r| r.path.clone());
                self.enter(to, cx);
            }
            "open" => self.toggle(self.at, cx),
            "back" => self.up(cx),
            "select" => {
                self.toggle(self.at, cx);
                self.go(self.at + 1, false);
            }
            "all" => {
                let shown: BTreeMap<PathBuf, bool> = (0..self.rows.len())
                    .filter(|i| !self.is_folder(*i))
                    .filter_map(|i| self.row(i).map(|r| (r.path.clone(), r.scripted)))
                    .collect();
                if shown.keys().all(|p| self.picked.contains_key(p)) {
                    self.picked.retain(|p, _| !shown.contains_key(p));
                    self.vr.retain(|p| !shown.contains_key(p));
                } else {
                    self.picked.extend(shown);
                }
            }
            "start" => self.start(cx),
            "filter" => {
                let f = self.filter.read(cx).focus_handle(cx);
                window.focus(&f, cx);
            }
            "link" => {
                self.linking = true;
                let pasted = super::paste(cx).and_then(|c| c.text()).unwrap_or_default();
                // links on the clipboard are almost always those that are meant
                if let Some(urls) = links_in(&pasted) {
                    self.link.update(cx, |l, cx| l.set(&urls.join(" "), cx));
                }
                let f = self.link.read(cx).focus_handle(cx);
                window.focus(&f, cx);
            }
            "vr" if !self.is_folder(self.at) => {
                if let Some((p, s)) = self.row(self.at).map(|r| (r.path.clone(), r.scripted)) {
                    if !self.vr.remove(&p) {
                        // marking it says it is to be drafted, too
                        self.picked.insert(p.clone(), s);
                        self.vr.insert(p);
                    }
                }
            }
            "overwrite" => self.overwrite = !self.overwrite,
            "autocrop" => self.autocrop = !self.autocrop,
            "cropedit" if self.autocrop => self.crop_edit = !self.crop_edit,
            "refresh" => self.refresh(cx),
            "reveal" => {
                if let Some(d) = &self.cur {
                    folder::reveal(d, self.row(self.at).map(|r| r.path.as_path()));
                }
            }
            "clear" if self.links.on.is_some() => self.cancel(false),
            "clear" | "unpick" => self.unpick(None),
            "undo" => {
                if let Some(g) = self.gone.take() {
                    self.picked.extend(g.picks);
                    self.vr.extend(g.vr);
                }
            }
            "tray" => {
                self.tray = !self.tray;
                if self.tray_focus.is_focused(window) {
                    window.focus(&self.focus, cx);
                }
                let mut s = Settings::load();
                s.tray = self.tray;
                s.save();
            }
            "clear-all" => self.cancel(true),
            _ => {}
        }
    }
}

/// The videos whose draft is done.
fn ready(engine: &Engine) -> BTreeSet<PathBuf> {
    engine.jobs().iter().filter(|j| j.phase() == Phase::Ready).map(|j| j.video.clone()).collect()
}

/// The links in a text, one or more with space between them. `None` when there
/// is anything else in it.
fn links_in(text: &str) -> Option<Vec<String>> {
    let all: Vec<_> = text.split_whitespace().map(str::to_string).collect();
    (!all.is_empty() && all.iter().all(|l| dl::is_url(l))).then_some(all)
}

/// How far the queue is with a video.
fn going(p: Phase, sk: &Skin) -> (Icon, &'static str, gpui::Rgba) {
    match p {
        Phase::Working => (Icon::Play, t!("den.drafting"), sk.hi_bright),
        p if p.needs_you() => (Icon::Ask, crate::lang::t(p.key()), sk.warn),
        _ => (Icon::Clock, t!("den.queued"), sk.ink_soft),
    }
}

fn kind_name(k: ScriptKind) -> (Icon, &'static str) {
    match k {
        ScriptKind::Ai => (Icon::Robot, t!("den.kind.ai")),
        ScriptKind::Hand => (Icon::Hand, t!("den.kind.hand")),
        ScriptKind::Unknown => (Icon::Unknown, t!("den.kind.unknown")),
    }
}

impl Render for Den {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sk = Skin::now(window, cx);
        // the room of the list, and what the filter takes of it
        let wide = f32::from(window.viewport_size().width) / super::skin::zoom() - SIDE - 3.0 * GAP;
        let sought = if wide < 700.0 { 130.0 } else { 200.0 };
        // where we are, and every step of it a way back
        let mut path = div().flex().flex_1().min_w_0().items_center().overflow_hidden();
        let step = |id: gpui::ElementId, name: String, last: bool| {
            let hot = sk.hi_bright;
            sk.reach(div().measured(id), Vec::new()).flex_none().px(px(4.0)).h(px(CTL)).rounded(px(super::skin::ROUND)).flex().items_center().cursor_pointer()
                .hover(move |s| s.text_color(hot))
                .text_color(if last { sk.ink } else { sk.ink_soft })
                .child(div().font_family(sk.sans()).text_size(px(13.0)).line_height(px(20.0)).whitespace_nowrap().child(name))
        };
        let slash = || sk.label("/").text_color(sk.edge);
        if cfg!(windows) {
            path = path.child(step("drives".into(), t!("den.drives").to_string(), self.cur.is_none()).on_click(cx.listener(|d, _, _, cx| {
                d.enter(None, cx);
                cx.notify();
            })));
        }
        if let Some(cur) = &self.cur {
            let mut parts: Vec<&Path> = cur.ancestors().collect();
            parts.reverse();
            let n = parts.len();
            // as many of them as there is room for, counted from where we are
            let mut room = wide - sought - 300.0;
            let named = |p: &Path| p.file_name().map_or(3, |f| f.to_string_lossy().chars().count());
            let fit = parts.iter().rev().take_while(|p| {
                room -= named(p) as f32 * 8.0 + 16.0;
                room > 0.0
            });
            let skip = n - fit.count().max(1);
            // the root of a Linux path is its own separator
            let mut parted = cfg!(windows);
            if skip > 0 {
                path = path.when(parted, |d| d.child(slash())).child(sk.label("…").px(px(4.0)));
                parted = true;
            }
            for (i, p) in parts.into_iter().enumerate().skip(skip) {
                let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().to_string());
                let to = p.to_path_buf();
                let before = std::mem::replace(&mut parted, cfg!(windows) || p.file_name().is_some());
                path = path.when(before, |d| d.child(slash())).child(step(("crumb", i).into(), name, i + 1 == n).on_click(cx.listener(
                    move |d, _, _, cx| {
                        d.enter(Some(to.clone()), cx);
                        cx.notify();
                    },
                )));
            }
        }
        let typing = self.filter.read(cx).focus_handle(cx).is_focused(window);
        let top = div().flex().flex_none().gap(px(GAP)).items_center().pl(px(PAD - 4.0)).pr(px(PAD)).h(px(BAR))
            .child(path)
            .child(
                sk.slot().flex_none().w(px(sought)).h(px(CTL)).px(px(GAP)).flex().items_center().gap(px(6.0))
                    .border_color(if typing { sk.hi } else { sk.edge })
                    .child(sk.icon(Icon::Filter).text_color(sk.ink_soft))
                    .child(div().flex_1().min_w_0().child(self.filter.clone())),
            )
            .child({
                let words = if self.picked.is_empty() { t!("den.tray").to_string() } else { t!("den.tray.n", n = self.picked.len()) };
                sk.button("tray", (Icon::Check, words), if self.tray { Tone::On } else { Tone::Plain })
                    .tooltip(hint::<Self>("tray", t!("den.tip.tray"))).on_click(act(cx, "tray"))
            })
            .child(sk.sign("files", Icon::Folder, Tone::Plain).tooltip(super::tip(t!("den.files"))).on_click(cx.listener(|d, _, window, cx| d.choose(window, cx))))
            .child(sk.sign("link", Icon::Link, Tone::Plain).tooltip(hint::<Self>("link", t!("den.link.button"))).on_click(act(cx, "link")));
        let n = self.rows.len();
        let columns = !self.tray || wide - TRAY >= ROOMY;
        // what the goblins have already been given
        let given = std::rc::Rc::new(self.given());
        let tally = self.tally(&given);
        let held = given.clone();
        let list = gpui::uniform_list(
            "den",
            n,
            cx.processor(move |d: &mut Self, range: std::ops::Range<usize>, window, cx| {
                d.wish(range.clone());
                let sk = Skin::now(window, cx);
                let (probes, kinds) = (d.probes.clone(), d.kinds.clone());
                let (probes, kinds) = (probes.lock().unwrap(), kinds.lock().unwrap());
                range
                    .filter_map(|i| {
                        let r = d.row(i)?;
                        let folder = d.is_folder(i);
                        let name = called(&r.path);
                        let count = if folder { d.picked.in_folder(&r.path) } else { 0 };
                        let on = if folder { count > 0 } else { d.picked.contains_key(&r.path) };
                        let total = folder.then(|| d.folder_sizes.get(&r.path).copied()).flatten();
                        let partial = folder && on && total != Some(count);
                        let tick = if partial { sk.tick_mark(Some(Mark::Less)) } else { sk.tick(on) };
                        // The whole first column picks. The icon and name still open a folder.
                        let pick = div().measured(("pick", i)).w(px(COL)).h_full().flex_none().flex().items_center().justify_center()
                            .child(tick)
                            .when(folder, |s| s.tooltip(super::tip(t!("den.tip.folder"))))
                            .on_click(cx.listener(move |d, e: &gpui::ClickEvent, window, cx| {
                                cx.stop_propagation();
                                window.focus(&d.focus, cx);
                                if e.modifiers().shift && !folder {
                                    d.run_to(i);
                                } else {
                                    d.go(i, false);
                                    d.toggle(i, cx);
                                }
                                cx.notify();
                            }));
                        let mut row = div().measured(i).flex().items_center().pr(px(PAD)).h(px(ROW)).w_full().cursor_pointer()
                            .when(i != d.at, |s| s.hover(|s| s.bg(sk.panel)))
                            .when(i == d.at, |s| sk.here(s))
                            .child(pick);
                        let name = sk.text(name).flex_1().min_w_0().overflow_hidden().text_ellipsis().when(on, |t| t.text_color(sk.hi_bright));
                        if folder {
                            row = row.child(sk.icon(Icon::Folder).text_color(sk.hi).mr(px(GAP))).child(name);
                            if d.picking.contains_key(&r.path) {
                                row = row.child(sk.label(t!("den.folder.reading")));
                            } else if on {
                                let picked = match total {
                                    Some(n) if n > count => t!("den.folder.partial", n = count, total = n),
                                    _ => t!("den.took", n = count),
                                };
                                row = row.child(sk.label(picked).text_color(sk.hi_bright));
                            }
                        } else {
                            let p = probes.get(&r.path);
                            let mark = d.vr.contains(&r.path);
                            row = row.child(name);
                            let vr = if mark { Some(sk.warn) } else { p.is_some_and(|p| p.vr).then_some(sk.ink_soft) };
                            let state = match given.get(&r.path) {
                                Some(p) => Some(going(*p, &sk)),
                                None if r.scripted => {
                                    let (i, s) = kinds.get(&r.path).map_or((Icon::Unknown, "…"), |k| kind_name(*k));
                                    Some((i, s, sk.ink_soft))
                                }
                                None => None,
                            };
                            row = row.when(columns, |row| row
                                .child(div().w(px(VR)).flex_none().children(vr.map(|c| sk.icon(Icon::Vr).text_color(c))))
                                .child(div().w(px(KIND)).flex_none().children(state.map(|(i, s, c)| {
                                    div().flex().items_center().gap(px(6.0)).text_color(c).child(sk.icon(i)).child(sk.label(s).text_color(c))
                                }))));
                            let dur = match p {
                                Some(p) => p.dur_ms.map_or("—".into(), |ms| super::clock(ms, 0)),
                                None => t!("den.length.unknown").to_string(),
                            };
                            row = row.when(columns, |row| row.child(sk.number(dur).flex_none().w(px(LONG)).text_color(sk.ink_soft).text_right()));
                        }
                        let path = r.path.clone();
                        let row = row.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |d, e: &gpui::MouseDownEvent, _, cx| {
                            // the folder behind the rows has a menu too
                            cx.stop_propagation();
                            d.go(i, false);
                            d.menu = Some(Menu { at: e.position, path: path.clone(), what: if folder { On::Folder } else { On::Video } });
                            cx.notify();
                        }));
                        Some(row.on_click(cx.listener(move |d, e: &gpui::ClickEvent, window, cx| {
                            window.focus(&d.focus, cx);
                            if d.is_folder(i) {
                                d.go(i, false);
                                d.run("open", window, cx);
                            } else if e.modifiers().shift {
                                d.run_to(i);
                            } else {
                                d.go(i, false);
                                if e.click_count() == 2 || e.modifiers().secondary(cx) {
                                    d.toggle(i, cx);
                                }
                            }
                            cx.notify();
                        })))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.list)
        .size_full();
        // the folders come first
        let films = n > 0 && !self.is_folder(n - 1);
        let heads = div().flex().flex_none().items_center().h(px(ROW)).pr(px(PAD))
            .child(
                sk.reach(div().measured("every"), Vec::new()).w(px(COL)).h_full().flex_none().flex().items_center().justify_center().cursor_pointer()
                    .when(!films, |d| d.opacity(super::skin::OFF))
                    .child(sk.tick(tally.every))
                    .on_click(act(cx, "all"))
                    .tooltip(hint::<Self>("all", t!("cmd.all"))),
            )
            .child(sk.label(t!("den.col.name")).flex_1())
            .when(columns, |d| d
                .child(sk.label(t!("den.col.script")).w(px(KIND)))
                .child(div().w(px(LONG)).flex().justify_end().child(sk.label(t!("den.col.length")).text_color(sk.ink_soft))));
        let slow = self.coming.as_ref().map(|c| c.since.elapsed() > Duration::from_secs(3));
        let empty = (n == 0).then(|| {
            let words = match (&self.ill, slow) {
                (_, Some(false)) => None,
                (_, Some(true)) => Some(t!("den.slow").to_string()),
                (Some(e), _) => Some(t!("den.unreadable", e = e)),
                _ => Some(t!("den.empty").to_string()),
            };
            div().absolute().inset_0().flex().flex_col().items_center().justify_center().gap(px(16.0)).p(px(24.0))
                .children(slow.map(|_| div().w(px(160.0)).child(demo::wait("folder", Duration::from_millis(250), &sk, cx))))
                .children(words.map(|w| sk.prose(w).max_w(px(400.0))))
        });

        // the one under the cursor: what it looks like, and what is there
        let here = (!self.is_folder(self.at)).then(|| self.row(self.at).map(|r| (r.path.clone(), r.scripted))).flatten();
        let probe = here.as_ref().and_then(|r| {
            let known = self.probes.lock().unwrap();
            known.get(&r.0).map(|p| p.dur_ms)
        });
        // asked for once its length is known, so the frame is one from inside it
        let face = here.as_ref().filter(|_| probe.is_some()).map(|r| r.0.clone());
        let face = self.still.of(face.as_deref(), probe.flatten(), window, cx, |d| &mut d.still);
        let line = here.as_ref().filter(|r| r.1).and_then(|r| {
            self.traces.get(&r.0.with_extension("funscript"), cx, |d| &mut d.traces)
        });
        let sick = self.engine.sick().is_some();
        let scene = match (&here, &line, sick) {
            (Some(r), Some(l), false) if r.1 => Some(Act::Script(l.clone())),
            // it is being read
            (Some(r), None, false) if r.1 => None,
            _ => {
                let sum = self.engine.summary();
                Some(Act::Goblin(match (sick, sum.working, sum.unseen) {
                    (true, ..) => Mood::Worry,
                    (_, 0, 0) => Mood::Idle,
                    (_, 0, _) => Mood::Cheer,
                    _ => Mood::Work,
                }))
            }
        };
        stage::show(scene);
        let mut about = div().measured("about").flex().flex_col().gap(px(GAP)).min_h_0().overflow_y_scroll();
        if here.is_some() {
            let pending = probe.is_none() || self.still.waiting;
            about = about.child(sk.slot().w_full().h(px(SCREEN)).flex_none().p(raw(1.0)).child(
                gpui::canvas(
                    |_, _, _| {},
                    move |b, _, window: &mut Window, cx| {
                        if let Some(img) = face {
                            player::show(window, cx, player::fit(b, still::SIZE.0 as f32 / still::SIZE.1 as f32), img);
                        }
                    },
                )
                .size_full(),
            ).children(pending.then(|| demo::awaited("still", &sk, cx))));
        }
        about = match &here {
            Some(r) => {
                let name = r.0.file_name().unwrap_or_default().to_string_lossy().to_string();
                let long = probe.flatten().map_or(String::new(), |ms| super::clock(ms, 0));
                about
                    .child(
                        div().flex().gap(px(GAP))
                            .child(sk.text(name).flex_1().min_w_0().overflow_hidden().text_ellipsis())
                            .child(sk.number(long).flex_none().text_color(sk.ink_soft)),
                    )
                    .children(line.map(|l| trace(l, probe.flatten()).w_full().h(px(CTL))))
                    .child(
                        sk.check("vr", (Icon::Vr, t!("den.isvr")), self.vr.contains(&r.0)).on_click(act(cx, "vr")).tooltip(hint::<Self>("vr", t!("den.tip.vr"))),
                    )
            }
            None => about.child(sk.prose(match (sick, self.engine.bundle().is_some()) {
                (true, _) => t!("den.says.sick"),
                (_, false) => t!("den.says.waking"),
                _ => t!("den.says.idle"),
            })).children((!sick && self.engine.bundle().is_none()).then(|| demo::wait("waking", Duration::ZERO, &sk, cx))),
        };
        let models = self.engine.bundle().map(|b| b.pack_names()).filter(|n| n.len() > 1).map(|names| {
            div().flex().flex_none().items_center().gap(px(GAP)).child(sk.label(t!("bench.script")).w(px(NAME)).flex_none())
                .child(self.picker.field(&sk, &names, &self.selected_model(), cx, |d| &mut d.picker, |d, m| d.model = m))
        });
        // the ones not in sight are the ones that get forgotten
        let away = tally.away;
        // what will be drafted is what is counted, and what is replaced is
        // asked only where there is something to replace
        let old = tally.old;
        let n_picked = self.picked.len() - tally.queued - if self.overwrite { 0 } else { old };
        let go = match n_picked {
            _ if !self.picking.is_empty() => t!("den.folder.reading").to_string(),
            0 if tally.queued > 0 => t!("den.start.nothing").to_string(),
            0 if old > 0 => t!("den.start.scripted").to_string(),
            0 => t!("den.start.none").to_string(),
            1 => t!("den.start.one").to_string(),
            n => t!("den.start", n = n),
        };
        let by_hand = tally.by_hand;
        let takes = self.engine.pace().zip(tally.long).map(|(p, l)| p * l / 1000.0).filter(|t| *t > 0.0);
        let replace = (old > 0).then(|| {
            let words = if old == 1 { t!("den.overwrite.one").to_string() } else { t!("den.overwrite", n = old) };
            div().flex().flex_col()
                .child(sk.check("overwrite", (Icon::Again, words), self.overwrite).on_click(act(cx, "overwrite")).tooltip(hint::<Self>("overwrite", t!("den.tip.overwrite"))))
                .children((self.overwrite && by_hand > 0).then(|| sk.prose(t!("den.byhand", n = by_hand))))
        });
        // a style that comes along from the last script is said, not slipped in
        let params = self.engine.params();
        let carried = (params != crate::style::Params::default()).then(|| {
            div().flex().flex_col().gap(px(4.0))
                .child(sk.prose(t!("den.style")))
                .child(sk.text(super::bench::told(&params)).whitespace_normal().text_color(sk.warn))
                .child(sk.quiet("house", (Icon::Back, t!("den.style.reset"))).ml(px(-GAP)).self_start().on_click(cx.listener(|d, _, _, cx| {
                    d.engine.set_params(crate::style::Params::default());
                    let mut s = Settings::load();
                    s.last_params = None;
                    s.save();
                    cx.notify();
                })))
        });
        // what the video is above, what happens next below: the switches stay
        // where they are whatever is highlighted
        // Keep Start visible while the options scroll.
        let options = div().measured("options").flex().flex_col().min_h_0().gap(px(PAD)).overflow_y_scroll()
            // room for the side and shadow of the last key, out of the gap below
            .pb(px(GAP)).mb(px(-GAP))
            .children((away > 0 && !self.tray).then(|| {
                sk.quiet("away", t!("den.elsewhere", k = away)).ml(px(-GAP)).self_start().text_color(sk.hi_bright).on_click(act(cx, "tray"))
            }))
            .children(carried)
            .child(
                div().flex().flex_col()
                    .child(sk.check("autocrop", (Icon::Scan, t!("den.autocrop")), self.autocrop).on_click(act(cx, "autocrop")).tooltip(hint::<Self>("autocrop", t!("den.tip.autocrop"))))
                    .child(
                        // it belongs to the one above, and means nothing without it
                        div().pl(px(24.0)).when(!self.autocrop, |d| d.opacity(super::skin::OFF)).child(
                            sk.check("cropedit", (Icon::Eye, t!("den.cropedit")), self.crop_edit && self.autocrop)
                                .on_click(act(cx, "cropedit"))
                                .tooltip(hint::<Self>("cropedit", t!("den.tip.cropedit"))),
                        ),
                    )
                    .children(replace),
            )
            .children(models);
        // files stay until their video leaves the queue, so all of them add up
        let short = (n_picked > 0).then(|| self.engine.short_of_space(tally.known / 1000.0)).flatten().map(|(need, free)| {
            div().flex().flex_col().flex_none()
                .child(sk.prose(t!("den.space", need = human(need), free = human(free))).text_color(sk.warn))
                .child(sk.quiet("space", (Icon::Disk, t!("den.space.see"))).ml(px(-GAP)).self_start().on_click(cx.listener(|_, _, _, cx| cx.emit(Files))))
        });
        let setup = sk.side_slab().flex().flex_col().min_h_0().gap(px(PAD))
            .child(options)
            .children(short)
            .child(
                sk.main("start", (Icon::Play, go), if n_picked == 0 || !self.picking.is_empty() { Tone::Off } else { Tone::Go }).flex_none()
                    .tooltip(hint::<Self>("start", t!("cmd.start")))
                    .children(takes.map(|t| sk.label(super::about(t)).text_color(sk.shade)))
                    .on_click(act(cx, "start")),
            );
        let side = div().flex().flex_col().flex_none().justify_between().w(px(SIDE)).h_full().gap(px(GAP))
            .child(sk.side_slab().flex().flex_col().min_h_0().child(about))
            .child(setup);
        let mut main = sk.slab().occlude().flex().flex_col().h(gpui::relative(stage::LIST)).child(top);
        if self.linking {
            main = main.child(
                div().flex_none().h(px(BAR)).px(px(PAD)).flex().items_center().gap(px(GAP))
                    .child(sk.title(t!("den.link.button")))
                    .child(sk.slot().flex_1().h(px(CTL)).px(px(GAP)).flex().items_center().border_color(sk.hi).child(div().flex_1().min_w_0().child(self.link.clone())))
                    .child(sk.button("link-go", (Icon::Download, t!("den.link.go")), Tone::Go)
                        .on_click(cx.listener(|d, _, window, cx| d.take_link(window, cx))))
                    .child(sk.quiet("link-no", t!("common.cancel")).on_click(cx.listener(|d, _, window, cx| {
                        d.linking = false;
                        window.focus(&d.focus, cx);
                        cx.notify();
                    }))),
            );
        }
        let tray = self.tray.then(|| self.tray(tally, held, &sk, self.tray_focus.is_focused(window), cx));
        main = main.child(sk.well().flex().flex_1().min_h_0().child(div().flex().flex_col().flex_1().min_w_0().child(heads).child(sk.seam())
            .child(
                div().relative().flex_1().min_h_0().child(list).children(empty)
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(|d, e: &gpui::MouseDownEvent, _, cx| {
                        d.menu = d.cur.clone().map(|path| Menu { at: e.position, path, what: On::Here });
                        cx.notify();
                    })),
            )).children(tray));
        let line = |s: SharedString, c, least: f32| {
            div().flex_none().h(px(BAR)).flex().items_center().gap(px(GAP)).px(px(PAD))
                .child(sk.text(s).flex_1().min_w(px(least)).overflow_hidden().text_ellipsis().text_color(c))
        };
        if let Some((s, bad)) = &self.said {
            main = main.child(line(s.clone(), if *bad { sk.danger } else { sk.hi_bright }, 0.0));
        }
        if let Some(g) = &self.gone {
            main = main.child(line(t!("den.unpicked", n = g.picks.len()).into(), sk.hi_bright, 0.0)
                .child(sk.quiet("undo", (Icon::Back, t!("bench.key.undo"))).text_color(sk.hi_bright).on_click(act(cx, "undo")).tooltip(hint::<Self>("undo", t!("bench.key.undo")))));
        }
        if let Some(f) = &self.links.on {
            let far = if f.pct > 0.0 { demo::bar(&sk, f.pct as f32 / 100.0).into_any_element() } else { demo::wait("fetch", Duration::ZERO, &sk, cx).into_any_element() };
            let what = f.job.dest().and_then(|d| d.file_name()).map_or_else(|| t!("den.dl.asking").to_string(), |w| w.to_string_lossy().to_string());
            let more = self.links.next.len();
            main = main.child(
                // in a small window the bar gives way to the name
                line(what.into(), sk.hi_bright, 160.0)
                    .child(div().w(px(180.0)).min_w(px(48.0)).child(far))
                    .child(sk.text(format!("{:.0}%  {}", f.pct, f.eta)).flex_none().text_color(sk.ink_soft))
                    .children((more > 0).then(|| sk.text(t!("den.dl.more", n = more)).flex_none().text_color(sk.ink_soft)))
                    .child(sk.quiet("clear", t!("common.cancel")).on_click(act(cx, "clear")))
                    .children((more > 0).then(|| sk.quiet("clear-all", t!("den.dl.cancel.all")).on_click(act(cx, "clear-all")))),
            );
        }
        let body = div().relative().flex().size_full().min_h_0().p(px(GAP)).gap(px(GAP))
            .child(
                div().measured("scene").absolute().inset_0()
                    .on_click(|_, window, _| stage::ride(window)),
            )
            .child(div().relative().flex().flex_col().flex_1().min_w_0().h_full().child(main)
                .children((!stage::animated()).then(|| demo::poster(&sk))))
            .child(side)
            .children(self.menu.as_ref().map(|m| self.offers(m, &sk, cx)));
        frame(self, &sk, cx, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list of picks and the queue go by the folders, and in each by the
    /// order it is listed in, whatever the case of a name.
    #[test]
    fn picks_are_kept_folder_by_folder() {
        let at = |p: &str| PathBuf::from(p);
        let picked: BTreeMap<PathBuf, bool> =
            [("a/z.mp4", false), ("a/m/x.mp4", true), ("a/B.mp4", false), ("a/c.mp4", true), ("b/1.mp4", false)].map(|(p, s)| (at(p), s)).into();
        let rows: Vec<_> = by_folder(&picked).into_iter().map(|h| (h.path, h.what)).collect();
        let want = [
            ("a", Of::Folder(3)), ("a/B.mp4", Of::Video(false)), ("a/c.mp4", Of::Video(true)), ("a/z.mp4", Of::Video(false)),
            ("a/m", Of::Folder(1)), ("a/m/x.mp4", Of::Video(true)),
            ("b", Of::Folder(1)), ("b/1.mp4", Of::Video(false)),
        ];
        assert_eq!(rows, want.map(|(p, w)| (at(p), w)));
        assert!(by_folder(&BTreeMap::new()).is_empty());
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/den.rs");
