thread_local! {
    static PENDING_LIST: std::cell::RefCell<Option<(mpsc::Sender<std::io::Result<Listed>>,std::io::Result<Listed>)>>=const {std::cell::RefCell::new(None)};
}
impl Den {
    pub(super) fn lab_tick(&mut self, cx: &mut Context<Self>) {
        if super::lab::ms() >= 4000 {
            if let Some((tx, answer)) = PENDING_LIST.take() {
                let _ = tx.send(answer);
            }
        }
        self.finished(cx);
        self.arrive(Duration::ZERO, cx);
        self.finish_picks(cx);
        self.pump(cx);
        self.settle(cx);
    }
    fn lab_listing(&mut self, tx: mpsc::Sender<std::io::Result<Listed>>, dir: Option<PathBuf>) {
        use super::lab::{self, has};
        lab::stub("list");
        let row = |path: PathBuf, scripted: bool| Row {
            key: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase(),
            path,
            scripted,
        };
        let slow = has("slow") || has("slowpick") && dir.as_ref().is_some_and(|d| d.ends_with("Archive"));
        let answer = match dir {
            None => Ok((vec![row(PathBuf::from("Demo"), false)], vec![])),
            Some(d) if d == Path::new("Demo") => Ok((vec![row(lab::library(), false)], vec![])),
            Some(d) if d.ends_with("Unavailable") => {
                Err(std::io::Error::other("Synthetic resource unavailable"))
            }
            Some(d) if !has("empty") && (d == lab::library() || has("shelves") && d.ends_with("Archive")
                || has("siblings") && d.ends_with("Clips")) => {
                let mut folders = vec![];
                if has("folders") && d == lab::library() {
                    folders.push(row(d.join("Archive"), false));
                    if has("siblings") {
                        folders.push(row(d.join("Clips"), false));
                    }
                    folders.push(row(d.join("Unavailable"), false));
                }
                let videos = (0..if has("large") { 2048 } else { 6 })
                    .map(|i| {
                        let name = if i == 0 && has("long") {
                            format!("{}-测试.mp4", "Long-label-".repeat(12))
                        } else {
                            format!("sample-{i:02}.mp4")
                        };
                        let p = d.join(name);
                        self.probes.lock().unwrap().insert(
                            p.clone(),
                            folder::Probed {
                                dur_ms: (i != 5).then_some(12000.),
                                vr: i == 3,
                            },
                        );
                        self.kinds.lock().unwrap().insert(
                            p.clone(),
                            match i {
                                2 => ScriptKind::Hand,
                                4 => ScriptKind::Ai,
                                _ => ScriptKind::Unknown,
                            },
                        );
                        {
                            let done = self.ready.contains(&p);
                            row(p, matches!(i, 2 | 4 | 5) || done)
                        }
                    })
                    .collect();
                Ok((folders, videos))
            }
            _ => Ok((vec![], vec![])),
        };
        if slow && lab::ms() < 4000 {
            PENDING_LIST.replace(Some((tx, answer)));
        } else {
            let _ = tx.send(answer);
        }
    }
    pub(super) fn lab_state(&self, w: &Window, cx: &gpui::App) -> serde_json::Value {
        serde_json::json!({
            "at":self.at,"rows":self.rows.len(),"picked":self.picked.len(),"tray":self.tray,"held":self.held.1.len(),"gone":self.gone.is_some(),"tray_at":self.tray_at,"tray_focus":self.tray_focus.is_focused(w),
            "picking":self.picking.len(),
            "old":self.counted.as_ref().map(|c|c.1.old),"queued":self.counted.as_ref().map(|c|c.1.queued),"turns":self.turns,
            "folder":self.cur.as_ref().and_then(|p|p.file_name()).map(|n|n.to_string_lossy()),
            "filter":self.filter.read(cx).lab_state(w),"link":self.link.read(cx).lab_state(w),
            "linking":self.linking,"focus":self.focus.is_focused(w),"error":self.ill,"menu":self.menu.is_some(),
            "vr":self.vr.len(),"overwrite":self.overwrite,"crop":self.autocrop,"edit":self.crop_edit,
            "fetch":self.links.on.is_some(),"pct":self.links.on.as_ref().map(|f| f.pct),"waiting":self.links.next.len(),
            "model":self.selected_model(),"said":self.said.as_ref().map(|s|s.0.to_string()),"busy":self.coming.is_some(),
            "tray_scroll":f32::from(self.tray_list.0.borrow().base_handle.offset().y),
            "scroll":f32::from(self.list.0.borrow().base_handle.offset().y)
        })
    }
}
