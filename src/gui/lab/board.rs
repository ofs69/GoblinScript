impl Board {
    pub(super) fn lab_state(&self, w: &Window) -> serde_json::Value {
        let speed = self.here().and_then(|j| Self::speed(&j.st.lock().unwrap()));
        serde_json::json!({"at":self.at,"speed":speed,"focus":self.focus.is_focused(w),"main":self.main.is_focused(w),"details":self.details,
            "gone":self.gone.is_some(),"notice":self.gone.as_ref().map(|g|&g.0),
            "sure":self.sure,"scroll":f32::from(self.list.0.borrow().base_handle.offset().y)})
    }
    pub(super) fn lab_tick(&mut self, cx: &mut Context<Self>) {
        if self
            .gone
            .as_ref()
            .is_some_and(|g| g.1.elapsed() > REGRET || !self.engine.taken_off())
        {
            self.settle();
            cx.notify();
        }
    }
}
