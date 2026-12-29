impl AimView {
    fn lab_cell(&self, i: usize) -> Eye {
        let c = self.clip();
        let (a, z) = c.cfg.range(c.dur_ms);
        let t = a + (z - a) * (i as f64 + 0.5) / FILM as f64;
        super::lab::eye(&c.cfg.layout, t)
    }
    fn lab_reply(&self, gen: u64, ask: &Ask) {
        use super::lab;
        let got = if lab::has("missing") {
            Got::Error("Synthetic lens offline".into())
        } else {
            match ask {
                Ask::Near { clip, t, fps } => Got::Near(if lab::has("hard-cut") {
                    vec![clip.cfg.frame_time(t + 133., *fps)]
                } else {
                    Vec::new()
                }),
                Ask::Eye { clip, t, .. } => Got::Eye(lab::eye(&clip.cfg.layout, *t)),
                Ask::Burst { clip, t, n } => Got::Burst(
                    (0..*n)
                        .map(|i| lab::eye(&clip.cfg.layout, t + i as f64 * 1000. / vr::BURST_FPS))
                        .collect(),
                ),
                Ask::Proof { .. } => Got::Proof(lab::pixels(VIEW.0, VIEW.1, 100)),
            }
        };
        self.lanes.put(gen, got);
    }
    pub(super) fn lab_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_up(w, cx)
    }
    pub(super) fn lab_state(&self, w: &Window) -> serde_json::Value {
        let c = self.selected();
        // Only range checks need a second set of synthetic frames to compare.
        let film_current = super::lab::has("check-film").then(|| {
            self.film.len() == FILM
                && self.film.iter().enumerate().all(
                    |(i, cell)| matches!(cell, Some(Some(eye)) if eye.px == self.lab_cell(i).px),
                )
        });
        serde_json::json!({"idx":self.idx,"t":self.t,"focus":self.focus.is_focused(w),"burst":self.round.is_some(),"burst_frames":self.burst.len(),
            "proof":self.proving,"eye":self.eye.is_some(),"past":self.past.len(),"config":self.clip().cfg,"shots":self.clip().cfg.shots.len()+1,"again":self.again.is_some(),
            "backup":self.backup,"fresh":self.fresh,
            "film_current":film_current,
            "size":self.eye.as_ref().map(|e| [e.w,e.h]),
            "film_sizes":self.film.iter().filter_map(|cell|cell.as_ref()?.as_ref().map(|e|[e.w,e.h])).collect::<Vec<_>>(),
            "in":self.range().0,"out":self.range().1,"yaw":c.aim.yaw,"pitch":c.aim.pitch,
            "hfov":c.h_fov,"vfov":c.v_fov,"roll":c.roll,"lens":c.ih_fov,"drag":self.grab.is_some(),
            "error":self.said.as_ref().is_some_and(|e|e.1)})
    }
}
