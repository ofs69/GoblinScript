//! Construct the normal root or the single-screen shell used by CLI/API calls.
use super::*;
use serde_json::{json, Value};

/// Compare the inside edges of framed controls in device pixels. In
/// particular a one-pixel error can be less than one layout unit.
fn alignment(scale: f32) -> Value {
    BOUNDS.with_borrow(|b| {
        let same = |ids: &[&str], measure: fn(&[f32; 8]) -> f32| {
            let first = b.get(ids[0])?;
            Some(ids.iter().all(|id| b.get(*id).is_some_and(|r|
                (measure(r) * scale).round() == (measure(first) * scale).round())))
        };
        let right = |r: &[f32; 8]| r[0] + r[2];
        let height = |r: &[f32; 8]| r[3];
        let twice_center = |r: &[f32; 8]| 2. * r[0] + r[2];
        // The scroll content moves. Its clip stays at the viewport edges.
        let fills_list = |first: &str, last: &str| {
            let list = b.get("model-list")?;
            let first = b.get(first)?;
            let last = b.get(last)?;
            let top = first[1] - list[5];
            let bottom = list[7] - last[1] - last[3];
            Some((top * scale).round() == 0. && (bottom * scale).round() == 0.)
        };
        let style = ["model", "intensity-more", "depth", "stillness", "cutsmooth", "filler"];
        json!({
            "style": same(&style, right) == Some(true) && same(&style, height) == Some(true),
            "videos": same(&["model", "start"], right),
            "aim": same(&["layout", "proj", "done"], right) == Some(true)
                && same(&["layout", "proj", "burst"], height) == Some(true),
            "settings": same(&["lang", "audio", "volume", "zoom", "opening", "animation", "files"], height),
            "storage": same(&["files-card", "keep"], twice_center),
            "picker": same(&["model", "model-list"], twice_center),
            "first_page": fills_list("model-0", "model-7"),
            "last_page": fills_list("model-4", "model-11"),
        })
    })
}

pub enum Target {
    Main(Entity<Root>),
    Editor(Entity<bench::Bench>),
    Crop(Entity<super::super::crop::Crop>),
    Aim(Entity<aim::AimView>),
}

// The normal CLI/API waits on a worker thread. Only window creation changes:
// the ask() closure mounts in an isolated GPUI window with a measured viewport.
type Mount = Box<dyn FnOnce(&mut Window, &mut App) -> chrome::Shell + Send>;
thread_local! {
    static HOST:RefCell<Option<mpsc::Sender<Mount>>>=const{RefCell::new(None)};
    static ANSWER:RefCell<Option<mpsc::Receiver<Result<String>>>>=const{RefCell::new(None)};
}

pub(in crate::gui) fn post_shell(f: Mount) -> Result<()> {
    HOST.take()
        .context("missing isolated host")?
        .send(f)
        .map_err(|_| anyhow::anyhow!("isolated host disconnected"))
}
pub(super) fn answer() -> Result<()> {
    if let Some(rx) = ANSWER.take() {
        let value = rx.recv_timeout(Duration::from_secs(3))??;
        stub(&value);
        stub("answer");
    }
    Ok(())
}
fn shell(
    w: &mut Window,
    cx: &mut App,
    ask: impl FnOnce() -> Result<String> + Send + 'static,
) -> Result<Target> {
    let (tx, rx) = mpsc::channel::<Mount>();
    let (respond, listen) = mpsc::channel();
    std::thread::spawn(move || {
        HOST.replace(Some(tx));
        let _ = respond.send(ask());
    });
    let mount = rx
        .recv_timeout(Duration::from_secs(3))
        .context("standalone window request")?;
    let shell = mount(w, cx);
    let view = shell.view.clone();
    w.replace_root(cx, |_, _| shell);
    ANSWER.replace(Some(listen));
    if let Ok(v) = view.clone().downcast::<aim::AimView>() {
        return Ok(Target::Aim(v));
    }
    if let Ok(v) = view.clone().downcast::<super::super::crop::Crop>() {
        return Ok(Target::Crop(v));
    }
    Ok(Target::Editor(
        view.downcast::<bench::Bench>()
            .ok()
            .context("unexpected standalone view")?,
    ))
}

impl Target {
    pub fn new(w: &mut Window, cx: &mut App) -> Result<Self> {
        ANSWER.take();
        skin::set_zoom(wanted_zoom(w, cx), w);
        skin::put_behind(false);
        if has("standalone") && has("aim") {
            let clips = vec![clip(1), clip(2)];
            return shell(w, cx, move || {
                Ok(format!("clips-{}", super::super::aim(clips, 30.)?.len()))
            });
        }
        if has("standalone") && has("crop") {
            let ask = crop(1);
            return shell(w, cx, move || {
                Ok(match super::super::crop(ask)? {
                    cropedit::Answer::Edited(_) => "edited",
                    cropedit::Answer::Keep => "keep",
                    cropedit::Answer::Park => "park",
                }
                .into())
            });
        }
        let mut cli = Cli::try_parse_from(["goblinscript"])?;
        cli.keep_cache = has("kept");
        cli.force = has("force");
        cli.no_autocrop = has("nocrop");
        cli.no_crop_edit = has("noedit");
        cli.mute = has("muted");
        cli.quiet = has("quiet");
        let (_, params, music) = window_preferences(&cli, Params::default());
        let cache = work().join("queue");
        fs::create_dir_all(&cache)?;
        let engine = Engine::lab(cli.clone(), cache, params);
        if has("standalone") && has("bench") {
            let held: Vec<_> = engine
                .jobs()
                .iter()
                .map(|j| j.script.held.clone())
                .collect();
            let b = engine.bundle().context("no synthetic bundle")?;
            let api = has("api");
            return shell(w, cx, move || {
                let p = Params::default();
                if api {
                    super::super::bench(
                        &held[0],
                        &b,
                        &p,
                        Arc::new(|_| {
                            stub("moved");
                        }),
                    )?;
                    Ok("returned".into())
                } else {
                    Ok(format!(
                        "accepted-{}",
                        super::super::review(&held, &b, &p)?.len()
                    ))
                }
            });
        }
        let dropped = if has("launch") {
            vec![library().join("sample-01.mp4")]
        } else {
            vec![]
        };
        let (probe, _wait) = mpsc::channel();
        let root = w.replace_root(cx, |w, cx| Root::new(engine, &cli, dropped, music, Some(probe), w, cx));
        root.update(cx, |r, cx| {
            if has("bench") {
                r.open_bench(1, w, cx)
            }
            if has("crop") {
                r.open_crop(1, w, cx)
            }
            if has("aim") {
                r.open_aim(1, w, cx)
            }
            if has("board") {
                r.go(Place::Board, w, cx)
            }
        });
        Ok(Self::Main(root))
    }
    pub fn event(&self, name: &str, cx: &mut App) -> Result<()> {
        let Self::Main(r) = self else {
            anyhow::bail!("No queue in a standalone window")
        };
        r.read(cx).engine.lab_event(name)
    }
    pub fn tick(&self, w: &mut Window, cx: &mut App) {
        match self {
            Self::Main(r) => r.update(cx, |r, cx| {
                r.engine.lab_cache();
                r.poll(w, cx);
                r.den.update(cx, |d, cx| d.lab_tick(cx));
                r.board.update(cx, |b, cx| b.lab_tick(cx));
                if let Some(b) = &r.bench {
                    b.update(cx, |b, cx| b.lab_tick(w, cx));
                }
                if let Some(a) = &r.aim {
                    a.update(cx, |a, cx| a.lab_tick(w, cx));
                }
            }),
            Self::Aim(a) => a.update(cx, |a, cx| a.lab_tick(w, cx)),
            Self::Editor(b) => b.update(cx, |b, cx| b.lab_tick(w, cx)),
            Self::Crop(_) => {}
        }
    }
    pub fn state(&self, w: &Window, cx: &App) -> Value {
        let set = Settings::load();
        let mut v = json!({"focus":focus(w,cx),"closed":false,"time_ms":ms(),"lang":crate::lang::active(),"clip":clipboard(),
            "settings": {"lang":set.lang,"muted":set.muted,"music":set.music,"volume":set.volume,"keep":format!("{:?}",set.keep),
                "favorite":set.favorite_model,"animation":set.animate_3d,"tray":set.tray},
            "stage":stage::lab_live(),"poster":BOUNDS.with_borrow(|b|b.contains_key("no-3d")),"named":above("playing","no-3d"),
            "width":f32::from(w.viewport_size().width),"height":f32::from(w.viewport_size().height),
            "scale":w.scale_factor(),"appearance":format!("{:?}",w.appearance()),"motion":!cx.reduce_motion(),
            "calls":calls(),"zoom":skin::zoom(),"want":set.zoom,"opening":set.opening,"ride":stage::lab_ride(),"busy":stage::lab_work().0,"moon":stage::lab_work().1,"toil":stage::lab_work().2,
            "cover":player::covered(),"persisted":set.covered,"volume":sound::volume(),"gaze":stage::lab_gaze(),
            "audio":format!("{:?}",sound::audio_mode()),"track":sound::playing(),"tooltip":TOOLTIP.with_borrow(Clone::clone)
        });
        if w.is_a11y_active() {
            if let Some(raw) = w.debug_a11y_tree_json() {
                let tree: Value = serde_json::from_str(&raw).expect("GPUI accessibility JSON");
                let nodes:Vec<_>=tree["nodes"].as_object().into_iter().flatten().map(|(_,n)|json!({
                    "element":n["element_id"], "role":n["aria"]["role"], "label":n["aria"]["label"]
                })).collect();
                let named = nodes
                    .iter()
                    .filter(|n| {
                        matches!(
                            n["role"].as_str(),
                            Some(
                                "Button"
                                    | "CheckBox"
                                    | "RadioButton"
                                    | "Slider"
                                    | "Tab"
                                    | "MenuItem"
                            )
                        ) && n["label"].as_str().is_some_and(|s| !s.is_empty())
                    })
                    .count();
                v["a11y"] = json!({"nodes":nodes,"count":tree["frame"]["node_count"],"tab_stops":tree["frame"]["tab_stop_count"],
                    "named_controls":named});
            }
        }
        match self {
            Self::Main(root) => {
                let r = root.read(cx);
                let jobs = r.engine.jobs();
                let phases: Vec<_> = jobs.iter().map(|j| j.phase()).collect();
                let ids: Vec<_> = jobs.iter().map(|j| j.id).collect();
                v["queue"] = json!({"n":jobs.len(),"phases":phases,"ids":ids,"held":r.engine.held(),"stop":r.engine.lab_stopped(),
                    "keep":format!("{:?}",r.engine.keep()),"sick":r.engine.sick().is_some(),"house":r.engine.params()==Params::default(),
                    "aim":jobs.first().and_then(|j| j.st.lock().unwrap().cfg.clone()),
                    "cache": r.engine.lab_lots(), "up": r.engine.bundle().is_some(),
                    "ready": jobs.iter().map(|j|j.script.held.lock().unwrap().is_some()).collect::<Vec<_>>(),
                    "opts":jobs.first().map(|j| j.st.lock().unwrap().opts.clone())});
                v["root"] = json!({"focus":r.focus.is_focused(w),"menu":r.menu,"help":r.help,"leaving":r.leaving,
                    "files":r.files.is_some(),"expanded":r.files.as_ref().and_then(|f|f.open).map(|k|format!("{k:?}")),
                    "going":r.files.as_ref().is_some_and(|f| f.going),"stuck":r.files.as_ref().map(|f|f.stuck),
                    "confirm":r.files.as_ref().is_some_and(|f|f.sure.is_some()),
                    "splash":r.splash.is_some(),"landing":r.landing.is_some(),"probe_waiting":r.probe.is_some(),
                    "toast":r.toast.as_ref().map(|t|t.0.to_string())});
                v["place"] = json!(match r.place {
                    Place::Den => "den",
                    Place::Board => "board",
                    Place::Bench => "bench",
                    Place::Aim(_) => "aim",
                    Place::Crop(_) => "crop",
                });
                v["den"] = r.den.read(cx).lab_state(w, cx);
                v["board"] = r.board.read(cx).lab_state(w);
                if let Some(b) = &r.bench {
                    v["bench"] = b.read(cx).lab_state(w);
                }
                if let Some(a) = &r.aim {
                    v["aim"] = a.read(cx).lab_state(w);
                }
                if let Some(c) = &r.crop {
                    v["crop"] = c.read(cx).lab_state(w);
                }
            }
            Self::Editor(b) => {
                v["place"] = json!("bench");
                v["bench"] = b.read(cx).lab_state(w);
            }
            Self::Crop(c) => {
                v["place"] = json!("crop");
                v["crop"] = c.read(cx).lab_state(w);
            }
            Self::Aim(a) => {
                v["place"] = json!("aim");
                v["aim"] = a.read(cx).lab_state(w);
            }
        }
        v["aligned"] = alignment(w.scale_factor());
        if v["place"] == "bench" {
            BOUNDS.with_borrow(|b| {
                v["bench"]["near"] = json!(b.contains_key("near"));
                v["bench"]["transport"] = json!(["play", "speed", "travel", "points"].map(|id| b.get(id).copied()));
            });
        }
        if v["place"] == "crop" {
            // The scrub bar ends at the shot panel. Keep the entire toggle
            // to the left of both the panel and its acceptance button.
            let gap = BOUNDS.with_borrow(|b| {
                let shape = b.get("shape")?;
                let bar = b.get("scrub")?;
                Some((bar[0] + bar[2]).min(b.get("done")?[0]) - (shape[0] + shape[2]))
            });
            v["crop"]["shape_gap"] = json!(gap);
            v["crop"]["one_row"] = json!(BOUNDS.with_borrow(|b| {
                let play = b.get("play")?;
                let y = play[1] + play[3] / 2.;
                Some(["split", "undo", "loop", "goblin", "shape"].iter()
                    .all(|id| b.get(*id).is_some_and(|r| (r[1] + r[3] / 2. - y).abs() <= 1.)))
            }));
        }
        if v["place"] == "aim" {
            let fits = BOUNDS.with_borrow(|b| {
                let label = b.get("past-edge")?;
                let bar = b.get("scrub")?;
                let view = b.get("viewport")?;
                Some(
                    label[0] >= bar[0]
                        && label[0] + label[2] <= bar[0] + bar[2]
                        && label[1] >= view[1] + view[3]
                        && label[1] + label[3] <= bar[1],
                )
            });
            v["aim"]["warning_fits"] = json!(fits);
            v["aim"]["one_row"] = json!(BOUNDS.with_borrow(|b| {
                let y = b.get("burst")?[1];
                Some(["split", "join", "undo", "in", "out", "clear", "proof"].iter()
                    .all(|id| b.get(*id).is_some_and(|r| (r[1] - y).abs() < 1.)))
            }));
        }
        v
    }
}
