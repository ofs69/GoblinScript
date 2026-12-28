impl Crop {
    pub(super) fn lab_state(&self, w: &Window) -> serde_json::Value {
        let r = self.rect();
        serde_json::json!({"shot":self.shot,"focus":self.focus.is_focused(w),"loop":self.round,
            "goblin":self.goblin,"shape":self.shape,"frame":self.player.as_ref().map(Player::frame),
            "play":self.player.as_ref().map(Player::playing),"x":r.0,"y":r.1,"w":r.2,"h":r.3,
            "hand":self.changed(),"rects":self.ed.segs,"drag":self.grab.is_some(),"error":self.error,
            "again":self.again,"others":self.others})
    }
}
