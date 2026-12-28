impl Bench {
    pub(super) fn lab_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_up(w, cx)
    }
    pub(super) fn lab_state(&self, w: &Window) -> serde_json::Value {
        let t = self.take();
        let now = self.now();
        let desk = self.script().desk.lock().unwrap();
        let dst = super::lab::work().join(format!("style-{}.funscript", self.idx));
        let saved = super::desk::read_script(&dst);
        let shown = self.look.as_ref().map(|l| l.actions.as_slice());
        let sample =
            |a: &[crate::style::Action], time| a.iter().find(|p| p.at == time).map(|p| p.pos);
        let mut knobs = serde_json::Map::new();
        for k in GROUPS.iter().flat_map(|g| g.knobs) {
            knobs.insert(
                k.name.into(),
                match &k.kind {
                    Kind::Pick { get, .. } => serde_json::json!(get(&t.params)),
                    Kind::Num { get, .. } => serde_json::json!(get(&t.params, &self.house)),
                },
            );
        }
        serde_json::json!({"idx":self.idx,"time":now,"focus":self.focus.is_focused(w),"frame":self.player.as_ref().map(Player::frame),
            "rate":self.player.as_ref().map(Player::rate),"play":self.player.as_ref().map(Player::playing),"span":desk.span_s,
            "points":self.points,"drawers":self.drawers,"fine":self.drawers.len(),"versus":self.versus,
            "rival":match &desk.rival {
                super::desk::Rival::File(p)=>serde_json::json!({"File":p.file_name().unwrap().to_string_lossy()}),
                other=>serde_json::json!(other)
            },
            "kept":desk.pinned.is_some(),"pack":t.pack,"trial":self.trial,
            "kept_intensity":desk.pinned.as_ref().map(|p|p.params.intensity),
            "point_scroll":f32::from(self.list.0.borrow().base_handle.offset().y),
            "error":self.look.as_ref().and_then(|l|l.error.clone()),
            "written":dst.is_file(), "saved_matches":shown.is_some() && saved.as_deref()==shown,
            "shown_4250":shown.and_then(|a| sample(a,4250)), "shown_250":shown.and_then(|a| sample(a,250)),
            "saved_4250":saved.as_deref().and_then(|a| sample(a,4250)),
            "pins":t.edits.set(),"held":match self.grab { Some(Grab::Vertex{to,..}) => to, Some(Grab::Gauge{to,..}) => Some(to), _ => None },"ready":self.ready(),"cuts":t.edits.cuts,"passages":t.edits.passages,"params":knobs,
            "undo":self.past.get(&self.idx).map_or(0,Vec::len),"redo":self.future.get(&self.idx).map_or(0,Vec::len),
            "crop":self.crop,"loud":self.loud,"drag":self.grab.is_some(),"scroll":f32::from(self.rack.offset().y),
            "said":self.said.as_ref().map(|s|s.0.to_string()),"actions":self.look.as_ref().map(|l|l.actions.len())})
    }
}
