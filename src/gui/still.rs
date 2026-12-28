//! One frame of the video under the cursor, so a name nobody remembers has a
//! face.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext, Context, RenderImage, Window};

use super::player::{self, Slot};

pub const SIZE: (usize, usize) = (640, 360);

#[derive(Default)]
pub struct Still {
    /// Whose frame was asked for last.
    of: Option<PathBuf>,
    /// It arrived, and is not on the graphics card yet.
    got: Option<Vec<u8>>,
    /// It has neither arrived nor failed.
    pub waiting: bool,
    slot: Slot,
}

/// A frame from a fifth of the way in: past the titles, and short of the end.
fn grab(path: &Path, dur_ms: Option<f64>) -> Option<Vec<u8>> {
    let (w, h) = SIZE;
    let vf = format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1"
    );
    let at = dur_ms.unwrap_or(0.0) / 5000.0;
    let mut tries = vec![at];
    if at > 0.0 {
        tries.push(0.0);
    }
    tries.into_iter().find_map(|t| {
        let out = crate::proc::command("ffmpeg")
            .args(["-nostdin", "-loglevel", "error", "-ss", &format!("{t:.3}"), "-i"])
            .arg(path)
            .args(["-an", "-frames:v", "1", "-vf", &vf, "-pix_fmt", "bgra", "-f", "rawvideo", "-"])
            .output()
            .ok()?;
        (out.stdout.len() == w * h * 4).then_some(out.stdout)
    })
}

impl Still {
    /// The frame of `path`, once it is there. Asked on every draw; a new path
    /// is fetched when the cursor has rested on it for a moment.
    pub fn of<V: 'static>(
        &mut self,
        path: Option<&Path>,
        dur_ms: Option<f64>,
        window: &mut Window,
        cx: &mut Context<V>,
        me: fn(&mut V) -> &mut Still,
    ) -> Option<Arc<RenderImage>> {
        if self.of.as_deref() != path {
            self.of = path.map(Path::to_path_buf);
            (self.got, self.waiting) = (None, path.is_some());
            self.slot.put(None, window);
            #[cfg(feature = "ui-lab")]
            if self.of.is_some() {
                self.got = Some(super::lab::pixels(SIZE.0, SIZE.1, 36));
                self.waiting = false;
            }
            if let Some(path) = self.of.clone().filter(|_| !cfg!(feature = "ui-lab")) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(140)).await;
                    let same = this.update(cx, |v, _| me(v).of.as_ref() == Some(&path));
                    if !same.unwrap_or(false) {
                        return;
                    }
                    let from = path.clone();
                    let px = cx.background_spawn(async move { grab(&from, dur_ms) }).await;
                    let _ = this.update(cx, |v, cx| {
                        let s = me(v);
                        if s.of.as_ref() == Some(&path) {
                            (s.got, s.waiting) = (px, false);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        if let Some(px) = self.got.take() {
            self.slot.put(player::picture(px, SIZE.0, SIZE.1), window);
        }
        self.slot.0.clone()
    }
}
