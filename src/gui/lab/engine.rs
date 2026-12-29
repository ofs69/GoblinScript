// Included inside gui::engine for access to the idle queue and its worker boundary.
impl Engine {
    pub(super) fn lab(cli: Cli, root: PathBuf, params: style::Params) -> Engine {
        use super::lab::{self, has};
        use Phase::*;
        let engine = Engine::idle(cli, root, params);
        *engine.0.goblin.lock().unwrap() = if has("sick") {
            Goblin::Sick("Synthetic engine offline".into())
        } else if has("waking") {
            Goblin::Waking
        } else {
            let mut bundle = Bundle::lab();
            if has("models") {
                let packs = &mut Arc::make_mut(&mut bundle.file).packs;
                for i in 2..12 {
                    packs.insert(format!("Cedar-{i:02}"), serde_json::Value::Null);
                }
            }
            Goblin::Up(Arc::new(bundle))
        };
        if has("reopen") && engine.ledger().is_file() {
            engine.recall();
            return engine;
        }
        let phases = if has("mixed") {
            vec![
                Checking, Waiting, Working, NeedsAim, NeedsCrop, Ready, Skipped, Failed, Stopped,
            ]
        } else if has("batch") {
            vec![
                Failed, Failed, Skipped, Skipped, Stopped, Stopped, NeedsCrop, NeedsCrop,
            ]
        } else if has("bench") || has("ready") {
            vec![Ready, Ready]
        } else if has("crop") {
            vec![NeedsCrop, NeedsCrop]
        } else if has("aim") {
            vec![NeedsAim]
        } else if has("busy") || has("restore") {
            vec![Working, Waiting, Failed, Ready]
        } else if has("solo") {
            vec![Ready]
        } else if has("jobs") {
            vec![Waiting, Waiting, Waiting]
        } else if has("many") {
            vec![Waiting; 200]
        } else {
            vec![]
        };
        for (i, p) in phases.into_iter().enumerate() {
            let name = if has("long") && i == 0 {
                format!("{}-00.mp4", "Long-label-测试-".repeat(12))
            } else {
                format!("job-{i:02}.mp4")
            };
            let v = lab::library().join(name);
            let opts = Opts {
                overwrite: false,
                autocrop: true,
                crop_edit: true,
                vr: p == NeedsAim,
                model: "Atlas".into(),
            };
            let mut desk = Desk::new(style::Params::default(), "Atlas");
            desk.at_ms = 4000.;
            if has("edited") {
                desk.take.edits.cuts.push(1200);
            }
            if has("versus") || has("trial") {
                desk.rival = super::desk::Rival::Model("Birch".into());
            }
            let job = engine.make(v, p, opts, desk);
            let mut s = job.st.lock().unwrap();
            s.batch = 1;
            s.dur_ms = 12000.;
            s.print = Some(format!("{:016x}", i + 1));
            if has("vr") && matches!(p, Failed | Stopped | NeedsCrop) {
                s.cfg = Some(vr::Config { touched: true, ..Default::default() });
            }
            match p {
                Failed => {
                    s.failure = Some(errlog::Failure {
                        what: job.name.clone(),
                        stage: Some(crate::lang::en("console.stage.normalize").into()),
                        causes: vec!["Simulated decoder failure".into(), "No frames".into()],
                    })
                }
                Working => {
                    let bar = ProgressBar::hidden();
                    bar.set_length(100);
                    bar.set_position(46);
                    let now = Instant::now();
                    s.rate.sample(now - Duration::from_secs(1), 0.06);
                    s.rate.sample(now, 0.46);
                    let stage = ["preparing", "cutting", "cropping"].into_iter().position(has).map_or("console.stage.encode", |i| {
                        ["console.stage.normalize", "console.stage.cuts", "console.stage.autocrop"][i]
                    });
                    s.stage = Some((stage.into(), Some(bar)));
                    s.log
                        .push(("console.stage.normalize".into(), "Complete".into()));
                }
                NeedsCrop => {
                    s.crop = Some(lab::crop(i));
                    s.done = 0.51;
                }
                NeedsAim => s.aim = Some(lab::clip(i)),
                Ready => {
                    if has("vr") { s.cfg = Some(vr::Config { touched: true, ..Default::default() }); }
                    if let Some(c) = s.cfg.as_ref().filter(|_| has("edited")) {
                        let b = engine.bundle().unwrap();
                        let dir = engine.root().join(format!("{:016x}-{}", i+1, c.key(engine.fps())));
                        std::fs::create_dir_all(&dir).unwrap();
                        let mut plan = lab::crop(i).plan;
                        plan.manual = true;
                        autocrop::write_cached(&dir, &b.manifest, &plan, 1.).unwrap();
                    }
                    s.took_s = 5.0;
                    s.actions = 49;
                    s.done = 1.;
                    job.script.lab_fill(i);
                }
                _ => {}
            }
            drop(s);
            engine.0.jobs.lock().unwrap().push(job);
        }
        if has("restore") {
            engine.record();
            engine.0.jobs.lock().unwrap().clear();
            engine.recall();
        }
        if has("storage") || has("short") {
            for i in 1..=if has("lots") { 16 } else { 4 } {
                let d = engine.root().join(format!("{i:016x}"));
                std::fs::create_dir(&d).unwrap();
                let f = std::fs::File::create(d.join("data.bin")).unwrap();
                f.set_len(i * 256).unwrap();
                if i == 2 {
                    std::fs::write(d.join("meta.json"), "{}").unwrap();
                }
                if i != 4 {
                    f.set_modified(SystemTime::now() - Duration::from_secs(183600))
                        .unwrap();
                }
            }
            engine.lab_cache();
        }
        if has("custom") {
            let mut p = engine.params();
            p.max_speed = 438.;
            engine.set_params(p);
        }
        engine
    }

    pub(super) fn lab_cache(&self) {
        use super::lab::has;
        if !has("storage") && !has("short") {
            return;
        }
        *self.0.census.lock().unwrap() = files::lab_census(self.root(), has("short"));
    }
    pub(super) fn lab_lots(&self) -> Vec<String> {
        use super::lab::has;
        if !has("storage") && !has("short") {
            return vec![];
        }
        (1..=if has("lots") { 16 } else { 4 })
            .filter(|i| self.root().join(format!("{i:016x}/data.bin")).exists())
            .map(|i| format!("lot-{i}"))
            .collect()
    }
    pub(super) fn lab_event(&self, event: &str) -> anyhow::Result<()> {
        if event == "awake" {
            *self.0.goblin.lock().unwrap() = Goblin::Up(Arc::new(Bundle::lab()));
            self.touch();
            return Ok(());
        }
        let j = self
            .jobs()
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No job"))?;
        let mut st = j.st.lock().unwrap();
        st.phase = match event {
            "checked" if st.phase == Phase::Checking => Phase::Waiting,
            "begin" if st.phase == Phase::Waiting => Phase::Working,
            "cancelled" if j.stopped.load(Ordering::Relaxed) => Phase::Stopped,
            "complete" if st.phase == Phase::Working => {
                j.script.lab_fill(0);
                st.actions = 49;
                Phase::Ready
            }
            "fail" if st.phase == Phase::Working => Phase::Failed,
            "asks" if st.phase == Phase::Working && st.unsettled() => {
                st.crop = Some(super::lab::crop(0));
                Phase::NeedsCrop
            }
            _ => anyhow::bail!("unexpected worker event {event}"),
        };
        drop(st);
        self.0.news.fetch_add(1, Ordering::Relaxed);
        self.touch();
        Ok(())
    }
    pub(super) fn lab_stopped(&self) -> bool {
        self.jobs()
            .iter()
            .any(|j| j.stopped.load(Ordering::Relaxed))
    }
}
