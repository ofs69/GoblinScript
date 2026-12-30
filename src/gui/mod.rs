//! The window. Everything a person does with the goblins happens in it: pick
//! videos (`den`), watch a batch (`board`), aim and crop what needs a human eye
//! (`aim`, `crop`), and judge a script against its video (`bench`).
//!
//! It is drawn natively, by GPUI, on Windows and on Linux. Two ways in:
//!
//! * [`run`] is the app itself, and holds all of the screens at once.
//! * [`crop`], [`aim`], [`review`] and [`bench`] put one screen up in a window
//!   of its own and wait for the answer. That is what a command line and an API
//!   client get: the same screens, one question at a time.

mod aim;
mod band;
mod bench;
mod board;
mod chief;
mod chrome;
mod crop;
mod demo;
mod den;
pub mod desk;
mod engine;
mod files;
#[cfg_attr(feature = "ui-lab", allow(dead_code))]
mod folder;
mod input;
mod knobs;
mod model;
#[cfg(feature = "ui-lab")]
pub(crate) mod lab;
mod player;
mod skin;
mod stage;
mod still;
mod surface;
mod toil;
mod trace;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;
#[cfg(not(feature = "ui-lab"))]
use std::time::Instant;
#[cfg(feature = "ui-lab")]
use lab::Instant;

use anyhow::Result;
use gpui::{
    div, point, prelude::*, size, AnyView, App, AppContext, Bounds, ClickEvent, Context, Entity,
    EventEmitter, ExternalPaths, FocusHandle, KeyDownEvent, QuitMode, Render, SharedString,
    TitlebarOptions, Window, WindowBounds, WindowOptions,
};

#[cfg(not(feature = "ui-lab"))]
use gpui::{Animation, AnimationExt};
use crate::bundle::Bundle;
use crate::settings::{Keep, Settings};
use crate::style::Params;
use crate::{cancel, cropedit, cue, sound, t, vr, Cli, Held};
use desk::Script;
pub use stage::{hits, BURST, TOP};
use engine::{Engine, Phase};
use files::Kind;
use demo::Mood;
use skin::{cmd, px, raw, Cmd, Mark, Skin, Tone, BAR, GAP, PAD, ROW};

// Preserve the original GPUI element ID. Only the lab adds a non-interactive
// absolute canvas to record the laid-out box and its current clip.
trait Measured {
    fn measured(self, id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div>;
}
impl Measured for gpui::Div {
    fn measured(self, id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
        let id = id.into();
        #[cfg(feature = "ui-lab")]
        let element = self.child(lab::marker(id.to_string()));
        #[cfg(not(feature = "ui-lab"))]
        let element = self;
        element.id(id)
    }
}

#[cfg(feature = "ui-lab")]
use lab::{copy, external, paste};

#[cfg(not(feature = "ui-lab"))]
fn copy(cx: &mut App, item: gpui::ClipboardItem) {
    cx.write_to_clipboard(item);
}
#[cfg(not(feature = "ui-lab"))]
fn paste(cx: &App) -> Option<gpui::ClipboardItem> {
    cx.read_from_clipboard()
}
#[cfg(not(feature = "ui-lab"))]
fn external(cx: &App, path: &std::path::Path, reveal: bool) {
    if reveal {
        cx.reveal_path(path);
    } else {
        cx.open_with_system(path);
    }
}

/// Is there a display to open a window on? Windows always has one; on Linux
/// one of these two says where it is, and a session over SSH has neither.
pub fn can_open() -> bool {
    cfg!(windows)
        || ["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()))
}

/// GPUI on this system's own windows.
fn application() -> gpui::Application {
    #[cfg(windows)]
    let p = std::rc::Rc::new(
        gpui_platform_windows::WindowsPlatform::new(false).expect("Windows has no window to give"),
    );
    #[cfg(not(windows))]
    let p = gpui_platform_linux::current_platform(false);
    gpui::Application::with_platform(p)
}

// --------------------------------------------------------------------------
// what every screen is
// --------------------------------------------------------------------------

/// A screen: its commands, and something that runs them. Keys and buttons both
/// go through `run`.
pub trait Screen: Render + Sized + 'static {
    const CMDS: &'static [Cmd];
    /// The scene lies behind it, and is seen where it leaves room.
    const OVER_SCENE: bool = false;
    fn focus(&self) -> &FocusHandle;
    fn dismiss_popup(&mut self) -> bool { false }
    fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>);
}

/// A click that runs a command.
fn act<S: Screen>(
    cx: &Context<S>,
    id: &'static str,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<S> {
    let screen = cx.weak_entity();
    move |_, window, cx| {
        let _ = screen.update(cx, |s, cx| s.run(id, window, cx));
    }
}

/// Finished drafts keep Cancel next to the confirmation, leaving room
/// for both the crop and backup notices above it.
fn draft_actions<S: Screen>(sk: &Skin, cx: &Context<S>, finished: bool, label: &'static str) -> gpui::Div {
    div().flex().flex_none().items_center().gap(px(GAP))
        .children(finished.then(|| sk.quiet("later", (skin::Icon::Back, t!("common.cancel")))
            .ml(px(-GAP)).on_click(act(cx, "later"))))
        .child(div().flex_1().min_w_0().child(sk.main("done", (skin::Icon::Check, label), Tone::Go)
            .on_click(act(cx, "done"))))
}

/// What a control does, and the key that does it as well.
fn hint<S: Screen>(id: &str, words: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let words = words.into();
    let key = S::CMDS.iter().find(|c| c.id == id).and_then(|c| c.keys.first()).map(|k| skin::printed(k));
    move |_, cx| cx.new(|_| Tip { words: words.clone(), key: key.clone() }).into()
}

/// A line that says what just happened, over the foot of the screen, and the
/// button that takes it back where there is a way.
fn snack(sk: &Skin, words: impl Into<SharedString>, undo: Option<gpui::Stateful<gpui::Div>>) -> gpui::Div {
    div().absolute().bottom(px(PAD)).left(px(PAD)).max_w(px(640.0)).min_h(px(BAR)).occlude()
        .flex().items_center().gap(px(PAD)).pl(px(PAD)).pr(px(if undo.is_some() { 6.0 } else { PAD }))
        .rounded(px(skin::ROUND)).bg(skin::sheen(sk.panel2, 0.05, 0.12)).border_1().border_color(sk.edge).shadow(skin::lifted())
        .child(sk.prose(words).text_color(sk.ink))
        .children(undo)
}

/// Cover the pictures of the videos, or show them again.
fn uncover(window: &mut Window) {
    player::cover(!player::covered());
    let mut s = Settings::load();
    s.covered = player::covered();
    s.save();
    window.refresh();
}

/// The switch for it, in the bar at the top of every window.
fn cover_sign(sk: &Skin) -> impl IntoElement + use<> {
    let on = player::covered();
    let words = if on { t!("root.uncover") } else { t!("root.cover") };
    let tip = move |_: &mut Window, cx: &mut App| -> AnyView { cx.new(|_| Tip { words: words.into(), key: Some("H".into()) }).into() };
    sk.tool("cover", if on { skin::Icon::Hidden } else { skin::Icon::Eye }).occlude().h_full().w(px(BAR))
        .when(on, |d| d.text_color(sk.warn))
        .on_click(|_, window, _| uncover(window))
        .tooltip(tip)
}

/// The first letter large, for the words this window shares with the console.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// A screen's body with its keys wired.
fn frame<S: Screen>(s: &S, sk: &Skin, cx: &mut Context<S>, body: impl IntoElement) -> impl IntoElement {
    div()
        .track_focus(s.focus())
        // the mouse never leaves the keys with a button: the space bar plays
        .capture_any_mouse_down(cx.listener(|s, _, window, cx| {
            let f = s.focus().clone();
            window.focus(&f, cx);
        }))
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
            // it is being typed into a line of text
            if window.default_prevented() {
                return;
            }
            if e.keystroke.key == "escape" && s.dismiss_popup() {
                window.focus(s.focus(), cx);
                cx.notify();
                return cx.stop_propagation();
            }
            if !s.focus().is_focused(window) {
                match e.keystroke.key.as_str() {
                    // these are the control's that has the ring
                    "enter" | "space" if !e.keystroke.modifiers.modified() => return,
                    "escape" => {
                        let f = s.focus().clone();
                        window.focus(&f, cx);
                        return cx.stop_propagation();
                    }
                    _ => {}
                }
            }
            // in every window there is, also those of the console
            if skin::find(ROOT, &skin::stroke(e)) == Some("cover") {
                if !e.is_held {
                    uncover(window);
                }
                return cx.stop_propagation();
            }
            if let Some(id) = skin::find(S::CMDS, &skin::stroke(e)) {
                // keys that change something wait for the finger to come up
                if e.is_held && matches!(id, "split" | "join" | "play" | "start" | "done" | "rest" | "next" | "onward" | "swap" | "back" | "stop" | "notvr") {
                    return cx.stop_propagation();
                }
                s.run(id, window, cx);
                cx.stop_propagation();
            }
        }))
        .size_full()
        .flex()
        .flex_col()
        .when(!S::OVER_SCENE, |d| d.bg(sk.bg))
        .text_color(sk.ink)
        .child(div().flex_1().min_h_0().w_full().child(body))
}

struct Tip {
    words: SharedString,
    key: Option<String>,
}

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "ui-lab")]
        lab::TOOLTIP.replace(Some(self.words.to_string()));
        let sk = Skin::now(window, cx);
        div().pt(px(14.0)).pl(px(8.0)).child(
            div().flex().items_start().gap(px(PAD)).rounded(px(skin::ROUND)).bg(sk.panel).max_w(px(420.0)).p(px(PAD)).border_1().border_color(sk.edge).shadow(skin::lifted())
                .child(sk.prose(self.words.clone()).min_w_0().text_color(sk.ink))
                .children(self.key.clone().map(|k| sk.cap(k))),
        )
    }
}

fn tip(words: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let words = words.into();
    move |_, cx| cx.new(|_| Tip { words: words.clone(), key: None }).into()
}

/// `1:02:03.456`, to as many places as asked for.
fn clock(ms: f64, places: usize) -> String {
    running_clock(ms, places, 0.0)
}

/// Give the playhead as many hour digits as the end of the video from the first frame.
fn running_clock(ms: f64, places: usize, end_ms: f64) -> String {
    let ms = ms.max(0.0).round() as u64;
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let hours = end_ms.round() as u64 / 3_600_000;
    let mut out = if h > 0 || hours > 0 {
        let width = hours.max(1).ilog10() as usize + 1;
        format!("{h:0width$}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    };
    if places > 0 {
        let frac = format!("{:03}", ms % 1000);
        out.push('.');
        out.push_str(&frac[..places.min(3)]);
    }
    out
}

/// Bytes, as coarsely as anybody wants to know them.
fn human(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", bytes as f64 / 1e6) }
}

/// A time nobody can know to the second: `under a minute`, `12 min`, `1 h 40 min`.
fn about(s: f64) -> String {
    let m = (s / 60.0).round() as u64;
    match m {
        _ if s < 55.0 => t!("time.soon").to_string(),
        0..=90 => t!("time.min", m = m.max(1)),
        // the longer it is, the less the minutes mean
        _ => t!("time.hours", h = (m + 2) / 5 * 5 / 60, m = (m + 2) / 5 * 5 % 60),
    }
}

/// The size to draw at: the one chosen, or the one that suits the display.
fn wanted_zoom(window: &Window, cx: &App) -> f32 {
    Settings::load().zoom.unwrap_or_else(|| {
        let lines = window.display(cx).map_or(1080.0, |d| f32::from(d.bounds().size.height));
        skin::natural_zoom(lines)
    })
}

fn options(title: &str, bounds: Bounds<gpui::Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // the frame is drawn in `chrome.rs`
        titlebar: Some(TitlebarOptions {
            title: Some(title.to_string().into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_decorations: Some(gpui::WindowDecorations::Client),
        window_min_size: Some(size(raw(960.0), raw(640.0))),
        app_id: Some("goblinscript".into()),
        ..Default::default()
    }
}

/// Where a new window goes: the last place it had if that is still on a
/// screen, and the middle of the main one otherwise.
fn place(cx: &App) -> Bounds<gpui::Pixels> {
    let main = cx.primary_display().map(|d| d.bounds());
    let last = Settings::load().window.map(|[x, y, w, h]| Bounds::new(point(raw(x), raw(y)), size(raw(w), raw(h))));
    if let Some(b) = last.filter(|b| cx.displays().iter().any(|d| d.bounds().contains(&b.center()))) {
        return b;
    }
    let room = main.map_or(size(raw(1440.0), raw(900.0)), |b| b.size);
    let z = skin::natural_zoom(f32::from(room.height));
    let want = size((room.width * 0.86).min(raw(1640.0 * z)), (room.height * 0.86).min(raw(1020.0 * z)));
    Bounds::centered(None, want, cx)
}

// --------------------------------------------------------------------------
// one screen at a time, for a console and for an API client
// --------------------------------------------------------------------------

#[cfg(not(feature = "ui-lab"))]
type Errand = Box<dyn FnOnce(&mut App) + Send>;

/// The thread the windows of a console run live on. GPUI's application is made
/// once a process and stays on the thread that made it, so it is started by the
/// first question and kept for the next.
#[cfg(not(feature = "ui-lab"))]
fn host() -> &'static Mutex<mpsc::Sender<Errand>> {
    static HOST: OnceLock<Mutex<mpsc::Sender<Errand>>> = OnceLock::new();
    HOST.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Errand>();
        std::thread::spawn(move || {
            application().with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
                skin::load_faces(cx);
                cx.spawn(async move |cx| loop {
                    while let Ok(errand) = rx.try_recv() {
                        cx.update(errand);
                    }
                    cx.background_executor().timer(Duration::from_millis(40)).await;
                })
                .detach();
            });
        });
        Mutex::new(tx)
    })
}

/// Put one screen up and wait until it says it is done, or is closed.
/// `result` reads the answer off it either way.
fn ask<V, E, R>(
    title: String,
    stoppable: bool,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + Send + 'static,
    done: impl Fn(&E) -> bool + Send + 'static,
    result: impl Fn(&mut V, &mut Window) -> R + Send + Sync + 'static,
) -> Result<R>
where
    V: Render + EventEmitter<E>,
    E: 'static,
    R: Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Result<R>>();
    let gone = Arc::new(AtomicBool::new(false));
    let (over, result) = (gone.clone(), Arc::new(result));
    #[cfg(not(feature = "ui-lab"))]
    let back = tx.clone();
    let mount = {
        let named = title.clone();
        move |window: &mut Window, cx: &mut App| {
            let zoom = wanted_zoom(window, cx);
            skin::set_zoom(zoom, window);
            let view = cx.new(|cx| build(window, cx));
            let (say, read) = (tx.clone(), result.clone());
            window
                .subscribe(&view, cx, move |view, e: &E, window, cx| {
                    if done(e) {
                        let _ = say.send(Ok(view.update(cx, |v, _| read(v, window))));
                        window.remove_window();
                    }
                })
                .detach();
            let held = view.clone();
            let shut = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = tx.send(Ok(held.update(cx, |v, _| result(v, window))));
            });
            let same = shut.clone();
            window.on_window_should_close(cx, move |window, cx| {
                same(window, cx);
                true
            });
            // whoever asked may have been stopped meanwhile
            window
                .spawn(cx, async move |cx| loop {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let over = over.load(Ordering::Relaxed);
                    let alive = cx.update(|window, _| {
                        if over {
                            window.remove_window();
                        }
                    });
                    if over || alive.is_err() {
                        return;
                    }
                })
                .detach();
            chrome::Shell {
                view: view.into(),
                title: named.into(),
                zoom,
                close: std::rc::Rc::new(move |window, cx| {
                    shut(window, cx);
                    window.remove_window();
                }),
            }
        }
    };
    #[cfg(feature = "ui-lab")]
    lab::post_shell(Box::new(mount))?;
    #[cfg(not(feature = "ui-lab"))]
    let errand: Errand = Box::new(move |cx| {
        let opened = cx.open_window(options(&title, place(cx)), move |window, cx| {
            let shell = mount(window, cx);
            cx.new(|_| shell)
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(e) => {
                let _ = back.send(Err(e.context("the window could not be opened")));
            }
        })
        .detach();
    });
    #[cfg(not(feature = "ui-lab"))]
    let _ = host().lock().unwrap().send(errand);
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Disconnected) => anyhow::bail!("the window went away"),
            Err(mpsc::RecvTimeoutError::Timeout) if stoppable => {
                if let Err(e) = cancel::check() {
                    gone.store(true, Ordering::Relaxed);
                    return Err(e);
                }
            }
            Err(_) => {}
        }
    }
}

/// The crop check for one video. Closing the window accepts the rects as they
/// stand, drawn or not.
pub fn crop(a: cropedit::Ask) -> Result<cropedit::Answer> {
    ask(
        format!("GoblinScript - {}", a.name),
        true,
        move |window, cx| crop::Crop::new(a, window, cx),
        |_: &crop::Cropped| true,
        |v: &mut crop::Crop, window| {
            v.leave(window);
            v.answer()
        },
    )
}

/// Aim every clip. One that was never touched comes back the way it went in.
pub fn aim(clips: Vec<vr::Clip>, fps: f64) -> Result<Vec<vr::Clip>> {
    ask(
        "GoblinScript".to_string(),
        true,
        move |window, cx| aim::AimView::new(clips, fps, window, cx),
        |e| !matches!(e, aim::Aimed::One(_)),
        |v: &mut aim::AimView, window| {
            v.leave(window);
            v.clips.clone()
        },
    )
}

/// Review a batch. What comes back is each script's accepted style and model.
pub fn review(held: &[Held], b: &Bundle, params: &Params) -> Result<Vec<(Params, String)>> {
    let scripts = held.iter().map(|h| Arc::new(Script::of(h, params, None))).collect();
    show(scripts, b)
}

/// The bench on one draft, telling `moved` about every style it settles on.
pub fn bench(held: &Held, b: &Bundle, params: &Params, moved: Arc<dyn Fn(&Params) + Send + Sync>) -> Result<()> {
    show(vec![Arc::new(Script::of(held, params, Some(moved)))], b).map(|_| ())
}

fn show(scripts: Vec<Arc<Script>>, b: &Bundle) -> Result<Vec<(Params, String)>> {
    #[cfg(not(feature = "ui-lab"))]
    let b = Arc::new(b.select(&b.manifest.pack)?);
    #[cfg(feature = "ui-lab")]
    let b = {
        anyhow::ensure!(b.manifest.pack == "Atlas", "unexpected lab pack");
        Arc::new(Bundle::lab())
    };
    ask(
        "GoblinScript".to_string(),
        false,
        move |window, cx| bench::Bench::new(scripts, 0, b, window, cx),
        |_: &bench::Leave| true,
        |v: &mut bench::Bench, window| {
            v.leave(window);
            v.accepted()
        },
    )
}

// --------------------------------------------------------------------------
// the app
// --------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Den,
    Board,
    Bench,
    Crop(u64),
    Aim(u64),
}

struct Root {
    focus: FocusHandle,
    engine: Engine,
    place: Place,
    den: Entity<den::Den>,
    board: Entity<board::Board>,
    bench: Option<Entity<bench::Bench>>,
    /// The jobs the bench holds, in its own order.
    on_bench: Vec<u64>,
    /// Where to return after rebuilding the tracks of a saved script.
    opening: Option<(u64, Place)>,
    /// The video whose crop somebody wants to change and waits for in the queue.
    wanted: Option<u64>,
    crop: Option<Entity<crop::Crop>>,
    aim: Option<Entity<aim::AimView>>,
    help: bool,
    /// The settings are open.
    menu: bool,
    /// What the working files take is up.
    files: Option<Files>,
    /// The count of them that was last drawn.
    counted: u64,
    /// The title and the artist of the track that is heard.
    track: Option<(&'static str, &'static str)>,
    leaving: bool,
    news: u64,
    /// How many questions there were when somebody was last told.
    asked: usize,
    /// How many had been drafted and had failed.
    ends: Option<(usize, usize)>,
    /// The time left, as the bar at the top says it.
    left: Option<String>,
    quiet: Option<sound::MusicPause>,
    /// The command line asked for less sound than the settings: what is heard
    /// because of that, and whether they say silent and music.
    hushed: Option<(sound::Audio, bool, bool)>,
    toast: Option<(SharedString, Instant)>,
    title: String,
    /// The size asked for, once it has been looked up.
    zoom: Option<f32>,
    /// The splash: since when it is up, and whether it plays yet, which it does
    /// from the first moment somebody has the window in front.
    splash: Option<(Instant, bool)>,
    /// Releases the CUDA probe when the opening animation is done or skipped.
    probe: Option<mpsc::Sender<()>>,
    /// There is to be music when it is over: it has a fanfare of its own.
    record: bool,
    /// Since when the lists are on their way up after it.
    landing: Option<Instant>,
}

/// What was done with the working files while they are looked at.
#[derive(Default)]
struct Files {
    /// The videos of this kind are listed.
    open: Option<Kind>,
    /// Asked once whether these are to go: all of a kind, or one video of it.
    sure: Option<(Kind, Option<String>)>,
    /// They are being deleted.
    going: bool,
    /// How many of them could not be.
    stuck: usize,
}

/// How long the splash has the window to itself, and how long the lists then
/// take to come up.
const SPLASH: Duration = Duration::from_millis(2100);
const LANDS: Duration = Duration::from_millis(350);

/// Whether the app starts with the splash. Not for whoever has something to do:
/// it was started with videos (`busy`), or a batch goes on (`queued`).
fn splashes(set: &Settings, busy: bool, queued: bool, still: bool) -> bool {
    set.animate_3d && set.opening && !busy && !queued && !still
}

const ROOT: &[Cmd] = &[
    cmd("den", &["f2"], "root.den"),
    cmd("board", &["f3"], "root.board"),
    cmd("bench", &["f4"], "root.bench"),
    cmd("cycle", &["ctrl-tab"], "cmd.cycle"),
    cmd("menu", &["ctrl-,"], "root.settings"),
    cmd("larger", &["ctrl-=", "ctrl-+"], "cmd.larger"),
    cmd("smaller", &["ctrl--"], "cmd.smaller"),
    cmd("natural", &["ctrl-0"], "cmd.natural"),
    cmd("cover", &["h"], "root.key.cover"),
    cmd("help", &["f1", "?"], "root.help"),
    cmd("quit", &["ctrl-q"], "cmd.quit"),
];

fn window_preferences(cli: &Cli, params: Params) -> (Settings, Params, bool) {
    let set = Settings::load();
    player::cover(set.covered);
    sound::set_audience(true);
    // what the command line said about style wins over what was used last
    let params = match set.last_params {
        Some(p) if params == Params::default() => p,
        _ => params,
    };
    sound::set_muted(cli.mute || set.muted);
    sound::set_volume(cli.volume.or(set.volume).unwrap_or(sound::Volume::Normal));
    let music = !cli.quiet && set.music && !sound::muted();
    (set, params, music)
}

/// The app: open the window and stay until it is closed.
pub fn run(cli: Cli, cache_root: PathBuf, params: Params) -> Result<()> {
    let (set, params, music) = window_preferences(&cli, params);
    let dropped = cli.videos.clone();
    let (engine, probe) = Engine::start(cli.clone(), cache_root, params, set.favorite_model.clone());
    let (keep, failed) = (engine.clone(), Arc::new(Mutex::new(None)));
    let note = failed.clone();
    application().with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        skin::load_faces(cx);
        let b = place(cx);
        let opened = cx.open_window(options("GoblinScript", b), move |window, cx| {
            cx.new(|cx| Root::new(engine, &cli, dropped, music, probe, window, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(e) => {
                *note.lock().unwrap() = Some(e);
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    // a stage in flight leaves its files the way the next session expects them
    keep.close();
    let t = Instant::now();
    while keep.summary().working > 0 && t.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(50));
    }
    keep.close();
    keep.clean_up();
    let failed = failed.lock().unwrap().take();
    match failed {
        Some(e) => Err(e.context("the window could not be opened -- `goblinscript <VIDEO>` works without one")),
        None => Ok(()),
    }
}

impl Root {
    fn new(engine: Engine, cli: &Cli, dropped: Vec<PathBuf>, music: bool, probe: Option<mpsc::Sender<()>>, window: &mut Window, cx: &mut Context<Self>) -> Root {
        let den = cx.new(|cx| den::Den::new(engine.clone(), cli, window, cx));
        let board = cx.new(|cx| board::Board::new(engine.clone(), window, cx));
        cx.subscribe_in(&den, window, |r: &mut Root, _, _: &den::Started, window, cx| {
            r.board.update(cx, |b, _| b.go_to_work());
            r.go(Place::Board, window, cx)
        })
        .detach();
        cx.subscribe_in(&den, window, |r: &mut Root, _, _: &den::Files, window, cx| r.command("files", window, cx)).detach();
        cx.subscribe_in(&board, window, |r: &mut Root, _, e: &board::Open, window, cx| match e {
            board::Open::Den => r.go(Place::Den, window, cx),
            board::Open::Bench(id) => r.open_bench(*id, window, cx),
            board::Open::Aim(id) => r.open_aim(*id, window, cx),
            board::Open::Crop(id) => r.open_crop(*id, window, cx),
            board::Open::Recrop(id) => r.open_recrop(*id, window, cx),
            board::Open::Free(id) => r.free(*id, window, cx),
            board::Open::Files => r.command("files", window, cx),
        })
        .detach();
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            me.update(cx, |r, cx| r.may_close(window, cx)).unwrap_or(true)
        });
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            if this.update_in(cx, |r, window, cx| r.poll(window, cx)).is_err() {
                return;
            }
        })
        .detach();
        if !dropped.is_empty() {
            den.update(cx, |d, cx| d.take_in(&dropped, cx));
        }
        // a batch left behind is the first thing to see again
        let place = if !dropped.is_empty() || engine.jobs().is_empty() { Place::Den } else { Place::Board };
        let settings = Settings::load();
        stage::animate(settings.animate_3d, window);
        let splash = splashes(&settings, !dropped.is_empty(), !engine.jobs().is_empty(), cx.reduce_motion());
        if splash {
            stage::alone(true);
        } else if music {
            sound::set_music(true);
        }
        let mut r = Root {
            focus: cx.focus_handle(),
            news: engine.news(),
            asked: 0,
            ends: None,
            left: None,
            engine,
            place,
            den,
            board,
            bench: None,
            on_bench: Vec::new(),
            opening: None,
            wanted: None,
            crop: None,
            aim: None,
            help: false,
            menu: false,
            files: None,
            counted: 0,
            track: None,
            leaving: false,
            quiet: None,
            hushed: (cli.mute || cli.quiet).then(|| {
                let s = Settings::load();
                (sound::audio_mode(), s.muted, s.music)
            }),
            toast: None,
            title: String::new(),
            zoom: None,
            splash: splash.then(|| (Instant::now(), false)),
            probe,
            record: splash && music,
            landing: None,
        };
        if !splash {
            r.start_probe();
        }
        r.go(place, window, cx);
        r
    }

    fn start_probe(&mut self) {
        if let Some(probe) = self.probe.take() {
            let _ = probe.send(());
        }
    }

    /// Someone wants to get to work, even if the camera is still moving.
    fn land(&mut self, cx: &mut Context<Self>) {
        self.start_probe();
        self.end_splash(cx);
    }

    fn end_splash(&mut self, cx: &mut Context<Self>) {
        if let Some((since, _)) = self.splash.take() {
            stage::alone(false);
            if since.elapsed() < SPLASH {
                cue::cut_fanfare();
            }
            if std::mem::take(&mut self.record) {
                sound::set_music(true);
            }
            self.landing = Some(Instant::now());
            cx.notify();
        }
    }

    fn say(&mut self, s: impl Into<SharedString>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    /// Carry the style across launches and the model within this session.
    fn carry_on(&self, b: &Entity<bench::Bench>, cx: &mut Context<Self>) {
        let b = b.read(cx);
        if let Some((p, m)) = b.accepted().into_iter().nth(b.idx()) {
            self.engine.set_params(p);
            self.den.update(cx, |d, _| d.model = m);
            let mut s = Settings::load();
            s.last_params = Some(p);
            s.save();
        }
    }

    fn focus_place(&self, window: &mut Window, cx: &mut Context<Self>) {
        let f = match self.place {
            Place::Den => self.den.read(cx).focus().clone(),
            Place::Board => self.board.read(cx).focus().clone(),
            Place::Bench => self.bench.as_ref().map_or(self.focus.clone(), |b| b.read(cx).focus().clone()),
            Place::Crop(_) => self.crop.as_ref().map_or(self.focus.clone(), |b| b.read(cx).focus().clone()),
            Place::Aim(_) => self.aim.as_ref().map_or(self.focus.clone(), |b| b.read(cx).focus().clone()),
        };
        window.focus(&f, cx);
    }

    fn go(&mut self, to: Place, window: &mut Window, cx: &mut Context<Self>) {
        if to != Place::Bench {
            // the bench keeps its place but not its breath: nothing plays on
            // behind another screen
            if let Some(b) = self.bench.clone() {
                b.update(cx, |b, _| b.put_down());
                self.carry_on(&b, cx);
                self.engine.touch();
            }
        }
        self.place = to;
        self.engine.looking_at(match to {
            Place::Crop(id) | Place::Aim(id) => Some(id),
            _ => None,
        });
        (self.help, self.menu, self.files) = (false, false, None);
        // a script may have been rewritten since its line was last drawn
        self.board.update(cx, |b, cx| {
            b.traces.clear();
            cx.notify();
        });
        self.den.update(cx, |d, cx| {
            d.traces.clear();
            cx.notify();
        });
        // a video being judged has a sound of its own
        let judging = matches!(to, Place::Bench | Place::Crop(_));
        match (judging, self.quiet.is_some()) {
            (true, false) => self.quiet = Some(sound::pause_music()),
            (false, true) => self.quiet = None,
            _ => {}
        }
        self.focus_place(window, cx);
        cx.notify();
    }

    fn open_bench(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bundle) = self.engine.bundle() else {
            return self.say(t!("den.says.waking"));
        };
        let Some(j) = self.engine.job(id) else { return };
        // never wait for the lock here: a draft being read by the other models
        // is in hand, just busy
        let gone = j.script.held.try_lock().is_ok_and(|h| h.is_none());
        if gone {
            self.engine.reopen(id);
            self.opening = Some((id, Place::Bench));
            self.toast = None;
            return cx.notify();
        }
        // every script that is ready lies on the bench together, so the next
        // one is a key away
        let ready: Vec<_> = self
            .engine
            .jobs()
            .into_iter()
            .filter(|j| j.phase() == Phase::Ready)
            .filter(|j| j.id == id || !j.script.held.try_lock().is_ok_and(|h| h.is_none()))
            .collect();
        let idx = ready.iter().position(|j| j.id == id).unwrap_or(0);
        // whatever was said on the way here is over
        self.toast = None;
        if let Some(b) = self.bench.take() {
            b.update(cx, |b, _| b.leave(window));
        }
        self.on_bench = ready.iter().map(|j| j.id).collect();
        let scripts = ready.iter().map(|j| j.script.clone()).collect();
        let b = cx.new(|cx| bench::Bench::new(scripts, idx, bundle, window, cx));
        cx.subscribe_in(&b, window, |r: &mut Root, _, _: &bench::Leave, window, cx| {
            r.go(Place::Board, window, cx)
        })
        .detach();
        self.bench = Some(b);
        self.go(Place::Bench, window, cx);
    }

    fn open_aim(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.engine.job(id) else { return };
        let finished = j.phase() == Phase::Ready;
        // Any other answer is changed as a copy, which Cancel throws away.
        let again = j.phase() != Phase::NeedsAim;
        // A pending save recalled from the queue needs the original tracks.
        // Ordinary re-aims, including marker-only changes, can open immediately.
        if finished && j.script.desk.lock().unwrap().pending
            && j.script.held.try_lock().is_ok_and(|held| held.is_none())
        {
            self.engine.reopen(id);
            self.opening = Some((id, Place::Aim(id)));
            return cx.notify();
        }
        let clip = if again {
            self.engine.view_of(&j)
        } else {
            j.st.lock().unwrap().aim.clone()
        };
        let Some(clip) = clip else { return };
        let v = cx.new(|cx| aim::AimView::new(vec![clip], self.engine.fps(), window, cx));
        v.update(cx, |v, _| {
            if again {
                v.again = Some(v.clips[0].cfg.clone());
                v.fresh = self.engine.manual_crop(&j);
                v.backup = self.engine.edited(&j);
            }
        });
        cx.subscribe_in(&v, window, move |r: &mut Root, v, e: &aim::Aimed, window, cx| match e {
            aim::Aimed::One(c) => {
                if !again { r.engine.aimed(id, (**c).clone()); }
            }
            other if again => {
                if matches!(other, aim::Aimed::All) {
                    match r.engine.reaim(&j, &v.read(cx).clips[0]) {
                        Ok(true) => r.close_old_bench(id, window, cx),
                        Ok(false) => {}
                        Err(e) => {
                            r.say(format!("{e:#}"));
                            return cx.notify();
                        }
                    }
                }
                v.update(cx, |v, _| v.leave(window));
                r.aim = None;
                r.go(Place::Board, window, cx);
            }
            other => {
                // what was aimed so far is kept, answered or not
                if matches!(other, aim::Aimed::Later) {
                    if let (Some(j), Some(c)) = (r.engine.job(id), v.read(cx).clips.first()) {
                        j.st.lock().unwrap().aim = Some(c.clone());
                    }
                }
                v.update(cx, |v, _| v.leave(window));
                r.aim = None;
                r.after(matches!(other, aim::Aimed::All), window, cx);
            }
        })
        .detach();
        self.aim = Some(v);
        self.go(Place::Aim(id), window, cx);
    }

    fn close_old_bench(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = self.bench.take_if(|_| self.on_bench.contains(&id)) {
            b.update(cx, |b, _| b.leave(window));
        }
    }

    fn open_crop(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.engine.job(id).and_then(|j| j.st.lock().unwrap().crop.clone()) else { return };
        let v = cx.new(|cx| crop::Crop::new(ask, window, cx));
        let others = self.engine.crops_ahead(id);
        let engine = self.engine.clone();
        v.update(cx, |v, _| {
            v.others = others;
            v.checkpoint = Some(Box::new(move |plan| engine.put_off(id, plan)));
        });
        cx.subscribe_in(&v, window, move |r: &mut Root, v, e: &crop::Cropped, window, cx| {
            let answer = v.read(cx).answer();
            v.update(cx, |v, _| v.leave(window));
            r.crop = None;
            let done = !matches!(e, crop::Cropped::Later);
            if matches!(e, crop::Cropped::Rest) {
                r.engine.trust(Some(id));
            }
            if done {
                if let Err(e) = r.engine.cropped(id, answer) {
                    r.say(format!("{e:#}"));
                }
            } else if let cropedit::Answer::Edited(p) = answer {
                r.engine.put_off(id, p);
            }
            r.after(done, window, cx);
        })
        .detach();
        self.crop = Some(v);
        self.go(Place::Crop(id), window, cx);
    }

    /// The crop a finished script was made with, to be drawn again. Left alone,
    /// the script stays what it is. One without a script of this queue is drafted
    /// as far as its crop, and that comes up for whoever waits for it.
    fn open_recrop(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.engine.job(id) else { return };
        if j.phase() != Phase::Ready {
            self.engine.check_crop(id);
            self.wanted = Some(id);
            return cx.notify();
        }
        if j.script.held.try_lock().is_ok_and(|h| h.is_none()) {
            self.engine.reopen(id);
            (self.opening, self.toast) = (Some((id, Place::Crop(id))), None);
            return cx.notify();
        }
        let Some(ask) = self.engine.crop_of(id) else {
            self.say(t!("board.nocrop"));
            return cx.notify();
        };
        let was = ask.clone();
        let v = cx.new(|cx| crop::Crop::new(ask, window, cx));
        v.update(cx, |v, _| {
            v.again = true;
            v.backup = self.engine.edited(&j);
        });
        cx.subscribe_in(&v, window, move |r: &mut Root, v, e: &crop::Cropped, window, cx| {
            let (answer, changed) = (v.read(cx).answer(), v.read(cx).changed());
            if let (crop::Cropped::Done, cropedit::Answer::Edited(p), true) = (e, answer, changed) {
                let redraft = v.read(cx).redraft();
                if let Err(e) = r.engine.recrop(id, &was, &p, redraft) {
                    r.say(format!("{e:#}"));
                    return cx.notify();
                }
                if redraft { r.close_old_bench(id, window, cx); }
            }
            v.update(cx, |v, _| v.leave(window));
            r.crop = None;
            r.go(Place::Board, window, cx);
        })
        .detach();
        self.crop = Some(v);
        self.go(Place::Crop(id), window, cx);
    }

    /// One question answered: straight on to the next, if there is one.
    fn after(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.engine.jobs().into_iter().find(|j| j.phase().needs_you()).filter(|_| on);
        match next.map(|j| (j.id, j.phase())) {
            Some((id, Phase::NeedsAim)) => self.open_aim(id, window, cx),
            Some((id, Phase::NeedsCrop)) => self.open_crop(id, window, cx),
            _ => self.go(Place::Board, window, cx),
        }
    }

    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.landing.is_some_and(|t| t.elapsed() > LANDS) {
            self.landing = None;
            cx.notify();
        }
        // it makes way for what is more important
        if self.engine.sick().is_some() || self.splash.is_some_and(|(t, on)| !on && t.elapsed() > SPLASH * 2) {
            self.land(cx);
        } else if self.splash.is_some_and(|(t, on)| on && t.elapsed() > SPLASH) {
            self.end_splash(cx);
        }
        if self.probe.is_some() && self.splash.is_none() && self.landing.is_none() && !stage::opening() {
            self.start_probe();
        }
        if self.toast.as_ref().is_some_and(|t| t.1.elapsed() > Duration::from_secs(6)) {
            self.toast = None;
            cx.notify();
        }
        let track = sound::playing();
        if std::mem::replace(&mut self.track, track) != track {
            cx.notify();
        }
        let counted = self.engine.counted();
        if std::mem::replace(&mut self.counted, counted) != counted && (self.menu || self.files.is_some()) {
            cx.notify();
        }
        // finished while the question was up: there is nothing left to stop
        let s = self.engine.summary();
        if self.leaving && s.working + s.waiting == 0 {
            self.leaving = false;
            cx.notify();
        }
        if let Some((id, destination)) = self.opening {
            match self.engine.job(id).map(|j| (j.phase(), j.script.held.try_lock().is_ok_and(|h| h.is_none()))) {
                Some((Phase::Ready, false)) => {
                    self.opening = None;
                    match destination {
                        Place::Aim(_) => self.open_aim(id, window, cx),
                        Place::Crop(_) => self.open_recrop(id, window, cx),
                        _ => self.open_bench(id, window, cx),
                    }
                }
                Some((Phase::Waiting | Phase::Working | Phase::Ready, _)) => {}
                _ => {
                    self.opening = None;
                    cx.notify();
                }
            }
        }
        if let Some(id) = self.wanted {
            match self.engine.job(id).map(|j| j.phase()) {
                Some(Phase::Checking | Phase::Waiting | Phase::Working) if self.place == Place::Board => {}
                p => {
                    self.wanted = None;
                    if p == Some(Phase::NeedsCrop) && self.place == Place::Board {
                        self.open_crop(id, window, cx);
                    }
                }
            }
        }
        // what is drafted meanwhile joins the others in the editor
        if let Some(b) = &self.bench {
            for j in self.engine.jobs() {
                let new = j.phase() == Phase::Ready && !self.on_bench.contains(&j.id);
                if new && j.script.held.try_lock().is_ok_and(|h| h.is_some()) {
                    self.on_bench.push(j.id);
                    b.update(cx, |b, cx| {
                        b.add(j.script.clone());
                        cx.notify();
                    });
                }
            }
        }
        if let (Place::Crop(id), Some(v)) = (self.place, &self.crop) {
            // one that is finished stands alone
            let n = if self.engine.job(id).is_some_and(|j| j.phase() == Phase::NeedsCrop) { self.engine.crops_ahead(id) } else { 0 };
            v.update(cx, |v, cx| {
                if std::mem::replace(&mut v.others, n) != n {
                    cx.notify();
                }
            });
        }
        if self.place == Place::Bench {
            if let Some(b) = &self.bench {
                let id = self.on_bench.get(b.read(cx).idx()).copied();
                if let Some(j) = id.and_then(|id| self.engine.job(id)) {
                    let mut st = j.st.lock().unwrap();
                    if !std::mem::replace(&mut st.seen, true) {
                        drop(st);
                        self.engine.touch();
                    }
                }
            }
        }
        let s = self.engine.summary();
        let (fetched, order) = (self.den.read(cx).fetched(), self.engine.order());
        let far = match fetched {
            Some(far) if order.is_none() && s.checking == 0 => far,
            _ if s.going() + s.needs_you > 0 => s.far,
            _ => 1.0,
        };
        let order = order.or_else(|| {
            let stage = fetched.filter(|_| s.checking == 0).map(|far| (toil::FETCH.to_string(), far));
            (stage.is_some() || s.checking > 0).then(|| stage::Order { stage, ..Default::default() })
        });
        let ends = (s.ready, s.failed);
        let ended = self.ends.replace(ends).and_then(|was| match () {
            _ if ends.0 > was.0 => Some(true),
            _ if ends.1 > was.1 => Some(false),
            _ => None,
        });
        // the one who asks for an answer has time for it
        let asks = s.needs_you > 0 && order.is_none();
        if stage::work(order, far) | stage::tell(asks, ended) {
            cx.notify();
        }
        let title = if s.needs_you > 0 {
            t!("root.title.needs", n = s.needs_you)
        } else if s.working + s.waiting > 0 {
            t!("root.title.working", n = s.through, of = s.of)
        } else {
            "GoblinScript".to_string()
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
            cx.notify();
        }
        let left = self.engine.left_s().filter(|_| s.going() > 0 && !self.engine.held()).map(about);
        if left != self.left {
            self.left = left;
            cx.notify();
        }
        // somebody is told once that there are questions, not once for each
        let asked = std::mem::replace(&mut self.asked, s.needs_you);
        let news = self.engine.news();
        if news != self.news {
            self.news = news;
            cx.notify();
            // somebody who is here can see it
            if !cfg!(feature = "ui-lab") && !window.is_window_active() && ((s.needs_you > 0 && asked == 0) || s.going() + s.needs_you == 0) {
                let words = if s.needs_you > 0 {
                    t!("board.says.needs", n = s.needs_you)
                } else if s.failed > 0 {
                    t!("root.note.failed", n = s.ready, k = s.failed)
                } else {
                    t!("board.says.ready", n = s.unseen)
                };
                cx.show_system_notification(gpui::SystemNotification {
                    tag: "board".into(),
                    title: "GoblinScript".into(),
                    body: words.into(),
                    actions: Vec::new(),
                });
            }
        }
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.engine.summary().working > 0 && !self.leaving {
            self.land(cx);
            self.leaving = true;
            window.focus(&self.focus, cx);
            cx.notify();
            return false;
        }
        self.bow_out(window, cx);
        true
    }

    /// Put everything down where the next session finds it.
    fn bow_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut set = Settings::load();
        if let Some(b) = self.bench.take() {
            b.update(cx, |b, _| b.leave(window));
            self.carry_on(&b, cx);
            set = Settings::load();
        }
        let b = window.window_bounds().get_bounds();
        set.pace = self.engine.pace().unwrap_or(0.0);
        set.window = Some([b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from));
        // the pause is this window's, not a wish for silence
        self.quiet = None;
        self.remember(&mut set);
        set.music |= self.record;
        set.save();
        self.den.update(cx, |d, _| d.hang_up());
        self.engine.close();
    }

    fn command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.land(cx);
        cx.notify();
        match id {
            "help" => {
                (self.help, self.menu) = (!self.help, false);
                self.files = None;
                if self.help { window.focus(&self.focus, cx) } else { self.focus_place(window, cx) }
            }
            "menu" => {
                (self.menu, self.help) = (!self.menu, false);
                self.files = None;
                if self.menu { window.focus(&self.focus, cx) } else { self.focus_place(window, cx) }
            }
            "files" => {
                self.files = if self.files.is_some() { None } else { Some(Files::default()) };
                if self.files.is_none() {
                    // a limit counts from when it is settled on, not from when
                    // the choice went past it
                    let e = self.engine.clone();
                    std::thread::spawn(move || e.trim());
                }
                (self.menu, self.help) = (false, false);
                if self.files.is_some() { window.focus(&self.focus, cx) } else { self.focus_place(window, cx) }
            }
            "den" => self.go(Place::Den, window, cx),
            "board" => self.go(Place::Board, window, cx),
            "bench" => {
                if self.bench.is_some() {
                    self.go(Place::Bench, window, cx);
                } else if let Some(j) = self.engine.jobs().iter().find(|j| j.phase() == Phase::Ready) {
                    self.open_bench(j.id, window, cx);
                } else {
                    self.say(t!("root.nobench"));
                }
            }
            "cycle" => match self.place {
                Place::Den => self.command("board", window, cx),
                Place::Board if self.engine.summary().ready > 0 => self.command("bench", window, cx),
                _ => self.command("den", window, cx),
            },
            "larger" | "smaller" | "natural" => {
                let now = wanted_zoom(window, cx);
                self.resize(
                    match id {
                        "larger" => skin::ZOOMS.iter().copied().find(|z| *z > now + 0.01).or(Some(now)),
                        "smaller" => skin::ZOOMS.iter().rev().copied().find(|z| *z < now - 0.01).or(Some(now)),
                        _ => None,
                    },
                    window,
                );
                let z = wanted_zoom(window, cx);
                self.say(format!("{} ×{z}", crate::lang::t("root.zoom")));
            }
            "cover" => uncover(window),
            "quit" if self.may_close(window, cx) => window.remove_window(),
            _ => {}
        }
    }

    /// Change what is heard. A pause for the video is not the answer being
    /// changed, so it is lifted first and taken again.
    fn retune<T>(&mut self, how: impl FnOnce() -> T) -> T {
        let judging = self.quiet.take().is_some();
        let out = how();
        self.keep_look();
        self.quiet = judging.then(sound::pause_music);
        out
    }

    fn resize(&mut self, to: Option<f32>, window: &mut Window) {
        let mut s = Settings::load();
        s.zoom = to;
        s.save();
        self.zoom = None;
        window.refresh();
    }

    /// Everything about the app that is not about a video.
    fn menu_card(&self, sk: &Skin, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // one width for every row; six sizes share it on whole units
        const WIDE: f32 = 292.0;
        let row = |icon: Option<skin::Icon>, words: &'static str, what: gpui::AnyElement| {
            div().flex().items_center().gap(px(GAP))
                .child(div().w(px(skin::NAME + 24.0)).flex_none().flex().items_center().gap(px(GAP)).text_color(sk.ink_soft)
                    .children(icon.map(|i| sk.icon(i)))
                    .child(sk.label(words)))
                .child(what)
        };
        let tongues = crate::lang::available();
        let tongue = sk.choice(
            "lang",
            Some(WIDE),
            tongues.iter().map(|c| (c.code.clone(), SharedString::from(c.name.clone()))),
            tongues.iter().position(|c| c.code == crate::lang::active()),
            cx,
            |r: &mut Root, code, _, _| {
                crate::lang::set(&code);
                r.keep_look();
            },
        );
        let heard_as = [
            (sound::Audio::Full, t!("root.sound.music")),
            (sound::Audio::Cues, t!("root.sound.chimes")),
            (sound::Audio::Silent, t!("root.sound.silent")),
        ];
        let heard = sk.choice(
            "audio",
            Some(WIDE),
            heard_as.map(|(a, s)| (a, s.into())),
            heard_as.iter().position(|a| a.0 == sound::audio_mode()),
            cx,
            |r: &mut Root, a, _, _| {
                r.retune(|| sound::set_audio(a));
                cue::play(cue::Cue::Sample);
            },
        );
        let volume = sk.choice(
            "volume",
            Some(WIDE),
            sound::Volume::ALL.map(|v| (v, capital(v.label()).into())),
            sound::Volume::ALL.iter().position(|v| v.label() == sound::volume().label()),
            cx,
            |r: &mut Root, v, _, _| {
                sound::set_volume(v);
                r.keep_look();
                cue::play(cue::Cue::Sample);
            },
        );
        let chosen = Settings::load().zoom;
        let sizes = std::iter::once((None, SharedString::from(t!("root.zoom.auto"))))
            .chain(skin::ZOOMS.iter().take(5).map(|z| (Some(*z), format!("{:.0}%", z * 100.0).into())));
        let at = match chosen {
            None => Some(0),
            Some(z) => skin::ZOOMS.iter().take(5).position(|k| (k - z).abs() < 0.01).map(|i| i + 1),
        };
        let zoom = sk.choice("zoom", Some(WIDE), sizes, at, cx, |r: &mut Root, z, window, _| r.resize(z, window));
        let switches = || [(true, t!("common.on")), (false, t!("common.off"))].map(|(on, s)| (on, capital(s).into()));
        let opening = sk.choice(
            "opening",
            Some(WIDE),
            switches(),
            Some(usize::from(!Settings::load().opening)),
            cx,
            |_: &mut Root, on, _, _| {
                let mut s = Settings::load();
                s.opening = on;
                s.save();
            },
        );
        let animation = sk.choice("animation", Some(WIDE), switches(), Some(usize::from(!stage::animated())), cx,
            |_: &mut Root, on, window, _| {
                stage::animate(on, window);
                let mut s = Settings::load();
                s.animate_3d = on;
                s.save();
            });
        let files = sk.button("files", t!("root.files.see", size = human(self.engine.census().total())), Tone::Plain).w(px(WIDE)).justify_center()
            .on_click(cx.listener(|r, _, window, cx| r.command("files", window, cx)));
        div().measured("behind").absolute().inset_0().occlude()
            .on_click(cx.listener(|r, _, window, cx| {
                r.menu = false;
                r.focus_place(window, cx);
                cx.notify();
            }))
            .child(
                div().measured("menu").absolute().top(px(4.0))
                    // under the button that opened it
                    .right(if chrome::ours(window) { chrome::controls_width(sk, window) } else { raw(0.0) })
                    .occlude()
                    .rounded(px(skin::ROUND)).bg(skin::sheen(sk.panel, 0.05, 0.12)).border_1().border_color(sk.edge).shadow(skin::lifted()).p(px(PAD)).flex().flex_col().gap(px(GAP))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(row(Some(skin::Icon::Globe), t!("root.language"), tongue.into_any_element()))
                    .child(row(Some(skin::Icon::Music), t!("root.sound"), heard.into_any_element()))
                    .child(row(Some(skin::Icon::Loud), t!("root.volume"), volume.into_any_element()))
                    .children((sound::audio_mode() == sound::Audio::Full).then(|| {
                        let next = sk.button("track", (skin::Icon::Next, t!("root.track")), Tone::Plain).w(px(WIDE)).justify_center();
                        row(None, "", next.on_click(|_, _, _| sound::next_track()).into_any_element())
                    }))
                    .child(row(Some(skin::Icon::Size), t!("root.zoom"), zoom.into_any_element()))
                    .child(row(Some(skin::Icon::Screen), t!("root.opening"), opening.into_any_element()))
                    .child(row(Some(skin::Icon::Ride), t!("root.animation"), animation.into_any_element()))
                    .child(row(Some(skin::Icon::Disk), t!("root.files"), files.into_any_element()))
                    .child(sk.seam())
                    .child(
                        div().flex().items_center().justify_between()
                            .child(sk.quiet("keys", (skin::Icon::Keys, t!("root.help"))).ml(px(-GAP)).on_click(cx.listener(|r, _, window, cx| r.command("help", window, cx))))
                            .child(sk.cap("F1")),
                    ),
            )
    }

    fn keep_look(&self) {
        let mut s = Settings::load();
        let music = s.music;
        self.remember(&mut s);
        if self.quiet.is_some() {
            s.music = music;
        }
        s.save();
    }

    /// What is heard and read now is what the next start begins with, but for
    /// what was only said on the command line.
    fn remember(&self, s: &mut Settings) {
        s.remember_presentation();
        if let Some((_, muted, music)) = self.hushed.filter(|h| h.0 == sound::audio_mode()) {
            (s.muted, s.music) = (muted, music);
        }
    }

    fn on_drop(&mut self, p: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let script = p.paths().iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("funscript")));
        if let (Place::Bench, Some(b), Some(s)) = (self.place, &self.bench, script) {
            b.update(cx, |b, cx| {
                b.against_file(s.clone(), cx);
                cx.notify();
            });
            return;
        }
        self.land(cx);
        let paths = p.paths().to_vec();
        self.den.update(cx, |d, cx| d.take_in(&paths, cx));
        self.go(Place::Den, window, cx);
    }

    fn help_card(&self, sk: &Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let cmds: &[Cmd] = match self.place {
            Place::Den => den::Den::CMDS,
            Place::Board => board::Board::CMDS,
            Place::Bench => bench::Bench::CMDS,
            Place::Crop(_) => crop::Crop::CMDS,
            Place::Aim(_) => aim::AimView::CMDS,
        };
        let table = |cmds: &[Cmd]| {
            let mut col = div().flex().flex_col().gap(px(4.0));
            let mut i = 0;
            while i < cmds.len() {
                // an entry without words belongs to the one above it: its
                // other direction
                let mut caps = div().flex().gap(px(4.0));
                let words = crate::lang::t(cmds[i].label);
                loop {
                    for k in cmds[i].keys {
                        caps = caps.child(sk.cap(skin::printed(k)));
                    }
                    i += 1;
                    if i >= cmds.len() || !cmds[i].label.is_empty() {
                        break;
                    }
                }
                col = col.child(
                    div().flex().items_center().justify_between().gap(px(24.0)).h(px(24.0))
                        .child(sk.label(words).text_color(sk.ink))
                        .child(caps),
                );
            }
            col
        };
        // as many entries on the left as on the right
        let mut left = cmds.iter().filter(|c| !c.label.is_empty()).count().div_ceil(2);
        let half = cmds
            .iter()
            .position(|c| {
                left = if c.label.is_empty() { left } else { left.wrapping_sub(1) };
                left == usize::MAX
            })
            .unwrap_or(cmds.len());
        div().measured("help-behind").absolute().inset_0().flex().items_center().justify_center().bg(gpui::rgba(0x0a0820c0)).occlude()
            .on_click(cx.listener(|r, _, window, cx| r.command("help", window, cx)))
            .child(
                sk.slab().measured("help").occlude().max_h_full().overflow_y_scroll().p(px(24.0)).flex().flex_col().gap(px(20.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div().flex().items_center().justify_between()
                            .child(sk.title(t!("root.help")))
                            .child(sk.quiet("shut", t!("help.close")).mr(px(-GAP)).on_click(cx.listener(|r, _, window, cx| r.command("help", window, cx)))),
                    )
                    .child(
                        div().flex().items_start().gap(px(40.0))
                            .child(table(&cmds[..half]))
                            .child(table(&cmds[half..]))
                            .child(table(ROOT)),
                    ),
            )
    }

    /// Delete the large working files of a video that stays in the queue.
    fn free(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        // the editor plays one of them
        if let Some(b) = self.bench.take_if(|_| self.on_bench.contains(&id)) {
            b.update(cx, |b, _| b.leave(window));
        }
        let Some(going) = self.engine.free(id) else { return self.in_use(cx) };
        let gone = cx.background_spawn(async move { going.join().unwrap_or(false) });
        cx.spawn(async move |this, cx| {
            if !gone.await {
                let _ = this.update(cx, |r, cx| r.in_use(cx));
            }
        })
        .detach();
    }

    /// Say that a video's files could not go, where somebody looks for it.
    fn in_use(&mut self, cx: &mut Context<Self>) {
        match &mut self.files {
            Some(f) => f.stuck = 1,
            None => self.say(t!("board.files.busy")),
        }
        cx.notify();
    }

    /// Delete the working files of one kind, or of one video of it, and say how
    /// many are still there.
    fn clear(&mut self, kind: Kind, print: Option<String>, cx: &mut Context<Self>) {
        let open = self.files.as_ref().and_then(|f| f.open);
        self.files = Some(Files { open, going: true, ..Files::default() });
        let e = self.engine.clone();
        let left = cx.background_spawn(async move { e.clear(kind, print.as_deref()) });
        cx.spawn(async move |this, cx| {
            let stuck = left.await;
            let _ = this.update(cx, |r, cx| {
                if let Some(f) = &mut r.files {
                    (f.going, f.stuck) = (false, stuck);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the working files take, whose they are, and how many of them stay.
    fn files_card(&self, f: &Files, sk: &Skin, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // as wide as names want it, where the window has the room
        let wide = (f32::from(window.viewport_size().width) / skin::zoom() - 2.0 * PAD).min(720.0);
        const ACT: f32 = 168.0;
        let c = self.engine.census();
        // pressed twice: there is no way back from it
        let go = |id: String, words: &'static str, bytes: u64, what: (Kind, Option<String>), job: Option<u64>, small: bool| {
            let sure = f.sure.as_ref() == Some(&what);
            let words = if sure { t!("root.files.sure", size = human(bytes)) } else { words.to_string() };
            let b = if small {
                sk.quiet(SharedString::from(id), words).when(sure, |d| d.text_color(sk.danger)).when(f.going, |d| d.opacity(skin::OFF))
            } else {
                sk.button(SharedString::from(id), words, if f.going { Tone::Off } else if sure { Tone::Danger } else { Tone::Plain })
            };
            b.on_click(cx.listener(move |r, _, window, cx| {
                cx.stop_propagation();
                cx.notify();
                let Some(f) = r.files.as_mut().filter(|f| !f.going) else { return };
                f.stuck = 0;
                if f.sure.as_ref() != Some(&what) {
                    f.sure = Some(what.clone());
                    return;
                }
                f.sure = None;
                match job {
                    Some(id) => r.free(id, window, cx),
                    None => r.clear(what.0, what.1.clone(), cx),
                }
            }))
        };
        let jobs = self.engine.jobs();
        let one = |i: &files::Item| {
            let job = jobs.iter().filter(|_| i.kind == Kind::Queue).find(|j| j.st.lock().unwrap().print.as_ref() == Some(&i.print));
            let name = job.map(|j| j.name.clone()).or_else(|| i.name.clone()).unwrap_or_else(|| t!("root.files.nameless").to_string());
            let age = match i.days() {
                0 => t!("root.files.today").to_string(),
                1 => t!("root.files.yesterday").to_string(),
                n => t!("root.files.days", n = n),
            };
            let what = (i.kind, Some(i.print.clone()));
            let id = format!("go-{}-{}", i.kind as u8, i.print);
            let act = match job {
                Some(j) if j.phase().over() => Some(go(id, t!("board.act.free"), i.bytes, what, Some(j.id), true).into_any_element()),
                Some(j) => Some(sk.label(crate::lang::t(j.phase().key())).pr(px(GAP)).into_any_element()),
                None if matches!(i.kind, Kind::Broken | Kind::Done) => Some(go(id, t!("root.files.delete"), i.bytes, what, None, true).into_any_element()),
                None => None,
            };
            div().flex().flex_none().items_center().gap(px(GAP)).h(px(ROW)).pl(px(20.0))
                .child(
                    div().measured(SharedString::from(format!("name-{}-{}", i.kind as u8, i.print))).flex_1().min_w_0().tooltip(tip(name.clone()))
                        .child(sk.text(name).overflow_hidden().text_ellipsis()),
                )
                .child(sk.label(age).w(px(88.0)).text_right())
                .child(sk.number(human(i.bytes)).w(px(72.0)).text_right())
                .child(div().w(px(ACT)).flex_none().flex().justify_end().children(act))
        };
        let line = |kind: Kind, words: &'static str, why: &'static str| {
            let p = c.pile(kind);
            let open = f.open == Some(kind) && p.videos > 0;
            let n = if p.videos == 1 { t!("root.files.one").to_string() } else { t!("root.files.n", n = p.videos) };
            let may = matches!(kind, Kind::Broken | Kind::Done) && p.videos > 0;
            let head = sk.reach(div().measured(words), Vec::new()).flex().flex_none().items_center().gap(px(GAP)).h(px(BAR))
                .child(div().w(px(12.0)).flex_none().children((p.videos > 0).then(|| skin::mark(if open { Mark::Down } else { Mark::Shut }, sk.hi))))
                .child(sk.text(words).flex_1().min_w_0())
                .child(sk.label(n).w(px(88.0)).text_right())
                .child(sk.number(human(p.bytes)).w(px(72.0)).text_right())
                .child(div().w(px(ACT)).flex_none().flex().justify_end().children(may.then(|| {
                    go(format!("go-{}", kind as u8), if p.videos == 1 { t!("root.files.delete") } else { t!("root.files.delete.all") }, p.bytes, (kind, None), None, false)
                })))
                .when(p.videos > 0, |d| {
                    let ground = sk.panel2;
                    d.cursor_pointer().hover(move |s| s.bg(ground)).on_click(cx.listener(move |r, _, _, cx| {
                        if let Some(f) = &mut r.files {
                            (f.open, f.sure) = (if f.open == Some(kind) { None } else { Some(kind) }, None);
                        }
                        cx.notify();
                    }))
                });
            div().flex().flex_col().child(head).children(open.then(|| {
                sk.well().flex().flex_col()
                    .child(sk.prose(why).pl(px(20.0)).pr(px(GAP)).py(px(GAP)))
                    .child(
                        div().measured("lots").flex().flex_col().max_h(px(ROW * 5.5)).overflow_y_scroll()
                            .children(c.items.iter().filter(|i| i.kind == kind).map(one)),
                    )
            }))
        };
        let limits = [Keep::Nothing, Keep::Upto(25), Keep::Upto(50), Keep::Upto(100), Keep::Everything];
        let keep = self.engine.keep();
        let says = match keep {
            _ if self.engine.keeps_all() => t!("root.files.keep.told").to_string(),
            Keep::Nothing => t!("root.files.keep.none.why").to_string(),
            Keep::Upto(n) => t!("root.files.keep.upto.why", size = format!("{n} GB")),
            Keep::Everything => t!("root.files.keep.all.why").to_string(),
        };
        // what the command line said is not for the settings to take back
        let choice = (!self.engine.keeps_all()).then(|| {
            sk.choice(
                "keep",
                Some(wide - 48.0),
                limits.map(|k| {
                    let words = match k {
                        Keep::Nothing => t!("root.files.keep.none").to_string(),
                        Keep::Upto(n) => format!("{n} GB"),
                        Keep::Everything => t!("root.files.keep.all").to_string(),
                    };
                    (k, words.into())
                }),
                limits.iter().position(|k| *k == keep),
                cx,
                |r: &mut Root, k, _, _| {
                    r.engine.set_keep(k);
                    let mut s = Settings::load();
                    s.keep = k;
                    s.save();
                },
            ).w_full()
        });
        let root = std::path::absolute(self.engine.root()).unwrap_or_else(|_| self.engine.root().to_path_buf());
        #[cfg(not(feature = "ui-lab"))]
        let label = root.display().to_string();
        #[cfg(feature = "ui-lab")]
        let label = String::from("Demo / Shelf / Working files");
        let sum = human(c.total());
        let sum = c.free.map_or(sum.clone(), |b| t!("root.files.sum", size = sum, free = human(b)));
        let shut = cx.listener(|r: &mut Root, _: &ClickEvent, window, cx| r.command("files", window, cx));
        div().measured("files-behind").absolute().inset_0().flex().items_center().justify_center().bg(gpui::rgba(0x0a0820c0)).occlude()
            .on_click(cx.listener(|r, _, window, cx| r.command("files", window, cx)))
            .child(
                sk.slab().measured("files-card").occlude().w(px(wide)).max_h_full().overflow_y_scroll().p(sk.padding_inside(24.0)).flex().flex_col().gap(px(16.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div().flex().items_center().gap(px(PAD))
                            .child(sk.title(t!("root.files")))
                            .child(sk.label(sum).flex_1())
                            .child(sk.quiet("shut", t!("help.close")).mr(px(-GAP)).on_click(shut)),
                    )
                    .child(sk.prose(t!("root.files.why")))
                    .child(
                        div().flex().flex_col()
                            .child(sk.seam())
                            .child(line(Kind::Queue, t!("root.files.queue"), t!("root.files.queue.why")))
                            .child(line(Kind::Broken, t!("root.files.broken"), t!("root.files.broken.why")))
                            .child(line(Kind::Done, t!("root.files.done"), t!("root.files.done.why")))
                            .children((c.pile(Kind::Recent).videos > 0).then(|| line(Kind::Recent, t!("root.files.recent"), t!("root.files.recent.why"))))
                            .child(sk.seam()),
                    )
                    .children((f.stuck > 0).then(|| sk.prose(t!("root.files.stuck", n = f.stuck)).text_color(sk.warn)))
                    .child(
                        div().flex().flex_col().gap(px(GAP))
                            .child(sk.title(t!("root.files.keep")))
                            .children(choice)
                            .child(sk.prose(says)),
                    )
                    .child(
                        div().flex().items_center().gap(px(GAP))
                            .child(sk.label(label).flex_1().min_w_0().overflow_hidden().text_ellipsis())
                            .child(sk.quiet("folder", (skin::Icon::Folder, t!("root.files.open"))).mr(px(-GAP)).on_click(move |_, _, cx| {
                                if root.is_dir() {
                                    external(cx, &root, false);
                                }
                            })),
                    ),
            )
    }

    fn leaving_card(&self, sk: &Skin, cx: &mut Context<Self>) -> impl IntoElement {
        div().absolute().inset_0().flex().items_center().justify_center().bg(gpui::rgba(0x0a0820c0)).occlude()
            .child(
                sk.slab().w(px(400.0)).p(px(24.0)).flex().flex_col().gap(px(16.0))
                    .child(demo::show("leaving-goblin", Mood::Worry).w_full().h(px(skin::SCREEN)))
                    .child(sk.title(t!("root.leaving.title")))
                    .child(sk.prose(t!("root.leaving.body")))
                    .child(
                        div().flex().gap(px(8.0))
                            .child(sk.button("stay", t!("root.leaving.stay"), Tone::Go).on_click(cx.listener(|r, _, window, cx| {
                                r.leaving = false;
                                r.focus_place(window, cx);
                                cx.notify();
                            })))
                            .child(sk.button("leave", t!("root.leaving.leave"), Tone::Danger).on_click(cx.listener(|r, _, window, cx| {
                                r.bow_out(window, cx);
                                window.remove_window();
                            }))),
                    ),
            )
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = *self.zoom.get_or_insert_with(|| wanted_zoom(window, cx));
        skin::set_zoom(zoom, window);
        let over = self.menu || self.help || self.leaving || self.files.is_some();
        let dropping = !over && cx.has_active_drag();
        skin::put_behind(over);
        let sk = Skin::now(window, cx);
        let upper = sk.stopping(true);
        let speaking = match self.place {
            Place::Bench => self.bench.as_ref().is_some_and(|b| b.read(cx).speaking()),
            Place::Board => self.board.read(cx).speaking(),
            _ => false,
        };
        let s = self.engine.summary();
        let go = |id: &'static str| cx.listener(move |r: &mut Root, _: &ClickEvent, window, cx| r.command(id, window, cx));
        let tab = |id: &'static str, icon: skin::Icon, key: &str, tip_: &'static str, on: bool, n: usize, c| {
            let (hot, ground) = (sk.ink, sk.panel2);
            sk.reach(div().measured(id), Vec::new()).occlude().relative().flex().flex_none().items_center().gap(px(GAP)).h_full().px(px(PAD)).cursor_pointer()
                .text_color(if on { sk.hi_bright } else { sk.ink_soft })
                .hover(move |s| s.bg(ground).text_color(hot))
                .child(sk.icon(icon))
                .child(sk.plain(crate::lang::t(key)))
                .children((n > 0).then(|| div().h(px(16.0)).min_w(px(16.0)).px(px(4.0)).flex().items_center().justify_center().bg(c).child(sk.label(n.to_string()).text_color(sk.shade))))
                .children(on.then(|| div().absolute().bottom_0().left_0().right_0().h(px(2.0)).bg(sk.hi_bright)))
                .tooltip(tip(tip_))
        };
        let (den, board) = (self.place == Place::Den, matches!(self.place, Place::Board | Place::Crop(_) | Place::Aim(_)));
        let close: chrome::Close = {
            let me = cx.weak_entity();
            std::rc::Rc::new(move |window, cx| {
                let _ = me.update(cx, |r, cx| r.command("quit", window, cx));
            })
        };
        let top = chrome::grip(sk.plate().flex().flex_none().items_center().h(px(BAR)))
            .child(div().flex_none().pl(px(PAD)).pr(px(16.0)).child(demo::logo()))
            .child(tab("den", skin::Icon::Film, "root.den", "F2", den, 0, sk.hi).on_click(go("den")))
            .child(tab("board", skin::Icon::Queue, "root.board", "F3", board, s.needs_you, sk.warn)
                // told wherever one is, but where it is told already
                .children(self.left.clone().filter(|_| self.place != Place::Board).map(|l| sk.label(l)))
                .children((s.needs_you > 0 && self.place == Place::Den).then(stage::here)).on_click(go("board")))
            .child(tab("bench", skin::Icon::Edit, "root.bench", "F4", self.place == Place::Bench, s.unseen, sk.hi_bright).on_click(go("bench")))
            .child(div().flex_1())
            .child(cover_sign(&sk))
            .child(sk.quiet("menu", (skin::Icon::Gear, t!("root.settings"))).occlude().h_full().px(px(PAD)).when(self.menu, |d| d.bg(sk.panel2)).on_click(go("menu")))
            .children(chrome::controls(&sk, window, close));
        let sick = self.engine.sick().map(|e| {
            sk.plate().flex().flex_none().items_center().gap(px(PAD)).px(px(PAD)).min_h(px(BAR))
                .child(sk.prose(e).flex_1().text_color(sk.danger))
                .child(sk.button("rouse", (skin::Icon::Again, t!("root.rouse")), Tone::Go).on_click(cx.listener(|r, _, _, cx| {
                    r.engine.rouse();
                    cx.notify();
                })))
        });
        // The scene moves behind these two many times a second, and they stay as
        // they are until something of their own changes. With a dialog over them
        // they are drawn with it, since their controls are out of reach then.
        let scene = (stage::animated() && matches!(self.place, Place::Den | Place::Board))
            .then(|| stage::stage(cx.entity_id(), cx).absolute().inset_0());
        if scene.is_none() {
            stage::away();
        }
        if let Some((since, on)) = &mut self.splash {
            if !*on && (cfg!(feature = "ui-lab") || window.is_window_active()) {
                (*since, *on) = (Instant::now(), true);
                cue::play(cue::Cue::Fanfare);
            }
            if *on {
                stage::show(Some(stage::Act::Name));
            }
        }
        // on their way up they are drawn with every picture of it
        let over = over || self.landing.is_some();
        let kept = |v: AnyView| if over { v.into_any_element() } else { v.cached(gpui::StyleRefinement::default().size_full()).into_any_element() };
        let body = match self.place {
            Place::Den => Some(kept(self.den.clone().into())),
            Place::Board => Some(kept(self.board.clone().into())),
            Place::Bench => self.bench.clone().map(|b| b.into_any_element()),
            Place::Crop(_) => self.crop.clone().map(|c| c.into_any_element()),
            Place::Aim(_) => self.aim.clone().map(|a| a.into_any_element()),
        };
        let body = body.map(|b| match self.landing {
            // there but not seen, so that a key reaches them
            _ if self.splash.is_some() => div().size_full().opacity(0.0).child(b).into_any_element(),
            #[cfg(feature = "ui-lab")]
            Some(t) => div().size_full().child(b).opacity((t.elapsed().as_secs_f32() / LANDS.as_secs_f32()).min(1.0)).into_any_element(),
            #[cfg(not(feature = "ui-lab"))]
            Some(_) => div().size_full().child(b)
                .with_animation("landing", Animation::new(LANDS), |d, k| d.opacity(k))
                .into_any_element(),
            None => b,
        });
        // in the corner the panels leave free, over the band or the picture
        // that stands in for it
        let track = self.track.filter(|_| self.splash.is_none() && matches!(self.place, Place::Den | Place::Board)).map(|(title, artist)| {
            div().measured("playing").absolute().left(px(GAP)).bottom(px(GAP)).max_w(px(300.0))
                .flex().items_center().gap(px(GAP)).px(px(GAP)).py(px(4.0)).rounded(px(skin::ROUND)).bg(skin::fade(sk.bg, 0.8))
                .child(sk.icon(skin::Icon::Music).text_color(sk.hi))
                .child(
                    div().flex().flex_col().min_w_0()
                        .child(sk.text(title).overflow_hidden().text_ellipsis())
                        .child(sk.label(artist).overflow_hidden().text_ellipsis()),
                )
        });
        let splash = self.splash.map(|(_, on)| {
            // dark until it plays
            div().measured("splash").absolute().inset_0().occlude().when(!on, |d| d.bg(sk.shade)).on_click(cx.listener(|r, _, _, cx| r.land(cx)))
        });
        div()
            .measured("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|r, e: &KeyDownEvent, window, cx| {
                if window.default_prevented() {
                    return;
                }
                let stroke = skin::stroke(e);
                match stroke.as_str() {
                    "tab" => return window.focus_next(cx),
                    "shift-tab" => return window.focus_prev(cx),
                    _ => {}
                }
                if e.is_held {
                    return;
                }
                // a control in a dialog, pressed with a key
                if matches!(stroke.as_str(), "enter" | "space") && !r.focus.is_focused(window) {
                    return;
                }
                if r.files.is_some() && !r.leaving {
                    if stroke == "escape" {
                        r.command("files", window, cx);
                    }
                    return;
                }
                if r.menu && stroke == "escape" {
                    return r.command("menu", window, cx);
                }
                if r.help || r.leaving {
                    if matches!(stroke.as_str(), "escape" | "f1" | "?" | "enter") {
                        (r.help, r.leaving) = (false, false);
                        r.focus_place(window, cx);
                        cx.notify();
                    }
                    return;
                }
                if stroke == "escape" && !r.focus.is_focused(window) {
                    return r.focus_place(window, cx);
                }
                if let Some(id) = skin::find(ROOT, &stroke) {
                    r.command(id, window, cx);
                }
            }))
            // whoever moves the mouse or types is here, and is waited for
            .capture_any_mouse_down(cx.listener(|r, _, _, _| {
                r.engine.here();
                if r.splash.is_none() {
                    r.start_probe();
                }
            }))
            .on_mouse_move(cx.listener(|r, _, _, _| r.engine.here()))
            .capture_key_down(cx.listener(|r, _, _, cx| {
                r.engine.here();
                // it goes on to do what it always does
                r.land(cx);
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(sk.bg)
            .text_color(sk.ink)
            .child(top)
            .children(sick)
            // what lies over a screen leaves the bar free: a window with a
            // question on it can still be moved and closed
            .child(
                div().relative().flex_1().min_h_0().children(scene).children(body).children(track).children(splash)
                    // one notice at a time; the screen's own is the newer
                    .children(self.toast.as_ref().filter(|_| !speaking).map(|t| snack(&sk, t.0.clone(), None)))
                    .children(self.opening.map(|_| {
                        snack(&sk, t!("root.reading"), None)
                            .child(div().w(px(80.0)).flex_none().child(demo::wait("reading", Duration::ZERO, &sk, cx)))
                    }))
                    .children(self.help.then(|| self.help_card(&upper, cx)))
                    .children(self.menu.then(|| self.menu_card(&upper, window, cx)))
                    .children(self.files.as_ref().map(|f| self.files_card(f, &upper, window, cx)))
                    .children(self.leaving.then(|| self.leaving_card(&upper, cx))),
            )
            .children(chrome::edges(window))
            // Lists and panels occlude the root. Give the drag one target above them.
            .children(dropping.then(|| {
                div().absolute().inset_0().occlude()
                    .on_drop(cx.listener(|r, p: &ExternalPaths, window, cx| r.on_drop(p, window, cx)))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_reads_like_a_clock() {
        assert_eq!(clock(0.0, 0), "00:00");
        assert_eq!(clock(61_234.4, 3), "01:01.234");
        assert_eq!(clock(3_723_456.0, 1), "1:02:03.4");
        assert_eq!(clock(-5.0, 0), "00:00");
    }

    #[test]
    fn playhead_width_follows_the_end_time() {
        assert_eq!(running_clock(0., 2, 12_000.), "00:00.00");
        assert_eq!(running_clock(3_599_999., 2, 3_600_000.), "0:59:59.99");
        assert_eq!(running_clock(3_600_000., 2, 3_600_000.), "1:00:00.00");
        assert_eq!(running_clock(3_600_000., 3, 36_000_000.), "01:00:00.000");
    }

    #[test]
    fn the_splash_is_in_nobodys_way() {
        let set = Settings::default();
        assert!(splashes(&set, false, false, false));
        assert!(!splashes(&set, true, false, false) && !splashes(&set, false, true, false) && !splashes(&set, false, false, true));
        assert!(!splashes(&Settings { animate_3d: false, ..Settings::default() }, false, false, false));
        assert!(!splashes(&Settings { opening: false, ..set }, false, false, false));
    }

    #[test]
    fn a_time_left_is_told_as_coarsely_as_it_is_known() {
        let _l = crate::lang::speaking("en-US");
        assert_eq!(about(20.0), "under a minute");
        assert_eq!(about(58.0), "1 min");
        assert_eq!(about(12.4 * 60.0), "12 min");
        assert_eq!(about(102.0 * 60.0), "1 h 40 min");
        assert_eq!(about(178.0 * 60.0), "3 h 0 min");
    }

    /// One key, one meaning on any one screen, and nothing on a guide that has
    /// no words for it.
    #[test]
    fn every_key_means_one_thing_and_says_what() {
        for (screen, cmds) in [
            ("den", den::Den::CMDS),
            ("board", board::Board::CMDS),
            ("bench", bench::Bench::CMDS),
            ("crop", crop::Crop::CMDS),
            ("aim", aim::AimView::CMDS),
            ("root", ROOT),
        ] {
            let mut seen = std::collections::HashSet::new();
            for c in cmds {
                for k in c.keys {
                    assert!(seen.insert(*k), "{screen}: {k} is on two commands");
                }
                assert!(c.label.is_empty() || crate::lang::try_t(c.label).is_some(), "{screen}: {}", c.label);
            }
        }
    }
}
