//! A script drawn small: the line of a whole video in a strip, coloured by how
//! fast it moves. It is what a script looks like everywhere but on the strip it
//! is edited on, so one glance says which script it is and how busy.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{canvas, prelude::*, Bounds, Context, Pixels, Window};

use super::bench::{heat, quad};
use super::skin::{raw, zoom};
use crate::style::{level_at, Action};

/// The edges of `n` bars between two device pixels. They reach both ends, every
/// gap is `gap` wide, and the spare pixels go to whole bars: a fraction would
/// round a gap away here and there and run two bars into one.
fn bars(from: i32, to: i32, n: usize, gap: i32) -> Vec<(i32, i32)> {
    let whole = i64::from(to - from + gap);
    let at = |c: usize| from + (whole * c as i64 / n as i64) as i32;
    (0..n).map(|c| (at(c), (at(c + 1) - gap).max(at(c)))).collect()
}

/// Paint the line between `t0` and `t0 + dur` over the whole of `b`.
pub fn paint(window: &mut Window, b: Bounds<Pixels>, actions: &[Action], t0: f64, dur: f64) {
    let w = f32::from(b.size.width).max(1.0);
    let step = (3.0 * zoom()).round();
    let cols = (w / step) as usize;
    if cols == 0 || dur <= 0.0 || actions.is_empty() {
        return;
    }
    let scale = window.scale_factor();
    let left = f32::from(b.origin.x);
    let edges = bars((left * scale).round() as i32, ((left + w) * scale).round() as i32, cols, scale.round().max(1.0) as i32);
    let h = f32::from(b.size.height);
    let mut i = 0;
    for (c, &(from, to)) in edges.iter().enumerate() {
        let (a, z) = (t0 + dur * c as f64 / cols as f64, t0 + dur * (c + 1) as f64 / cols as f64);
        while i < actions.len() && (actions[i].at as f64) < a {
            i += 1;
        }
        // travel inside the column: how fast it is on the whole, and between
        // which levels
        let (v0, v1) = (level_at(actions, a), level_at(actions, z));
        let (mut lo, mut hi, mut gone, mut last) = (v0.min(v1), v0.max(v1), 0.0, v0);
        let mut k = i;
        while k < actions.len() && (actions[k].at as f64) < z {
            let v = actions[k].pos as f64;
            (lo, hi, gone, last) = (lo.min(v), hi.max(v), gone + (v - last).abs(), v);
            k += 1;
        }
        gone += (v1 - last).abs();
        // a level that holds is still a line one can see
        let thick = zoom().max(1.0) * 2.0;
        let (top, bot) = ((1.0 - hi / 100.0) as f32 * (h - thick), (1.0 - lo / 100.0) as f32 * (h - thick) + thick);
        quad(
            window,
            raw(from as f32 / scale),
            b.origin.y + raw(top),
            raw((to - from) as f32 / scale),
            raw(bot - top),
            heat(gone / ((z - a) / 1000.0).max(1e-6)),
        );
    }
}

/// The scripts on disk that have been drawn, read once each and off the thread
/// that draws.
#[derive(Default)]
pub struct Traces(HashMap<PathBuf, Option<Arc<Vec<Action>>>>);

impl Traces {
    /// Forget them all: a script may have been rewritten.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn get<V: 'static>(
        &mut self,
        path: &Path,
        cx: &mut Context<V>,
        of: fn(&mut V) -> &mut Traces,
    ) -> Option<Arc<Vec<Action>>> {
        if let Some(known) = self.0.get(path) {
            return known.clone();
        }
        #[cfg(feature = "ui-lab")]
        if cfg!(feature = "ui-lab") {
            let line = Arc::new(super::lab::actions(false));
            self.0.insert(path.to_path_buf(), Some(line.clone()));
            return Some(line);
        }
        self.0.insert(path.to_path_buf(), None);
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            let from = path.clone();
            let read = cx.background_spawn(async move { super::desk::read_script(&from) }).await;
            let _ = this.update(cx, |v, cx| {
                of(v).0.insert(path, read.map(Arc::new));
                cx.notify();
            });
        })
        .detach();
        None
    }
}

/// The line as an element, from the start of the video to `dur_ms`.
pub fn trace(actions: Arc<Vec<Action>>, dur_ms: Option<f64>) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |b, _, window: &mut Window, _| {
            let dur = dur_ms.or(actions.last().map(|a| a.at as f64)).unwrap_or(0.0);
            paint(window, b, &actions, 0.0, dur);
        },
    )
}

#[cfg(test)]
mod tests {
    use super::bars;

    #[test]
    fn no_two_bars_run_into_each_other() {
        for (scale, step) in [(1.0f32, 3.0f32), (1.25, 3.0), (1.5, 3.0), (2.0, 3.0), (1.0, 2.0)] {
            let gap = scale.round() as i32;
            for w in 40..900 {
                let n = (w as f32 / step) as usize;
                let (from, to) = (17, 17 + (w as f32 * scale).round() as i32);
                let b = bars(from, to, n, gap);
                assert_eq!((b.len(), b[0].0, b[n - 1].1), (n, from, to));
                assert!(b.windows(2).all(|p| p[1].0 - p[0].1 == gap), "{w} at {scale}");
                let wide = b.iter().map(|b| b.1 - b.0);
                let (lo, hi) = (wide.clone().min().unwrap(), wide.max().unwrap());
                assert!(lo >= 1 && hi - lo <= 1, "{w} at {scale}: {lo} to {hi}");
            }
        }
    }
}
