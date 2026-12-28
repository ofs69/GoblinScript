//! A small JSON settings file next to the executable, so preferences survive
//! between runs. Best-effort throughout: any read/parse/write error just falls
//! back to (or keeps) the defaults -- settings are a convenience, never a
//! dependency of a draft.

use crate::style;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Which working files outlive their video's place in the queue.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Keep {
    #[default]
    Nothing,
    /// As many as this many GB hold, the oldest going first.
    Upto(u32),
    Everything,
}

/// Field defaults come from `Default` (below), not from the derive: with
/// `#[serde(default)]` at container level, serde fills a missing field from it
/// too, so "never chosen" means the same thing whether the settings file is
/// absent, truncated, or simply predates the field.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The directory the last batch was started from -- the window reopens here
    /// on the next launch. `None` (or a path that no longer exists) falls back
    /// to the launch directory.
    pub last_dir: Option<String>,
    /// The style accepted at the end of the last review -- the window seeds the
    /// next session with it, so a preferred recipe carries across launches.
    pub last_params: Option<style::Params>,
    /// The starred model for new GUI sessions. Missing packs fall back to the bundle default.
    pub favorite_model: Option<String>,
    /// The language, as the tag of a file in `languages/` (chosen under
    /// Settings). `None` = never chosen, which means the machine's own language
    /// where a catalog for it is installed, and English otherwise -- so someone
    /// who never opens this file still gets their own language if it is there.
    pub lang: Option<String>,
    /// Sound off. Defaults to on -- a user who wants
    /// silence says so once and it sticks.
    #[serde(default)]
    pub muted: bool,
    /// Background music on. ON by default -- the goblins put a record on while
    /// they work, and the settings turn it off for good.
    ///
    /// Read by the WINDOW only. A named-video run is silent unless `--music`
    /// says otherwise, so a preference set here never surprises someone who
    /// called the tool from a terminal rather than opening it.
    pub music: bool,
    /// How loud that music is (the window's Volume). `None` = never chosen.
    pub volume: Option<crate::sound::Volume>,
    /// Auto-crop on: zoom the encoder onto the attention's
    /// region before drafting. ON by default, like the CLI -- a clip whose
    /// attention wants the whole frame is left alone anyway, so the default
    /// costs a probe and nothing else. The choice sticks when a batch is
    /// started with it. A named-video run reads the flags only.
    pub autocrop: bool,
    /// The crop check on: show each video's crop rects
    /// before the goblins read it, so a rect that is wrong can be
    /// dragged onto the action. ON by default -- the crop is the one decision
    /// a person makes better than the goblins in a glance, and it is free to
    /// make here. All of a batch's crops are asked for before the long work
    /// starts, and a crop nobody comes to check does not hold it up.
    pub crop_edit: bool,
    /// The splash is shown when the app starts.
    pub opening: bool,
    /// The 3D scene, including the splash and rides along a script.
    pub animate_3d: bool,
    /// The window's last place and size: x, y, width, height.
    pub window: Option<[f32; 4]>,
    /// How large the window draws itself (Ctrl+ and Ctrl-). `None` = never
    /// chosen, which follows the display.
    pub zoom: Option<f32>,
    /// The pictures of the videos are covered, everywhere. It outlives the
    /// window: whoever covered them does not want them up at the next start.
    pub covered: bool,
    /// The list of picked videos is out.
    pub tray: bool,
    /// The bench plays the video's own sound.
    pub video_sound: bool,
    /// The drawers of the bench that are open, by the control they belong to.
    pub drawers: Vec<String>,
    /// The bench shows the points one by one, and what goes with editing them.
    pub points: bool,
    /// The window keeps this much of the working files of videos that have left
    /// its queue. A run on named videos goes by `--keep-cache` alone.
    pub keep: Keep,
    /// Seconds of work the drafts took for a second of video on this computer:
    /// what the time left is told from before the first one is done. 0 = not
    /// known yet.
    pub pace: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            last_dir: None,
            last_params: None,
            favorite_model: None,
            lang: None,
            muted: false,
            music: true,
            volume: None,
            autocrop: true,
            crop_edit: true,
            opening: true,
            animate_3d: true,
            window: None,
            zoom: None,
            covered: false,
            tray: false,
            video_sound: true,
            drawers: Vec::new(),
            points: false,
            keep: Keep::Nothing,
            pace: 0.0,
        }
    }
}

/// `settings.json` beside the exe (where the cache lives too).
fn path() -> Option<PathBuf> {
    #[cfg(feature = "ui-lab")]
    return Some(crate::gui::lab::work().join("settings.json"));
    #[cfg(not(feature = "ui-lab"))]
    std::env::current_exe()
        .ok()?
        .parent()
        .map(|d| d.join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let (Some(p), Ok(s)) = (path(), serde_json::to_string_pretty(self)) {
            let _ = std::fs::write(p, s);
        }
    }

    /// Capture the live language and sound into the settings about to be saved.
    /// Those live in process-wide globals because every surface reads them; this
    /// is the one place they are copied back out to disk.
    pub fn remember_presentation(&mut self) {
        self.lang = Some(crate::lang::active().to_string());
        self.muted = crate::sound::muted();
        self.music = crate::sound::music_on();
        self.volume = Some(crate::sound::volume());
    }
}
