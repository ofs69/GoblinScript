//! Separate GPUI window. Neither the controls nor the reviewer ever enter a target frame.
use super::evidence::{self, Book, Record};
use super::*;
use gpui::{FocusHandle, Focusable, Point, ScrollStrategy, UniformListScrollHandle};
use image::RgbaImage;
use std::cell::Cell;
use std::rc::Rc;
#[path = "review_ui.rs"]
mod ui;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Actual,
    Pair,
    Baseline,
    Diff,
}
#[derive(Default)]
struct Panel {
    image: Option<RgbaImage>,
    texture: player::Slot,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}
impl Panel {
    fn set(&mut self, img: Option<RgbaImage>, w: &mut Window) {
        self.texture.put(img.as_ref().map(evidence::texture), w);
        self.image = img;
        self.bounds.set(None);
    }
    fn pixel(&self, at: Point<Pixels>) -> Option<String> {
        let b = self.bounds.get()?;
        let img = self.image.as_ref()?;
        if !b.contains(&at) {
            return None;
        }
        let (u, v) = surface::frac(b, at);
        let x = (u * img.width() as f64) as u32;
        let y = (v * img.height() as f64) as u32;
        let [r, g, b, a] = img.get_pixel_checked(x, y)?.0;
        Some(format!("{x}, {y}   #{r:02X}{g:02X}{b:02X}   α {a}"))
    }
}
struct Review {
    book: Book,
    filtered: Vec<usize>,
    row: usize,
    step: usize,
    list: UniformListScrollHandle,
    focus: FocusHandle,
    query: Entity<input::Line>,
    note: Entity<input::Line>,
    mode: Mode,
    zoom: f32,
    offset: Point<Pixels>,
    panning: Option<Point<Pixels>>,
    before: Panel,
    actual: Panel,
    baseline: Panel,
    diff: Panel,
    pixel: String,
    info: String,
    changes: Option<u64>,
    armed: bool,
    playing: bool,
    busy: bool,
    live: Panel,
    live_text: String,
    live_count: usize,
    details: bool,
    smoke: bool,
    original: Option<(Book, usize, usize)>,
    replayed: Option<String>,
}
impl Review {
    fn new(book: Book, smoke: bool, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let query = cx.new(|cx| input::Line::new("Filter by ID, display or status", cx));
        let note = cx.new(|cx| input::Line::new("Annotation or finding ID", cx));
        for (is_query, line) in [(true, &query), (false, &note)] {
            cx.subscribe_in(line, w, move |r: &mut Self, l, event, w, cx| {
                match event {
                    input::Typed::Enter => w.focus(&r.focus, cx),
                    input::Typed::Cancel => {
                        l.update(cx, |v, cx| v.set("", cx));
                        if is_query {
                            r.filter("", w, cx)
                        }
                        w.focus(&r.focus, cx);
                    }
                    input::Typed::Changed if is_query => {
                        let s = l.read(cx).text.clone();
                        r.filter(&s, w, cx);
                    }
                    _ => {}
                }
                cx.notify();
            })
            .detach();
        }
        let mut r = Self {
            filtered: (0..book.records.len()).collect(),
            book,
            row: 0,
            step: 0,
            list: UniformListScrollHandle::default(),
            focus,
            query,
            note,
            mode: Mode::Actual,
            zoom: 1.,
            offset: Point::default(),
            panning: None,
            before: Panel::default(),
            actual: Panel::default(),
            baseline: Panel::default(),
            diff: Panel::default(),
            pixel: String::new(),
            info: String::new(),
            changes: None,
            armed: false,
            playing: false,
            busy: false,
            live: Panel::default(),
            live_text: String::new(),
            live_count: 0,
            details: false,
            smoke,
            original: None,
            replayed: None,
        };
        r.load(w, cx);
        cx.spawn_in(w, async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(650))
                .await;
            if this
                .update_in(cx, |r, w, cx| {
                    if r.playing {
                        if r.step + 1 >= r.rec().points.len() {
                            r.playing = false;
                        } else {
                            r.step += 1;
                            r.load(w, cx);
                        }
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        r
    }
    fn rec(&self) -> &Record {
        &self.book.records[self.row]
    }
    fn filter(&mut self, q: &str, w: &mut Window, cx: &mut Context<Self>) {
        let q = q.to_lowercase();
        self.filtered = self
            .book
            .records
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let hay = format!(
                    "{} {} {} {} {} {}",
                    r.case.id,
                    r.case.fixture,
                    r.display.id,
                    r.status,
                    r.case.expected,
                    r.points
                        .iter()
                        .map(|p| format!(
                            "{} {}",
                            p.status(),
                            p.decision.as_ref().map_or("", |d| &d.note)
                        ))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .to_lowercase();
                q.split_whitespace()
                    .all(|word| hay.contains(word))
                    .then_some(i)
            })
            .collect();
        if let Some(i) = self.filtered.first().copied() {
            self.select(i, 0, w, cx);
        }
        self.playing = false;
    }
    fn select(&mut self, i: usize, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(k) = self.filtered.iter().position(|v| *v == i) {
            self.list.scroll_to_item(k, ScrollStrategy::Nearest)
        }
        self.row = i;
        self.step = step;
        self.playing = false;
        self.offset = Point::default();
        self.zoom = 1.;
        self.load(w, cx);
    }
    fn load(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.info.clear();
        self.pixel.clear();
        self.armed = false;
        self.changes = None;
        let rec = self.rec();
        let pt = rec.points.get(self.step);
        let previous = rec
            .points
            .get(..self.step)
            .and_then(|a| a.iter().rev().find_map(|p| p.frame.clone()));
        let current = pt.and_then(|p| p.frame.clone());
        let approved = pt
            .and_then(|p| p.baseline.as_ref())
            .map(|b| b.frame.clone());
        let notes = pt
            .and_then(|p| p.decision.as_ref())
            .map(|d| d.note.clone())
            .unwrap_or_default();
        self.note.update(cx, |n, cx| n.set(&notes, cx));
        let mut problem = None;
        for (name, slot) in [
            (previous, &mut self.before),
            (current, &mut self.actual),
            (approved, &mut self.baseline),
        ] {
            let img = name.map(|n| evidence::load(&n)).transpose();
            match img {
                Ok(data) => slot.set(data, w),
                Err(e) => {
                    problem = Some(e.to_string());
                    slot.set(None, w)
                }
            }
        }
        self.diff.set(None, w);
        if self.mode == Mode::Diff {
            self.compare(w)
        }
        self.info = problem.unwrap_or_default();
        cx.notify();
    }
    fn compare(&mut self, w: &mut Window) {
        if self.diff.image.is_some() {
            return;
        }
        if let (Some(a), Some(b)) = (
            self.actual.image.as_ref(),
            self.baseline.image.as_ref().or(self.before.image.as_ref()),
        ) {
            let (diff, n) = evidence::difference(a, b);
            self.changes = Some(n);
            self.diff.set(Some(diff), w);
        }
    }
    fn replay(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.replayed = None;
        self.playing = false;
        let name = format!(
            "replay-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis()
        );
        self.info = format!("Running {name} in a clean session");
        let (id, display) = (self.rec().case.id.clone(), self.rec().display.id.clone());
        let (send, receive) = std::sync::mpsc::channel::<LiveStep>();
        self.live_count = 0;
        self.live_text = format!("Starting {name}");
        self.live.set(None, w);
        let job = cx.background_spawn(async move {
            use std::io::{BufRead, BufReader};
            use std::process::{Command, Stdio};
            let mut command = Command::new(std::env::current_exe()?);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x08000000);
            }
            let mut child = command
                .args([
                    "--lab",
                    &name,
                    "--id",
                    &id,
                    "--display",
                    &display,
                    "--verbose",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()?;
            // Drain the stream even if the viewer closes mid-replay.
            let output = child
                .stdout
                .take()
                .context("missing live playback stream")?;
            let stream = (|| -> Result<()> {
                for line in BufReader::new(output).lines() {
                    let line = line?;
                    if let Some(text) = line.strip_prefix("checkpoint ") {
                        let _ = send.send(serde_json::from_str(text)?);
                    }
                }
                Ok(())
            })();
            let status = child.wait()?;
            stream?;
            ensure!(status.success(), "GPUI replay ended with {status}");
            Ok::<_, anyhow::Error>(name)
        });
        cx.spawn_in(w, async move |this, cx| {
            use std::sync::mpsc::TryRecvError;
            let mut error = None;
            loop {
                let ms = match receive.try_recv() {
                    Ok(step) => {
                        let img = step.frame.as_deref().map(evidence::load).transpose();
                        if this
                            .update_in(cx, |r, w, cx| {
                                let checks = step.checks.as_array().unwrap();
                                let pass = checks.iter().filter(|q| q["pass"] == true).count();
                                r.live_text = format!(
                                    "Step {} / {}     {}     {pass}/{} checks passed",
                                    step.index + 1,
                                    r.rec().case.steps.len(),
                                    step.input,
                                    checks.len()
                                );
                                r.live_count += 1;
                                match img {
                                    Ok(data) => r.live.set(data, w),
                                    Err(e) => {
                                        error = Some(e);
                                        r.live.set(None, w)
                                    }
                                }
                                cx.notify();
                            })
                            .is_err()
                        {
                            return;
                        }
                        360
                    }
                    Err(TryRecvError::Empty) => 35,
                    Err(TryRecvError::Disconnected) => break,
                };
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
            }
            let result = job.await;
            let _ = this.update_in(cx, |r, w, cx| {
                r.busy = false;
                r.live.set(None, w);
                match result {
                    Ok(name) => {
                        r.info = format!("Replay {name} ready. Press V to inspect.");
                        r.replayed = Some(name);
                    }
                    Err(e) => r.info = format!("{e:#}"),
                }
                if let Some(e) = error {
                    r.info = format!("Invalid live capture. {e:#}")
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn change_set(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let (i, j) = if let Some((old, i, j)) = self.original.take() {
            self.book = old;
            (i, j)
        } else {
            let name = self.replayed.clone().context("Replay a case first")?;
            let next = Book::open(&Args {
                lab: name,
                review_test: self.smoke,
                ..Default::default()
            })?;
            self.original = Some((std::mem::replace(&mut self.book, next), self.row, self.step));
            (0, 0)
        };
        self.query.update(cx, |q, cx| q.set("", cx));
        self.filtered = (0..self.book.records.len()).collect();
        self.select(i, j, w, cx);
        Ok(())
    }
    fn invoke(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let armed = std::mem::take(&mut self.armed);
        let n = self.rec().points.len();
        if !matches!(key, "space" | "+" | "=" | "-" | "0") {
            self.playing = false;
        }
        if key != "ctrl-f" && key != "n" {
            w.focus(&self.focus, cx);
        }
        match key {
            "ctrl-f" => w.focus(&self.query.read(cx).focus_handle(cx), cx),
            "n" => w.focus(&self.note.read(cx).focus_handle(cx), cx),
            "up" | "down" => {
                let i = self
                    .filtered
                    .iter()
                    .position(|i| *i == self.row)
                    .unwrap_or_default();
                if let Some(row) = self
                    .filtered
                    .get(if key == "up" {
                        i.saturating_sub(1)
                    } else {
                        i + 1
                    })
                    .copied()
                {
                    self.select(row, 0, w, cx);
                }
            }
            "home" | "end" | "left" | "right" => {
                self.step = match key {
                    "home" => 0,
                    "end" => n.saturating_sub(1),
                    "left" => self.step.saturating_sub(1),
                    _ => (self.step + 1).min(n.saturating_sub(1)),
                };
                self.load(w, cx);
            }
            "space" => {
                if self.step + 1 >= n {
                    self.step = 0;
                    self.load(w, cx);
                }
                self.playing = !self.playing;
            }
            "r" => self.replay(w, cx),
            "v" => {
                if let Err(e) = self.change_set(w, cx) {
                    self.info = e.to_string()
                }
            }
            "a" => self.mode = Mode::Actual,
            "s" => self.mode = Mode::Pair,
            "b" => self.mode = Mode::Baseline,
            "d" => {
                self.mode = Mode::Diff;
                self.compare(w);
            }
            "t" => self.details = !self.details,
            "+" | "=" => self.zoom = (self.zoom * 2.).min(16.),
            "-" => self.zoom = (self.zoom / 2.).max(1.),
            "0" | "escape" => {
                self.zoom = 1.;
                self.offset = Point::default();
                self.details = false;
            }
            "ctrl-b" if !armed => {
                self.armed = true;
                self.info = "Press approve again to set this baseline".into();
            }
            "o" | "i" | "u" | "ctrl-b" if self.actual.image.is_some() => {
                let note = self.note.read(cx).text.clone();
                let action = match key {
                    "o" => "ok",
                    "i" => "issue",
                    "u" => "pending",
                    _ => "approve",
                };
                self.info = match self.book.decide(
                    self.row,
                    self.step,
                    action,
                    &note,
                    if self.smoke { "review-test" } else { "local" },
                ) {
                    Ok(()) => {
                        self.load(w, cx);
                        format!("Saved {action}")
                    }
                    Err(e) => e.to_string(),
                }
            }
            _ => {}
        }
        if self.zoom == 1. {
            self.offset = Point::default();
        }
        cx.notify();
    }
}

pub fn open(book: Book, smoke: bool) -> Result<()> {
    let result = Arc::new(Mutex::new(None));
    let out = result.clone();
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            skin::load_faces(cx);
            cx.spawn(async move |cx| {
                let opts = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(raw(0.), raw(0.)),
                        size(raw(1440.), raw(920.)),
                    ))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("GoblinScript   •   UI review".into()),
                        ..Default::default()
                    }),
                    window_min_size: Some(size(raw(1060.), raw(720.))),
                    show: !smoke,
                    focus: !smoke,
                    ..Default::default()
                };
                let win = cx
                    .open_window(opts, move |w, cx| {
                        skin::set_zoom(1., w);
                        cx.new(|cx| Review::new(book, smoke, w, cx))
                    })
                    .await;
                let result = match win {
                    Err(e) => Err(e),
                    Ok(win) if smoke => ui::exercise(win.into(), cx).await,
                    Ok(_) => Ok(()),
                };
                let finished = smoke || result.is_err();
                *out.lock().unwrap() = Some(result);
                if finished {
                    cx.update(|cx| cx.quit())
                }
            })
            .detach();
        });
    let r = result
        .lock()
        .unwrap()
        .take()
        .context("reviewer failed to open")?;
    r
}
