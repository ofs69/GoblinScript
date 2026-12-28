use super::*;
use gpui::{canvas, rgb, AsyncApp, Div, IntoElement, MouseMoveEvent, ScrollEvent, Stateful};

const BG: u32 = 0x0d1522;
const CARD: u32 = 0x162336;
const PANEL: u32 = 0x20324b;
const MUTED: u32 = 0xb3c3da;
const INK: u32 = 0xf1f6ff;
const MINT: u32 = 0x64e2c6;
const GOLD: u32 = 0xffc777;
const RED: u32 = 0xff98a0;

fn colour(status: &str) -> u32 {
    match status {
        "pass" | "ok" | "approved" => MINT,
        "issue" | "fail" => RED,
        "blocked" | "stale" => GOLD,
        _ => MUTED,
    }
}
fn label(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_color(rgb(color))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(text.into())
}
fn bar() -> Div {
    div().flex().flex_none().items_center().gap(raw(6.))
}
fn button(key: &'static str, word: &'static str, on: bool, cx: &Context<Review>) -> Stateful<Div> {
    div()
        .id(key)
        .flex_none()
        .cursor_pointer()
        .rounded(raw(5.))
        .px(raw(9.))
        .py(raw(6.))
        .bg(rgb(if on { MINT } else { PANEL }))
        .text_color(rgb(if on { BG } else { INK }))
        .hover(|s| s.bg(rgb(0x447498)).text_color(rgb(INK)))
        .child(word)
        .on_click(cx.listener(move |r, _, w, cx| r.invoke(key, w, cx)))
}
fn field(line: &Entity<input::Line>, w: &Window, cx: &App) -> Div {
    div()
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(if line.read(cx).focus_handle(cx).is_focused(w) {
            MINT
        } else {
            PANEL
        }))
        .rounded(raw(5.))
        .px(raw(8.))
        .py(raw(5.))
        .child(line.clone())
}

fn panel(p: &Panel, name: &str, zoom: f32, offset: Point<Pixels>) -> Div {
    let mut body = div()
        .flex()
        .flex_1()
        .min_w_0()
        .flex_col()
        .gap(raw(5.))
        .overflow_hidden()
        .child(label(name.to_owned(), MUTED));
    if let (Some(img), Some(tex)) = (&p.image, p.texture.0.clone()) {
        let bounds = p.bounds.clone();
        let ratio = img.width() as f32 / img.height() as f32;
        body = body.child(
            div()
                .flex_1()
                .overflow_hidden()
                .min_h_0()
                .bg(rgb(0x08101b))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |b, _, w, _| {
                            let mut fit = player::fit(b, ratio);
                            let centre = fit.center() + offset;
                            fit.size = size(fit.size.width * zoom, fit.size.height * zoom);
                            fit.origin = point(
                                centre.x - fit.size.width / 2.,
                                centre.y - fit.size.height / 2.,
                            );
                            bounds.set(Some(fit));
                            w.with_content_mask(Some(gpui::ContentMask { bounds: b }), |w| {
                                player::paint(w, fit, tex)
                            });
                        },
                    )
                    .size_full(),
                ),
        );
    } else {
        body = body.child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child("No image for this view"),
        );
    }
    body
}

impl Render for Review {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rec = self.rec();
        let p = rec.points.get(self.step);
        let (reviewed, images) = self.book.count();
        let list = gpui::uniform_list(
            "cases",
            self.filtered.len(),
            cx.processor(|r: &mut Self, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        let i = r.filtered[index];
                        let item = &r.book.records[i];
                        let done = item.points.iter().filter(|p| p.reviewed()).count();
                        let need = item
                            .case
                            .steps
                            .iter()
                            .filter(|p| p.checkpoint.is_some())
                            .count();
                        div()
                            .id(("case", i))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap(raw(2.))
                            .px(raw(10.))
                            .py(raw(7.))
                            .h(raw(53.))
                            .bg(rgb(if r.row == i { 0x2a4664 } else { CARD }))
                            .hover(|s| s.bg(rgb(0x293f57)))
                            .child(label(item.case.id.clone(), INK))
                            .child(
                                bar()
                                    .text_size(raw(12.))
                                    .child(label(item.display.id.clone(), MUTED))
                                    .child(label(item.status.clone(), colour(&item.status)))
                                    .child(label(
                                        format!("{done}/{need} reviewed"),
                                        if done == need { MINT } else { MUTED },
                                    )),
                            )
                            .on_click(cx.listener(move |r, _: &ClickEvent, w, cx| {
                                w.focus(&r.focus, cx);
                                r.select(i, 0, w, cx)
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.list)
        .flex_1()
        .min_h_0();
        let sidebar = div()
            .w(raw(246.))
            .bg(rgb(CARD))
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .p(raw(10.))
                    .flex()
                    .flex_col()
                    .gap(raw(8.))
                    .child(label("GOBLINSCRIPT    /    UI REVIEW", MINT))
                    .child(label(self.book.run.clone(), INK))
                    .child(label(
                        format!(
                            "{} / {} cases   ·   Ctrl+F",
                            self.filtered.len(),
                            self.book.records.len()
                        ),
                        MUTED,
                    ))
                    .child(field(&self.query, w, cx)),
            )
            .child(list)
            .child(
                div()
                    .p(raw(10.))
                    .flex()
                    .flex_col()
                    .gap(raw(4.))
                    .child(label(
                        format!("{images}/{} captured", self.book.required),
                        MUTED,
                    ))
                    .child(label(
                        format!("{reviewed}/{} reviewed", self.book.required),
                        MINT,
                    )),
            );
        let review = p.map_or(
            "missing",
            |p| if p.visual() { p.status() } else { "no scene" },
        );
        let baseline = p.map_or("none", |p| p.baseline_state());
        let meta = bar()
            .child(label(rec.case.id.clone(), INK).text_size(raw(18.)).flex_1())
            .child(label(rec.status.clone(), colour(&rec.status)))
            .child(label(format!("review {review}"), colour(review)))
            .child(label(format!("baseline {baseline}"), colour(baseline)));
        let about = label(
            format!(
                "{}   ·   {}   ·   {}   ·   {}×{}   ·   {}x scale   ·   {}   ·   {}   ·   {}",
                rec.display.id,
                rec.display.os,
                rec.display.renderer,
                rec.display.width,
                rec.display.height,
                rec.display.scale,
                rec.display.lang,
                rec.case.fixture,
                rec.case.source
            ),
            MUTED,
        );
        let controls = bar()
            .child(button("home", "First", false, cx))
            .child(button("left", "← Step", false, cx))
            .child(button(
                "space",
                if self.playing { "Pause" } else { "Play" },
                self.playing,
                cx,
            ))
            .child(button("right", "Step →", false, cx))
            .child(button("end", "Last", false, cx))
            .child(
                label(
                    format!(
                        "{}/{}     {}",
                        self.step + 1,
                        rec.points.len(),
                        p.map_or("blocked", |p| &p.input)
                    ),
                    INK,
                )
                .flex_1(),
            )
            .child(button(
                "r",
                if self.busy { "Running…" } else { "Replay" },
                false,
                cx,
            ))
            .child(button(
                "v",
                if self.original.is_some() {
                    "Return"
                } else {
                    "View replay"
                },
                false,
                cx,
            ));
        let modes = bar()
            .child(button("a", "Actual", self.mode == Mode::Actual, cx))
            .child(button("s", "Before + after", self.mode == Mode::Pair, cx))
            .child(button("b", "Baseline", self.mode == Mode::Baseline, cx))
            .child(button("d", "Difference", self.mode == Mode::Diff, cx))
            .child(button("t", "State", self.details, cx))
            .child(label(self.pixel.clone(), MINT).flex_1())
            .child(button("-", "−", false, cx))
            .child(button("0", "Fit", false, cx))
            .child(button("=", "+", false, cx))
            .child(label(format!("{}×", self.zoom), MUTED));
        let actual = p
            .and_then(|p| p.frame.as_ref())
            .map(|s| format!("Actual    {}", s.strip_prefix("frames/").unwrap_or(s)))
            .unwrap_or_else(|| "No scene after close".into());
        let mut stage = div()
            .id("panel")
            .flex()
            .flex_1()
            .min_h_0()
            .gap(raw(8.))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|r, e: &MouseDownEvent, _, _| r.panning = Some(e.position)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|r, _, _, _| r.panning = None),
            )
            .on_scroll(cx.listener(|r, e: &ScrollEvent, w, cx| {
                r.invoke(
                    if e.delta.pixel_delta(raw(20.)).y > raw(0.) {
                        "="
                    } else {
                        "-"
                    },
                    w,
                    cx,
                )
            }))
            .on_mouse_move(cx.listener(|r, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) && r.zoom > 1. {
                    if let Some(old) = r.panning.replace(e.position) {
                        r.offset += e.position - old;
                    }
                } else {
                    r.panning = None
                }
                let at = e.position;
                r.pixel = match r.mode {
                    Mode::Baseline => r.baseline.pixel(at),
                    Mode::Diff => r.diff.pixel(at),
                    Mode::Pair => r.before.pixel(at).or_else(|| r.actual.pixel(at)),
                    Mode::Actual => r.actual.pixel(at),
                }
                .unwrap_or_default();
                cx.notify()
            }));
        for p in [&self.before, &self.actual, &self.baseline, &self.diff] {
            p.bounds.set(None)
        }
        let show = |image, name: &str| panel(image, name, self.zoom, self.offset);
        stage = match self.mode {
            Mode::Actual => stage.child(show(&self.actual, &actual)),
            Mode::Pair => stage
                .child(show(&self.before, "Before   ·   previous frame"))
                .child(show(&self.actual, &actual)),
            Mode::Baseline => stage.child(show(&self.baseline, "Explicitly approved reference")),
            Mode::Diff => {
                let other = if self.baseline.image.is_some() {
                    "approved baseline"
                } else {
                    "previous frame"
                };
                let msg = self
                    .changes
                    .map_or("No comparison available".to_owned(), |n| {
                        format!(
                            "Actual vs {other}   ·   {n} pixels differ   ·   maximum RGBA delta"
                        )
                    });
                stage.child(show(&self.diff, &msg))
            }
        };
        if self.details {
            stage = stage.child(
                div()
                    .id("details")
                    .overflow_y_scroll()
                    .bg(rgb(CARD))
                    .w(raw(348.))
                    .p(raw(10.))
                    .child(serde_json::to_string_pretty(&p.map(|p| &p.state)).unwrap()),
            );
        }
        let mut facts = div()
            .id("facts")
            .flex_none()
            .h(raw(100.))
            .overflow_y_scroll()
            .p(raw(9.))
            .rounded(raw(5.))
            .bg(rgb(CARD))
            .child(div().child(format!("Scenario goal   ·   {}", rec.case.expected)));
        if let Some(reason) = &rec.error {
            facts = facts.child(div().text_color(rgb(GOLD)).child(reason.clone()));
        }
        if let Some(p) = p {
            if !p.current {
                facts = facts.child(label(
                    "Registry changed. Rerun this case before deciding.",
                    GOLD,
                ));
            }
            if p.checks.as_array().is_some_and(Vec::is_empty) {
                facts = facts.child(label("Intermediate visual checkpoint", MUTED));
            }
            for c in p.checks.as_array().unwrap() {
                let want = if c["expected"].is_null()
                    && matches!(c["op"].as_str(), Some("same" | "changed" | "<" | ">"))
                {
                    &c["previous"]
                } else {
                    &c["expected"]
                };
                facts = facts.child(
                    div()
                        .text_color(rgb(if c["pass"] == true { MINT } else { RED }))
                        .child(format!(
                            "{}    {} {} {}     observed {}",
                            if c["pass"] == true { "PASS" } else { "FAIL" },
                            c["field"].as_str().unwrap(),
                            c["op"].as_str().unwrap(),
                            want,
                            c["observed"]
                        )),
                );
            }
        }
        let decision = bar()
            .child(field(&self.note, w, cx).flex_1())
            .child(button("o", "OK", review == "ok", cx))
            .child(button("i", "Issue", review == "issue", cx))
            .child(button("u", "Reopen", false, cx))
            .child(button(
                "ctrl-b",
                if self.armed {
                    "Confirm baseline"
                } else {
                    "Approve baseline"
                },
                self.armed,
                cx,
            ));
        let footer = if self.info.is_empty() {
            "↑ ↓ cases     ← → steps     Space playback     N annotate     Wheel zoom     Drag pan     T observed state"
        } else {
            &self.info
        };
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(raw(8.))
            .p(raw(12.))
            .child(meta)
            .child(about)
            .child(controls)
            .child(modes)
            .child(stage)
            .child(facts)
            .child(decision)
            .child(label(
                footer.to_string(),
                if self.info.is_empty() { MUTED } else { GOLD },
            ));
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(rgb(BG))
            .text_color(rgb(INK))
            .font_family("IBM Plex Sans")
            .text_size(raw(13.))
            .line_height(raw(18.))
            .on_key_down(cx.listener(|r, e: &KeyDownEvent, w, cx| {
                let key = skin::stroke(e);
                if (r.focus.is_focused(w) || key == "ctrl-f")
                    && (!e.is_held || matches!(key.as_str(), "up" | "down" | "left" | "right"))
                {
                    r.invoke(&key, w, cx)
                }
            }))
            .child(sidebar)
            .child(body)
            .when(self.busy, |body|body.child(
                div().absolute().inset_0().occlude().bg(rgb(BG)).flex().flex_col().p(raw(18.)).gap(raw(10.))
                .child(label(format!("LIVE REPLAY    /    {}    /    {}",rec.display.id,rec.case.id),MINT).text_size(raw(16.)))
                .child(panel(&self.live, &self.live_text, 1., Point::default()))
                .child(label(rec.case.expected.clone(), INK))
                .child(label("Fresh GPUI captures appear as the scenario runs. Press V after playback to inspect or annotate this run.",MUTED))
            ))
    }
}

pub(super) async fn exercise(win: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    let dir = cx.update_window(win, |v, _, cx| {
        v.downcast::<Review>()
            .unwrap()
            .read(cx)
            .book
            .path
            .join("review-test")
    })?;
    fs::create_dir_all(&dir)?;
    let mut driver = Driver::Native(cx);
    driver.resize(win, size(raw(1440.), raw(920.))).await?;
    for (name, keys) in [
        ("open", ""),
        ("filter", "ctrl-f type-query enter"),
        ("clear", "ctrl-f escape"),
        ("step", "right s"),
        ("diff", "d"),
        ("zoom", "a ="),
        ("inspect", "pointer"),
        ("approval-guard", "0 ctrl-b ctrl-b"),
        ("decision", "o"),
        ("baseline", "ctrl-b ctrl-b b"),
        ("compare", "d"),
        ("observed", "a t"),
        ("play", "t home space"),
        ("reset", "home"),
        ("live", "r"),
        ("replay", ""),
        ("view", "v"),
        ("return", "v"),
        ("note", "n type-note enter i"),
        ("reopen", "u"),
    ] {
        for key in keys.split_whitespace() {
            if key.starts_with("type-") {
                use gpui::InputHandler;
                driver.update(win, |w, cx| -> Result<()> {
                    w.refresh();
                    w.draw(cx).clear(cx);
                    let q = if key == "type-query" {
                        w.root::<Review>()
                            .flatten()
                            .context("review")?
                            .read(cx)
                            .rec()
                            .case
                            .id
                            .clone()
                    } else {
                        "Test note".into()
                    };
                    INPUT
                        .take()
                        .context("missing input handler")?
                        .replace_text_in_range(None, &q, w, cx);
                    Ok(())
                })??;
                continue;
            }
            if key == "pointer" {
                driver.update(win, |w, cx| {
                    w.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: point(raw(800.), raw(375.)),
                            pressed_button: None,
                            modifiers: Default::default(),
                        }),
                        cx,
                    )
                })?;
                continue;
            }
            for event in runner::key(key, false)? {
                driver.update(win, |w, cx| w.dispatch_event(event, cx))?;
            }
            driver.pump(5).await;
        }
        if name == "play" {
            driver.pump(850).await;
        }
        if name == "live" {
            for _ in 0..300 {
                if driver.update(win, |w, cx| {
                    w.root::<Review>()
                        .unwrap()
                        .expect("review window")
                        .read(cx)
                        .live_count
                        > 0
                })? {
                    break;
                }
                driver.pump(30).await;
            }
        }
        if name == "replay" {
            for _ in 0..300 {
                if !driver.update(win, |w, cx| {
                    w.root::<Review>()
                        .unwrap()
                        .expect("review window")
                        .read(cx)
                        .busy
                })? {
                    break;
                }
                driver.pump(100).await;
            }
        }
        let frame = driver.update(win, |w, cx| -> Result<_> {
            w.refresh();
            w.draw(cx).clear(cx);
            let entity = w.root::<Review>().unwrap().expect("review window");
            let r = entity.read(cx);
            let p = &r.rec().points[r.step];
            match name {
                "filter" => ensure!(
                    r.query.read(cx).text == r.rec().case.id && !r.filtered.is_empty(),
                    "filter did not select a case"
                ),
                "clear" => ensure!(
                    r.query.read(cx).text.is_empty() && r.filtered.len() == r.book.records.len(),
                    "clear filter"
                ),
                "step" => ensure!(r.step == 1 && r.mode == Mode::Pair, "step failed"),
                "diff" => ensure!(r.changes.is_some(), "comparison unavailable"),
                "zoom" => ensure!(r.zoom == 2., "zoom failed"),
                "inspect" => ensure!(r.pixel.contains('#'), "pixel inspector failed"),
                "approval-guard" => ensure!(p.baseline.is_none(), "unreviewed approval"),
                "decision" => ensure!(
                    p.status() == "ok" && p.baseline.is_none(),
                    "review conflated with approval"
                ),
                "baseline" => ensure!(p.baseline_state() == "approved", "approval failed"),
                "compare" => ensure!(r.changes == Some(0), "baseline mismatch"),
                "observed" => ensure!(r.details, "details panel"),
                "play" => ensure!(r.step > 0, "playback did not advance"),
                "reset" => ensure!(r.step == 0 && !r.playing, "reset failed"),
                "live" => ensure!(
                    r.busy && r.live_count >= 1 && r.live.image.is_some(),
                    "missing live frame"
                ),
                "replay" => ensure!(
                    r.live_count == r.rec().points.len()
                        && !r.busy
                        && r.info.starts_with("Replay "),
                    "isolated replay failed: {}",
                    r.info
                ),
                "view" => ensure!(
                    r.original.is_some() && r.book.run.starts_with("replay-"),
                    "open replay"
                ),
                "return" => ensure!(r.original.is_none(), "return to previous set"),
                "note" => ensure!(
                    p.status() == "issue"
                        && p.decision.as_ref().is_some_and(|d| d.note == "Test note"),
                    "issue annotation"
                ),
                "reopen" => ensure!(p.status() == "pending", "reopen review"),
                _ => {}
            }
            w.render_to_image()
        })??;
        ensure!(
            frame.width() >= 1060
                && frame.height() >= 720
                && frame.pixels().any(|a| a != frame.get_pixel(0, 0)),
            "empty reviewer scene"
        );
        runner::encode(frame, &dir.join(format!("{name}.png")))?;
        println!("reviewer {name} passed");
    }
    Ok(())
}
