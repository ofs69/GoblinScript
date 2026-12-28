impl Script {
    pub(super) fn lab_fill(&self, i: usize) {
        if super::lab::has("previous") {
            *self.before.lock().unwrap() = Some(super::lab::actions(true));
        }
        let ask = super::lab::crop(i);
        let dir = ask.dir.clone();
        let src = dir.join("grid.mp4");
        let dst = dir.join("draft.funscript");
        *self.held.lock().unwrap() = Some(DraftOut {
            name: self.name.clone(),
            src: src.clone(),
            cuts_ms: vec![4000., 8000.],
            norm: Some(src),
            dst,
            kept: None,
            tracks: Default::default(),
            trunk: String::new(),
            tracks_seed: 4781,
            shelf: Default::default(),
            shot_edges: vec![],
            times: vec![],
            cache_dir: dir,
            dur_ms: 12000.,
            t0_ms: 0.,
            crop: Some(ask.plan.view(30.)),
            pack: "Atlas".into(),
        });
    }
}
// Use the same ownership, edit and join semantics as version(), with fixed
// synthetic action lists in place of each model's tracks.
pub(super) fn lab_version(t: &Take) -> Vec<Action> {
    let own = if t.pack.is_empty() {
        "Atlas"
    } else {
        t.pack.as_str()
    };
    let mut edits = t.edits.clone();
    edits.passages.retain(|p| p.pack != own);
    let list = |pack: &str, owner: Option<&str>| {
        let mut a = super::lab::actions(pack == "Birch");
        style::shape_actions(&mut a, &t.params);
        edits.of(owner).apply(&a)
    };
    let mut a = list(own, None);
    for p in &edits.passages {
        let other = list(&p.pack, Some(&p.pack));
        a = lay_in(&a, &other, p.from, p.to, t.params.cut_ease, &edits.set());
    }
    a
}
impl Styler {
    fn lab_answer(&self, w: &Wish) {
        if super::lab::has("loading") {
            return;
        }
        let desk = w.script.desk.lock().unwrap().clone();
        let rival = match &desk.rival {
            Rival::None => vec![],
            Rival::Pinned => desk.pinned.as_ref().map(lab_version).unwrap_or_default(),
            Rival::File(p) => read_script(p).unwrap_or_default(),
            Rival::Before => w.script.before.lock().unwrap().clone().unwrap_or_default(),
            Rival::Model(pack) => {
                let mut other = desk.take.clone();
                other.pack.clone_from(pack);
                other.edits.passages.clear();
                lab_version(&other)
            }
        };
        let mut actions = lab_version(&desk.take);
        let dir = super::lab::work();
        let dst = dir.join(format!("style-{}.funscript", w.idx));
        if w.write {
            std::fs::write(
                &dst,
                serde_json::to_vec(&serde_json::json!({"actions":actions})).unwrap(),
            )
            .unwrap();
            if let Some(moved) = &w.script.moved {
                moved(&desk.take.params);
            }
        }
        if let Some(p) = &w.trial {
            let mut preview = desk.take.clone();
            preview.edits.give(p.clone());
            actions = lab_version(&preview);
        }
        let video = dir.join("grid.mp4");
        let mut look = Look {
            idx: w.idx,
            diffs: if rival.is_empty() {
                vec![]
            } else {
                diffs(&actions, &rival)
            },
            actions,
            rival,
            cuts: vec![4000., 8000.],
            dur: 12000.,
            dst,
            artifacts: vec![[7800, 8050]],
            filler: vec![[2200, 2600]],
            conf: (0..120)
                .map(|k| (100. * k as f64, 0.5 + (k % 5) as f32 * 0.1))
                .collect(),
            crop: Some(super::lab::crop(0).plan.view(30.)),
            reel: Some((
                Reel {
                    video: video.clone(),
                    sound: Some((video, 0.)),
                    dur_ms: 12000.,
                    fps: 30.,
                },
                super::lab::REEL_SIZE,
            )),
            ..Default::default()
        };
        if super::lab::has("missing") {
            look.error = Some("Synthetic missing reel".into());
            look.reel = None;
        }
        *self.out.lock().unwrap() = Some(look);
    }
}
