use super::*;
use gpui::{FileDropEvent, KeyUpEvent, Keystroke, Modifiers, Point, ScrollDelta, ScrollEvent};
use image::ImageEncoder;
use std::io::Write;
use std::time::Instant as Wall;

fn draw(w: &mut Window, cx: &mut App) {
    BOUNDS.with_borrow_mut(|b| b.clear());
    ORDER.with_borrow_mut(|o| o.clear());
    TOOLTIP.replace(None);
    INPUT.replace(None);
    w.refresh();
    w.draw(cx).clear(cx);
}

fn save(frame: image::RgbaImage) -> Result<String> {
    let name = format!(
        "frames/{}-{}x{}.png",
        blake3::hash(&frame).to_hex(),
        frame.width(),
        frame.height()
    );
    let path = home().join(&name);
    if !path.exists() {
        let tmp = work().join("frame.png");
        encode(frame, &tmp)?;
        fs::rename(tmp, path)?;
    }
    Ok(name)
}

pub(super) fn encode(frame: image::RgbaImage, path: &Path) -> Result<()> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut file = std::io::BufWriter::new(fs::File::create(path)?);
    PngEncoder::new_with_quality(&mut file, CompressionType::Fast, FilterType::Sub).write_image(
        &frame,
        frame.width(),
        frame.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    file.flush()?;
    Ok(())
}

pub(super) fn key(k: &str, held: bool) -> Result<Vec<PlatformInput>> {
    let mut modifiers = Modifiers::default();
    let mut name = k;
    let mut altgr = false;
    while let Some((m, rest)) = name.split_once('-') {
        match m {
            "ctrl" => modifiers.control = true,
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            // as Windows reports it
            "altgr" => (modifiers.control, modifiers.alt, altgr) = (true, true, true),
            _ => break,
        }
        name = rest;
    }
    ensure!(!name.is_empty(), "empty keystroke");
    let keystroke = Keystroke {
        key: name.into(),
        modifiers,
        key_char: (name.len() == 1 && (altgr || !modifiers.control)).then(|| name.into()),
    };
    Ok(vec![
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: held,
            prefer_character_input: altgr,
        }),
        PlatformInput::KeyUp(KeyUpEvent { keystroke }),
    ])
}
type Pt = Point<Pixels>;
fn motion(
    position: Pt,
    pressed_button: Option<MouseButton>,
    modifiers: Modifiers,
) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button,
        modifiers,
    })
}
fn scroll(position: Pt, delta: f32) -> PlatformInput {
    PlatformInput::Scroll(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(raw(0.), raw(delta))),
        ..Default::default()
    })
}
fn pointer(op: &str, position: Pt, arg: f32) -> Result<Vec<PlatformInput>> {
    let button = if op == "right" {
        MouseButton::Right
    } else if op.starts_with("mid") {
        MouseButton::Middle
    } else {
        MouseButton::Left
    };
    let modifiers = Modifiers {
        shift: op.starts_with("shift"),
        control: op == "ctrl",
        ..Default::default()
    };
    let click_count = if op == "double" { 2 } else { 1 };
    let down = PlatformInput::MouseDown(MouseDownEvent {
        button,
        position,
        modifiers,
        click_count,
        ..Default::default()
    });
    let up = PlatformInput::MouseUp(MouseUpEvent {
        button,
        position,
        modifiers,
        click_count,
    });
    let hover = motion(position, None, modifiers);
    Ok(match op {
        "click" | "right" | "double" | "shift" | "ctrl" => vec![hover, down, up],
        "press" | "midpress" => vec![hover, down],
        "hover" => vec![hover],
        "drag" | "shiftdrag" | "middrag" => vec![motion(position, Some(button), modifiers)],
        "release" | "midrelease" => vec![up],
        "wheel" => vec![hover, scroll(position, arg)],
        _ => anyhow::bail!("unknown pointer action {op}"),
    })
}

pub(super) fn check(state: &Value, previous: &Value, check: &(String, String, Value)) -> Value {
    let (path, op, want) = check;
    let pointer = format!("/{}", path.replace('.', "/"));
    let got = state.pointer(&pointer);
    let was = previous.pointer(&pointer);
    let equal = |a: &Value, b: &Value| {
        a == b
            || a.as_f64()
                .zip(b.as_f64())
                .is_some_and(|(x, y)| (x - y).abs() < 0.0001)
    };
    let pass = got.is_some_and(|v| match op.as_str() {
        "=" => equal(v, want),
        "!=" => !equal(v, want),
        "changed" => was.is_some_and(|p| !equal(v, p)),
        "same" => was.is_some_and(|p| equal(v, p)),
        ">" | "<" | ">=" | "<=" => v
            .as_f64()
            .zip(want.as_f64().or_else(|| was?.as_f64()))
            .is_some_and(|(x, y)| match op.as_str() {
                ">" => x > y,
                "<" => x < y,
                ">=" => x >= y,
                _ => x <= y,
            }),
        "contains" => {
            v.as_array().is_some_and(|a| a.contains(want))
                || v.as_str()
                    .zip(want.as_str())
                    .is_some_and(|(s, w)| s.contains(w))
        }
        "len" => v
            .as_array()
            .is_some_and(|a| Some(a.len() as u64) == want.as_u64()),
        "set" => !v.is_null(),
        _ => false,
    });
    json!({"field":path,"op":op,"expected":want,"observed":got,"missing":got.is_none(),"previous":was,"pass":pass})
}

#[derive(Default)]
struct Outcome {
    failures: usize,
    steps: Vec<Value>,
    attempted: Vec<Value>,
}

struct Run<'a, 'b> {
    driver: &'a mut Driver<'b>,
    win: AnyWindowHandle,
    target: Target,
    audit: bool,
    trace: Vec<Value>,
    display: Display,
    /// Where the pointer of the case is.
    pointer: Option<Pt>,
}

impl Run<'_, '_> {
    fn event(&mut self, e: PlatformInput) -> Result<()> {
        if self.audit {
            self.trace.push(json!(
                format!("{e:?}").replace(format!("{:?}", work()).trim_matches('"'), "<fixture>")
            ));
        }
        self.pointer = match &e {
            PlatformInput::MouseMove(m) => Some(m.position),
            PlatformInput::FileDrop(_) => None,
            _ => self.pointer,
        };
        self.driver
            .update(self.win, |w, cx| w.dispatch_event(e, cx))?;
        Ok(())
    }
    async fn settle(&mut self) -> Result<()> {
        self.driver.pump(1).await;
        self.driver
            .update(self.win, |w, cx| self.target.tick(w, cx))?;
        self.driver.update(self.win, draw)?;
        Ok(())
    }
    async fn locate(&mut self, selector: &str, x: f32, y: f32, drag: bool) -> Result<Pt> {
        for _ in 0..15 {
            let bounds = BOUNDS.with_borrow(|b| b.get(selector).copied());
            let Some([l, t, width, height, cl, ct, cr, cb]) = bounds else {
                anyhow::bail!("selector {selector} not rendered")
            };
            let p = point(raw(l + x * width), raw(t + y * height));
            let (px, py) = (f32::from(p.x), f32::from(p.y));
            if drag || (px >= cl && px < cr && py >= ct && py < cb) {
                return Ok(p);
            }
            // Reach a clipped control using the same wheel route as a user.
            ensure!(ct < cb && cl < cr, "empty content mask for {selector}");
            let port = point(raw(px.clamp(cl, cr - 0.1)), raw((ct + cb) / 2.));
            self.event(motion(port, None, Modifiers::default()))?;
            self.event(scroll(port, ((ct + cb) / 2. - py).clamp(-400., 400.)))?;
            self.settle().await?;
        }
        anyhow::bail!("could not scroll {selector} into its clip")
    }
    fn park_pointer(&mut self) -> Result<()> {
        self.event(motion(
            point(raw(-8.), raw(-8.)),
            None,
            Modifiers::default(),
        ))
    }
    async fn input(&mut self, input: &str) -> Result<()> {
        let mut words = input.split(':');
        let op = words.next().unwrap();
        let arg = words.next().unwrap_or("");
        match op {
            // A native window can inherit an arbitrary hover at creation.
            // Set only GPUI's pointer, before the first observed frame.
            "start" => self.park_pointer()?,
            "reopen" => {
                ensure!(
                    !self.alive() && has("reopen"),
                    "reopen requires a closed fixture"
                );
                cancel::reset();
                stage::lab_reset();
                demo::lab_reset();
                let saved = Settings::load();
                ensure!(saved.window.is_some(), "no saved window");
                crate::lang::set(saved.lang.as_deref().context("missing saved language")?);
                let last = match self.driver {
                    Driver::Native(cx) => cx.update(|cx| place(cx)),
                    Driver::Wgpu(cx) => cx.update(|cx| place(cx)),
                };
                let mut d = self.display.clone();
                d.width = f32::from(last.size.width).round() as u32;
                d.height = f32::from(last.size.height).round() as u32;
                self.trace
                    .push(json!(format!("GPUI reopen {}x{}", d.width, d.height)));
                self.win = self.driver.open(&d).await?;
                self.target = self.driver.update(self.win, Target::new)??;
                self.park_pointer()?;
            }
            "request-close" => {
                self.trace.push(json!("VisualTestContext::simulate_close"));
                let accepted = self.driver.visual(self.win)?.simulate_close();
                if accepted {
                    self.driver.close(self.win);
                }
            }
            "reader" => {
                self.trace.push(json!(
                    "VisualTestContext::simulate_accessibility_activation"
                ));
                self.driver
                    .visual(self.win)?
                    .simulate_accessibility_activation();
            }
            // The platform makes text of a key only when nobody took the key.
            // What is on no key comes from an input method, without one.
            "text" => {
                use gpui::InputHandler;
                let arg = input.split_once(':').map_or("", |(_, text)| text);
                let mut handler = INPUT.take().context("no focused GPUI input handler")?;
                self.trace.push(json!(input));
                for c in arg.chars() {
                    let typed = c.to_string();
                    let went_on = !c.is_ascii() || {
                        let keystroke = Keystroke {
                            key: if c == ' ' { "space".into() } else { typed.to_lowercase() },
                            modifiers: Modifiers { shift: c.is_ascii_uppercase(), ..Default::default() },
                            key_char: Some(typed.clone()),
                        };
                        let down = PlatformInput::KeyDown(KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
                        self.driver.update(self.win, |w, cx| w.dispatch_event(down, cx))?.propagate
                    };
                    if went_on {
                        self.driver.update(self.win, |w, cx| handler.replace_text_in_range(None, &typed, w, cx))?;
                    }
                }
            }
            "compose" | "unmark" => {
                use gpui::InputHandler;
                let arg = input.split_once(':').map_or("", |(_, text)| text);
                let mut handler = INPUT.take().context("no focused GPUI input handler")?;
                self.trace.push(json!(input));
                self.driver.update(self.win, |w, cx| match op {
                    "compose" => handler.replace_and_mark_text_in_range(None, arg, None, w, cx),
                    _ => handler.unmark_text(w, cx),
                })?;
            }
            "native" => anyhow::bail!("OS-owned window action outside GPUI dispatch: {arg}"),
            "key" | "hold" => {
                let repeat = words.next().unwrap_or("1").parse::<usize>()?;
                ensure!(repeat <= 100, "too many keys");
                for i in 0..repeat {
                    for e in key(arg, op == "hold")? {
                        // A close on key-down can consume the whole window.
                        if matches!(e, PlatformInput::KeyUp(_)) && !self.alive() {
                            break;
                        }
                        self.event(e)?;
                    }
                    if i + 1 < repeat {
                        self.settle().await?;
                    }
                }
            }
            "worker" => {
                self.trace.push(json!(input));
                self.driver
                    .update(self.win, |_, cx| self.target.event(arg, cx))??;
            }
            "wait" => {
                let t = arg.parse()?;
                advance(t);
                self.driver.pump(t.min(900)).await;
                // GPUI takes the position of the real pointer whenever the
                // system says that the window has changed, which it may say late
                for _ in 0..3 {
                    let Some(p) = self.pointer.filter(|_| self.alive()) else { break };
                    self.settle().await?;
                    if self.driver.update(self.win, |w, _| w.mouse_position())? == p {
                        break;
                    }
                    self.event(motion(p, None, Modifiers::default()))?;
                    self.driver.pump(t.min(900)).await;
                }
            }
            "resize" => {
                let (a, b) = arg.split_once('x').context("resize needs WxH")?;
                self.trace.push(json!(input));
                self.driver
                    .resize(self.win, size(raw(a.parse()?), raw(b.parse()?)))
                    .await?;
            }
            "drop" => {
                let x = words.next().unwrap_or("0.5").parse::<f32>()?;
                let y = words.next().unwrap_or("0.5").parse::<f32>()?;
                let position = self.driver.update(self.win, |w, _| {
                    point(w.viewport_size().width * x, w.viewport_size().height * y)
                })?;
                let path = match arg {
                    "script" => work().join("compare.funscript"),
                    "badscript" => work().join("invalid.funscript"),
                    "invalid" => work().join("synthetic.log"),
                    "folder" => library(),
                    "video" | "cancel" => library().join("sample-03.mp4"),
                    _ => anyhow::bail!("unknown synthetic drop {arg}"),
                };
                let paths = ExternalPaths([path].into_iter().collect());
                for drop in [
                    FileDropEvent::Entered { position, paths },
                    FileDropEvent::Pending { position },
                    if arg == "cancel" {
                        FileDropEvent::Exited
                    } else {
                        FileDropEvent::Submit { position }
                    },
                    FileDropEvent::Ended,
                ] {
                    self.event(PlatformInput::FileDrop(drop))?;
                    self.settle().await?;
                }
            }
            _ => {
                if !cfg!(windows) && arg == "grip" && matches!(op, "double" | "right" | "drag") {
                    anyhow::bail!("GPUI TestWindow does not implement compositor actions");
                }
                if !cfg!(windows) && op == "click" && matches!(arg, "minimise" | "maximise") {
                    anyhow::bail!("GPUI TestWindow does not implement minimization or zoom");
                }
                let x = words.next().unwrap_or("0.5").parse()?;
                let y = words.next().unwrap_or("0.5").parse()?;
                let amount = words.next().unwrap_or("-120").parse()?;
                let selector = arg.strip_prefix('@').map(crate::lang::t).unwrap_or(arg);
                let p = self
                    .locate(
                        selector,
                        x,
                        y,
                        matches!(op, "drag" | "shiftdrag" | "release" | "middrag" | "midrelease"),
                    )
                    .await?;
                for e in pointer(op, p, amount)? {
                    self.event(e)?;
                }
            }
        }
        Ok(())
    }
    fn alive(&mut self) -> bool {
        self.driver.update(self.win, |_, _| ()).is_ok()
    }
    async fn observe(&mut self, step: &Step) -> Result<Value> {
        if !self.alive() {
            ensure!(
                step.checkpoint.is_none(),
                "window closed before visual checkpoint"
            );
            target::answer()?;
            return Ok(
                json!({"closed":true,"calls":calls(),"saved":Settings::load().window.is_some()}),
            );
        }
        // Resolve deferred focus, scroll anchoring and child notifications. Readiness
        // checks below describe pending work, never the expected test outcome.
        self.settle().await?;
        let start = Wall::now();
        let mut frames = 1;
        let mut state = loop {
            self.settle().await?;
            frames += 1;
            let state = self
                .driver
                .update(self.win, |w, cx| self.target.state(w, cx))?;
            let Some(reason) = pending(&state) else {
                break state;
            };
            ensure!(
                frames < 100 && start.elapsed() < Duration::from_secs(3),
                "frame readiness timeout: {reason}"
            );
            self.driver.pump(10).await;
        };
        if self.audit && step.input == "start" {
            state["text_system"] = json!(if cfg!(windows) {
                "DirectWrite"
            } else {
                "Cosmic Text"
            });
            state["gpu"] = self.driver.update(self.win, |w, _| {
                json!(w.gpu_specs().map(|g|json!({
                "device": g.device_name, "driver": g.driver_name, "software": g.is_software_emulated
            })))
            })?;
        }
        if state.get("queue").is_some() {
            ensure!(
                state["queue"]["cache"].is_array(),
                "missing fixture file census"
            );
        }
        ensure!(
            state["width"].as_f64().unwrap_or_default() > 0.
                && state["height"].as_f64().unwrap_or_default() > 0.,
            "empty viewport"
        );
        ensure!(
            BOUNDS.with_borrow(|b| !b.is_empty()),
            "no painted selectors"
        );
        state["ready"] = json!(true);
        Ok(state)
    }
    fn image(&mut self) -> Result<image::RgbaImage> {
        self.driver.update(self.win, |w, _| {
            let frame = w.render_to_image()?;
            let viewport = w.viewport_size();
            let dims = [viewport.width, viewport.height]
                .map(|d| (f32::from(d) * w.scale_factor()).round() as u32);
            ensure!(
                [frame.width(), frame.height()] == dims,
                "unexpected renderer dimensions {:?} vs {dims:?}",
                frame.dimensions()
            );
            ensure!(
                frame.pixels().any(|a| a != frame.get_pixel(0, 0)),
                "empty GPUI scene"
            );
            Ok(frame)
        })?
    }
    fn preview(&mut self, dir: &Path, mode: Quick, state: &Value) -> Result<()> {
        ensure!(state["closed"] != true, "the last action closed the window");
        let frame = self.image()?;
        println!(
            "{}  {}x{}  {}",
            state["place"].as_str().unwrap(),
            frame.width(),
            frame.height(),
            crate::lang::active()
        );
        if mode == Quick::Compare {
            let before = image::open(dir.join("before.png"))?.into_rgba8();
            let (delta, count) = evidence::difference(&before, &frame);
            println!("{count} changed pixels");
            if count > 0 {
                encode(delta, &dir.join("diff.png"))?;
            }
        } else {
            let targets = BOUNDS.with_borrow(|b| b.keys().cloned().collect::<Vec<_>>().join(" "));
            println!("Selectors  {targets}");
        }
        encode(frame, &dir.join("actual.png"))
    }
    async fn steps(&mut self, c: &Case, out: &mut Outcome, suite: &Suite) -> Result<()> {
        let mut prev = Value::Null;
        for (i, s) in c.steps.iter().enumerate() {
            self.trace.clear();
            if suite.through.is_some_and(|n| i > n) {
                anyhow::bail!("stopped after requested step")
            }
            let start = Wall::now();
            self.input(&s.input)
                .await
                .with_context(|| format!("step {i} {}", s.input))?;
            let v = self
                .observe(s)
                .await
                .with_context(|| format!("step {i} {}", s.input))?;
            let checks: Vec<_> = s.checks.iter().map(|q| check(&v, &prev, q)).collect();
            out.failures += checks.iter().filter(|q| q["pass"] == false).count();
            if let Some(mode) = suite.quick {
                if let Some(q) = checks.iter().find(|q| q["pass"] == false) {
                    println!(
                        "FAIL {}/{} step {i} {}  {} {} {}  got {}",
                        self.display.id,
                        c.id,
                        s.input,
                        q["field"].as_str().unwrap(),
                        q["op"].as_str().unwrap(),
                        if q["expected"].is_null() && q["op"] != "=" {
                            &q["previous"]
                        } else {
                            &q["expected"]
                        },
                        q["observed"]
                    );
                    if self.alive() {
                        let name = format!("{}-{}.png", self.display.id, c.id);
                        encode(self.image()?, &suite.path.join(name))?;
                    }
                    return Ok(());
                }
                if mode != Quick::Check && i + 1 == c.steps.len() {
                    self.preview(&suite.path, mode, &v)?;
                }
                prev = v;
                continue;
            }
            let frame = s
                .checkpoint
                .as_ref()
                .map(|_| save(self.image()?))
                .transpose()?;
            let boxes = if v["closed"] == true {
                json!({})
            } else {
                BOUNDS.with_borrow(|b| json!(b))
            };
            if suite.verbose {
                let message = LiveStep {
                    index: i,
                    input: s.input.clone(),
                    frame: frame.clone(),
                    checks: json!(checks),
                };
                println!("checkpoint {}", serde_json::to_string(&message)?);
            }
            out.steps.push(json!({"index":i,"input":s.input,"dispatched":self.trace,"state":v,"checks":checks,"bounds":boxes,
                "checkpoint":s.checkpoint,"frame":frame,"elapsed_ms":start.elapsed().as_millis()}));
            prev = v;
            self.trace.clear();
        }
        Ok(())
    }
}

impl Suite {
    async fn case(
        &self,
        driver: &mut Driver<'_>,
        d: &Display,
        c: &Case,
        outcome: &mut Outcome,
    ) -> Result<()> {
        SERIAL.fetch_add(1, Ordering::Relaxed);
        fs::create_dir(work())?;
        std::env::set_current_dir(work())?;
        reset(&c.fixture, &d.lang, d.zoom)?;
        driver.config(d);
        let win = driver.open(d).await?;
        let target = match driver.update(win, Target::new)? {
            Ok(v) => v,
            Err(e) => {
                driver.close(win);
                return Err(e);
            }
        };
        let mut run = Run {
            driver,
            win,
            target,
            audit: self.quick.is_none(),
            trace: vec![],
            display: d.clone(),
            pointer: None,
        };
        let result = run.steps(c, outcome, self).await;
        outcome.attempted = run.trace;
        run.driver.close(run.win);
        result
    }
    pub async fn run(self, driver: &mut Driver<'_>) -> Result<(usize, usize)> {
        let mut out = self
            .quick
            .is_none()
            .then(|| {
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.path.join("results.jsonl"))
            })
            .transpose()?;
        let (mut failed, mut blocked) = (0, 0);
        for (n, (d, c)) in self.rows.iter().enumerate() {
            if out.is_some() {
                println!("[{}/{}] {} {}", n + 1, self.rows.len(), d.id, c.id);
            }
            let mut outcome = Outcome::default();
            let result = self.case(driver, d, c, &mut outcome).await;
            let Outcome {
                failures,
                steps,
                attempted,
            } = outcome;
            let error = result.err().map(|e| format!("{e:#}"));
            let status = if error.is_some() {
                blocked += 1;
                "blocked"
            } else if failures > 0 {
                failed += 1;
                "fail"
            } else {
                "pass"
            };
            let Some(out) = out.as_mut() else {
                if let Some(e) = error {
                    ensure!(self.quick == Some(Quick::Check), "{e}");
                    println!("BLOCKED {}/{}  {e}", d.id, c.id);
                }
                continue;
            };
            if status != "pass" {
                println!("  {status}: {failures} failed checks, {error:?}");
            }
            let stopped = error.as_ref().and_then(|_| c.steps.get(steps.len()));
            let row = json!({"display":d.id,"id":c.id,"screen":c.screen,"status":status,
                "error":error,"stopped_at":stopped,"partial_trace":attempted,"steps":steps});
            serde_json::to_writer(&mut *out, &row)?;
            writeln!(out)?;
            out.flush()?;
        }
        Ok((failed, blocked))
    }
}

fn pending(v: &Value) -> Option<&'static str> {
    if v["root"]["going"] == true {
        return Some("storage worker");
    }
    if v["place"] == "bench" && !has("loading") && v["bench"]["actions"].is_null() && v["bench"]["error"].is_null() {
        return Some("style reply");
    }
    if v["place"] == "crop" && v["crop"]["frame"].is_null() && v["crop"]["error"].is_null() {
        return Some("crop preview");
    }
    if v["place"] == "aim" && v["aim"]["eye"] != true && v["aim"]["error"] != true {
        return Some("eye reply");
    }
    None
}
