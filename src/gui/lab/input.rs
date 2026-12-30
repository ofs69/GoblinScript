impl Line {
    pub(super) fn lab_state(&self, w: &Window) -> serde_json::Value {
        serde_json::json!({"text":self.text,"start":self.sel.start,"end":self.sel.end,"marked":self.marked.is_some(),
            "focus":self.focus.is_focused(w),"drag":self.dragging,"scroll":f32::from(self.scroll)})
    }
}
