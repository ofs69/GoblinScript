//! Preview data for the GUI stage. The encoder supplies a square frame and
//! the matching latent row. The stage can read the film and attention field
//! on the same grid without waiting for the encoder.
//!
//! **The field is the mask net's attention** -- the ROI itself, the weighting
//! the trunk is about to pool the frame with. It comes from `mask.onnx`, a
//! graph of the mask stack alone that `encode.rs` runs on one latent row per
//! window. It is the REAL gate and not a likeness of it: the mask net is a 2-D
//! conv stack over a single grid with no cut flag, no temporal context and no
//! dropout, so one row through it computes exactly what the draft's own
//! attention pooling used on that row. The head's copy is discarded unread, and
//! asking `head.onnx` for it instead would light the panel only for the seconds
//! that stage lasts, after the minutes of encoding it exists to fill.
//!
//! **The eight heads are combined the way the pooling combines them.** Each
//! head is normalized over the grid to sum to one and the normalized maps are
//! averaged. That is not a stylistic choice between mean and max: attention
//! pooling divides each head's gate by its own sum before it weights anything
//! (`att = gate / gate.sum()`), so the normalized map IS the weight that head
//! carries, and the raw sigmoid is not. A head sitting at 0.9 across the whole
//! grid is loud in the raw gate and says nothing about where the model looks;
//! normalized, it contributes a flat nothing and the peaked heads show through.
//! The combined field is one probability distribution over the grid, which is
//! exactly what "where is it looking" means here.
//!
//! **Latent band energy is the fallback**, for a bundle exported before the
//! mask graph: the per-cell L2 norm across the PCA dimensions of the row the
//! encoder just wrote. It is free -- those numbers are already in registers on
//! their way to the cache -- and it shows where the picture is busy rather than
//! where the model is looking.
//!
//! It feeds nothing. The viewport is DECORATION, the draft is byte-identical
//! with it on or off, and malformed input is dropped rather than raised -- a
//! panel that could fail in a way the funscript noticed would be a bad trade
//! for a picture.
//!
//! **The field is smoothed in time, and normalized on its own range.**
//! Normalizing against the field's own min/max is what makes the contrast worth
//! watching -- an attention map that lives between 0.4 and 0.6 of its peak is
//! one flat grey on an absolute scale -- but done raw it rescales the whole
//! picture every window, so a still scene strobes. The field runs through an
//! EMA and its normalization window chases its extremes more slowly still. A
//! change of SOURCE reseeds both outright rather than easing, since attention
//! and band energy are different quantities and a blend of them was never
//! measured.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::Mutex;
use std::thread::JoinHandle;

use ort::session::Session;

/// How much of each new row's field is taken (the rest is what is already on
/// screen). At one window every ~110 ms of wall clock this settles in about a
/// third of a second -- fast enough to follow a cut, slow enough not to strobe.
const FIELD_EMA: f32 = 0.35;

/// How fast the normalization window chases the field's own extremes. Slower
/// than the field itself on purpose: the RANGE jumping is what rescales the
/// whole picture at once, which reads as a flash even when the field is calm.
const RANGE_EMA: f32 = 0.12;

/// A change of source resets the smoothing history.
#[derive(Default, Clone, Copy, PartialEq)]
enum Source {
    #[default]
    Bands,
    Attention,
}

/// Written by the encoder and sampled by the stage.
#[derive(Default)]
struct View {
    /// Smoothed per-cell field, row-major `g` x `g`, in its raw units (pooled
    /// attention weight, or band energy) -- the EMA runs here rather than on
    /// the normalized field so that a moving range cannot feed back into it.
    field: Vec<f32>,
    /// The normalization window, chasing the field's extremes.
    lo: f32,
    hi: f32,
    g: usize,
    src: Source,
    /// False until the first row, which seeds the field and the range outright
    /// instead of easing into them from zero.
    seeded: bool,
    /// The film: `fg` x `fg` RGB cells, empty until a frame arrives (and it
    /// never does on a run reading its latents back from the cache -- there is
    /// no decode there to take a frame from).
    frame: Vec<[u8; 3]>,
    fg: usize,
}

static VIEW: Mutex<Option<View>> = Mutex::new(None);

/// Counts what was written, so that whoever draws it can tell new from known.
static BEAT: AtomicU64 = AtomicU64::new(0);

pub fn beat() -> u64 {
    BEAT.load(Ordering::Relaxed)
}

fn with<R>(f: impl FnOnce(&mut View) -> R) -> R {
    BEAT.fetch_add(1, Ordering::Relaxed);
    let mut g = VIEW.lock().unwrap();
    f(g.get_or_insert_with(View::default))
}

/// Drop what is on screen -- called between videos, so a batch never shows the
/// last film under the current one's progress.
pub fn clear() {
    BEAT.fetch_add(1, Ordering::Relaxed);
    *VIEW.lock().unwrap() = None;
}

/// What the goblins are looking at right now, for a surface that draws in
/// pixels: the field normalized to 0..1, and the film cell for cell with it.
#[derive(Clone, Default)]
pub struct Seen {
    pub g: usize,
    pub field: Vec<f32>,
    pub fg: usize,
    pub film: Vec<[u8; 3]>,
}

pub fn seen() -> Option<Seen> {
    let v = VIEW.lock().unwrap();
    let v = v.as_ref().filter(|v| v.seeded)?;
    let span = (v.hi - v.lo).max(1e-9);
    Some(Seen {
        g: v.g,
        field: v.field.iter().map(|x| ((x - v.lo) / span).clamp(0.0, 1.0)).collect(),
        fg: v.fg,
        film: v.frame.clone(),
    })
}

/// The mask net's gate for one row -> the field.
///
/// `gate` is `mask.onnx`'s output for a single latent row, laid out
/// `(heads, g, g)`: the per-cell sigmoid, before the pooling normalizes it.
/// Each head is normalized here exactly as the pooling does and the maps are
/// averaged, so the field is one distribution over the grid however many heads
/// the checkpoint carries.
///
/// Returns whether the gate was drawn -- `false` is a malformed buffer, which
/// the caller reads as "this graph has no picture for me" and falls back to
/// band energy.
#[must_use]
pub fn publish_gate(gate: &[f32], heads: usize, g: usize) -> bool {
    let cells = g * g;
    if cells == 0 || heads == 0 || gate.len() < heads * cells {
        return false;
    }
    let mut f = vec![0.0f32; cells];
    for h in 0..heads {
        let m = &gate[h * cells..(h + 1) * cells];
        // a head that gates nothing anywhere carries no weight and no picture;
        // dividing by its sum would be an infinity where it means a zero
        let sum: f32 = m.iter().sum();
        if !sum.is_finite() || sum <= 1e-6 {
            continue;
        }
        for (x, &v) in f.iter_mut().zip(m.iter()) {
            *x += v / sum;
        }
    }
    for v in f.iter_mut() {
        *v /= heads as f32;
    }
    publish(f, g, Source::Attention);
    true
}

/// One latent row -> the field, the fallback source.
///
/// `row` is the int8 row the encoder just wrote, laid out `(dim, g, g)`, so the
/// energy is one pass over the planes.
pub fn publish_heat(row: &[i8], dim: usize, g: usize) {
    let cells = g * g;
    if cells == 0 || dim == 0 || row.len() < dim * cells {
        return;
    }
    let mut e = vec![0.0f32; cells];
    for d in 0..dim {
        let plane = &row[d * cells..(d + 1) * cells];
        for (c, &v) in plane.iter().enumerate() {
            e[c] += (v as f32) * (v as f32);
        }
    }
    for v in e.iter_mut() {
        *v = v.sqrt();
    }
    publish(e, g, Source::Bands);
}

/// Ease a freshly computed field into what is on screen.
///
/// The smoothing is the same whichever source produced it: the flicker it
/// exists to stop is a property of repainting a small field eight times a
/// second, not of what the numbers mean.
fn publish(e: Vec<f32>, g: usize, src: Source) {
    with(|s| {
        if !s.seeded || s.g != g || s.src != src || s.field.len() != e.len() {
            s.lo = e.iter().copied().fold(f32::MAX, f32::min);
            s.hi = e.iter().copied().fold(f32::MIN, f32::max);
            s.field = e;
            s.g = g;
            s.src = src;
            s.seeded = true;
            return;
        }
        for (x, v) in s.field.iter_mut().zip(e.iter()) {
            *x += (v - *x) * FIELD_EMA;
        }
        let lo = s.field.iter().copied().fold(f32::MAX, f32::min);
        let hi = s.field.iter().copied().fold(f32::MIN, f32::max);
        s.lo += (lo - s.lo) * RANGE_EMA;
        s.hi += (hi - s.hi) * RANGE_EMA;
    });
}

/// The heat field's own worker thread: the mask net's attention maps when the
/// bundle carries the graph, latent band energy when it does not.
///
/// ONE row per window is the whole cost control, and the thread is the other
/// half of it. The forward is ~40 M multiply-adds -- small next to a window,
/// but on the encode thread it would sit between two `Session::run` calls,
/// where small still means 100% of it is on the critical path. Off-thread it is
/// bounded by whatever the encode thread does NOT need: the mailbox holds
/// nothing, so a row offered while the previous one is still being drawn is
/// dropped rather than queued. Decoration never waits for the goblins and the
/// goblins never wait for it.
///
/// A mask forward that fails takes the graph out of the run rather than being
/// retried every window: the fallback is band energy and silence, never an
/// error. Nothing here can fail a draft.
pub struct Viewport {
    tx: Option<SyncSender<Vec<i8>>>,
    handle: Option<JoinHandle<()>>,
}

impl Viewport {
    pub fn spawn(mut mask: Option<Session>, dim: usize, grid: usize) -> Self {
        // capacity 0: a send lands only while the worker is parked in `recv`,
        // which is exactly "draw it if you are free, otherwise skip this window"
        let (tx, rx) = sync_channel::<Vec<i8>>(0);
        let handle = std::thread::spawn(move || {
            while let Ok(row) = rx.recv() {
                if let Some(sess) = mask.as_mut() {
                    if gate_of(sess, dim, grid, &row).is_some() {
                        continue;
                    }
                    mask = None;
                }
                publish_heat(&row, dim, grid);
            }
        });
        Self { tx: Some(tx), handle: Some(handle) }
    }

    pub fn publish(&self, row: &[i8]) {
        if let Some(tx) = &self.tx {
            match tx.try_send(row.to_vec()) {
                Ok(()) | Err(TrySendError::Full(_)) => {}
                // the worker is gone (it cannot return, but a panic would);
                // the draft is not its business either way
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }
}

impl Drop for Viewport {
    /// The viewport stops when the stage does. Dropping the sender ends the
    /// worker's `recv`, and the join is what keeps a late frame from being
    /// drawn over the next stage's display.
    fn drop(&mut self) {
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// The mask net on one row -> the field, or `None` if this graph cannot give
/// it a picture.
fn gate_of(sess: &mut Session, dim: usize, grid: usize, row: &[i8]) -> Option<()> {
    let shape = vec![1i64, dim as i64, grid as i64, grid as i64];
    let t = ort::value::TensorRef::from_array_view((shape, row)).ok()?;
    let out = sess.run(ort::inputs!["x_i8" => t]).ok()?;
    let (s, gate) = out["gate"].try_extract_tensor::<f32>().ok()?;
    // (1, heads, g, g) -- the head count is the graph's, never assumed
    let heads = (s.len() == 4).then(|| s[1] as usize)?;
    publish_gate(gate, heads, grid).then_some(())
}

/// One decoded frame -> the film panel, box-averaged onto the `g` x `g` grid.
///
/// `rgb` is the encoder's own input frame, `w` x `h` rgb24 -- so the averaging
/// is over exactly the pixels one latent cell was computed from, which is what
/// makes the two panels line up cell for cell. A frame that is not the size it
/// says it is is dropped: the viewport never takes a draft down.
pub fn publish_frame(rgb: &[u8], w: usize, h: usize, g: usize) {
    if g == 0 || w < g || h < g || rgb.len() < w * h * 3 {
        return;
    }
    let mut cells = vec![[0u8; 3]; g * g];
    for r in 0..g {
        let (y0, y1) = (r * h / g, ((r + 1) * h / g).max(r * h / g + 1));
        for c in 0..g {
            let (x0, x1) = (c * w / g, ((c + 1) * w / g).max(c * w / g + 1));
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                let row = &rgb[(y * w) * 3..];
                for x in x0..x1 {
                    for (s, v) in sum.iter_mut().zip(&row[x * 3..x * 3 + 3]) {
                        *s += *v as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            for (o, s) in cells[r * g + c].iter_mut().zip(sum) {
                *o = (s / n) as u8;
            }
        }
    }
    with(|s| {
        s.frame = cells;
        s.fg = g;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The viewport is ONE screen and so it is one global, which means these
    /// tests share it: cargo runs them on parallel threads, and without this
    /// they publish over each other's fixtures. Poisoning is ignored on
    /// purpose -- a panicking test has already reported the real failure, and
    /// every test here starts by publishing its own state anyway.
    static ONE_SCREEN: Mutex<()> = Mutex::new(());

    fn alone() -> std::sync::MutexGuard<'static, ()> {
        let g = ONE_SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        g
    }

    /// A row whose energy sits in one cell.
    fn hot_row(dim: usize, g: usize, at: usize) -> Vec<i8> {
        let mut row = vec![0i8; dim * g * g];
        for d in 0..dim {
            row[d * g * g + at] = 100;
        }
        row
    }

    /// A gate where head `h` attends cell `at` alone, every other head flat.
    fn gate(g: usize, heads: usize, h: usize, at: usize) -> Vec<f32> {
        let mut m = vec![0.5f32; heads * g * g];
        let plane = &mut m[h * g * g..(h + 1) * g * g];
        plane.fill(0.0);
        plane[at] = 1.0;
        m
    }

    /// The point of normalizing before averaging: a head that gates everything
    /// equally has no opinion about WHERE, however loud its raw sigmoid is, and
    /// must not dilute the one head that does. The peaked head's cell has to
    /// come out above the flat background.
    #[test]
    fn a_flat_head_does_not_wash_out_a_peaked_one() {
        let _screen = alone();
        let m = gate(4, 8, 3, 5);
        assert!(publish_gate(&m, 8, 4));
        let f = with(|s| s.field.clone());
        assert_eq!(f.len(), 16);
        assert_eq!(f.iter().cloned().fold(f32::MIN, f32::max), f[5], "the peak is the peak");

        // seven flat heads each spread 1/16, the eighth puts all of its weight
        // on one cell, so the field is still one distribution over the grid
        assert!((f.iter().sum::<f32>() - 1.0).abs() < 1e-5, "sums to one");

        // and the contrast is the reason for normalizing first: averaging the
        // RAW sigmoids instead lets seven opinionless heads at 0.5 drown the
        // one head that has an opinion
        let raw = |c: usize| (0..8).map(|h| m[h * 16 + c]).sum::<f32>() / 8.0;
        assert!(
            f[5] / f[0] > 3.0 && raw(5) / raw(0) < 1.5,
            "normalized {:.2}x vs raw {:.2}x",
            f[5] / f[0],
            raw(5) / raw(0)
        );
    }

    /// Any head count draws: the field is an average over whatever the
    /// checkpoint carries, not a fixed number of tiles.
    #[test]
    fn any_head_count_draws() {
        for heads in [1usize, 4, 8, 12] {
            let _screen = alone();
            assert!(publish_gate(&gate(4, heads, 0, 7), heads, 4), "{heads} heads");
            let f = with(|s| s.field.clone());
            assert!((f.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{heads} heads sum to one");
        }
    }

    /// A head that gates nothing anywhere is a zero, not an infinity -- the
    /// division by its own sum is where a dead head would poison the panel.
    #[test]
    fn a_dead_head_contributes_nothing() {
        let _screen = alone();
        let mut m = vec![0.0f32; 2 * 16];
        m[16 + 5] = 1.0; // head 0 all zero, head 1 peaked
        assert!(publish_gate(&m, 2, 4));
        let f = with(|s| s.field.clone());
        assert!(f.iter().all(|v| v.is_finite()), "no infinities from the dead head");
        assert_eq!(f[5], 0.5, "the live head's weight, halved across two heads");
    }

    /// A malformed buffer must be refused rather than drawn or panicked on:
    /// the caller reads the `false` and falls back to band energy.
    #[test]
    fn a_short_gate_is_refused() {
        let _screen = alone();
        assert!(!publish_gate(&[1.0, 2.0, 3.0], 8, 24));
        assert!(!publish_gate(&[], 0, 24), "no heads at all");
        assert!(with(|s| !s.seeded && s.field.is_empty()));
    }

    /// A malformed row must be dropped, not panic the encode stage: the
    /// viewport is decoration, and decoration never takes a draft down.
    #[test]
    fn a_short_row_is_ignored() {
        let _screen = alone();
        publish_heat(&[1, 2, 3], 128, 24);
        assert!(with(|s| !s.seeded && s.field.is_empty()));
    }

    /// The first row seeds outright -- easing into it from zero would open
    /// every draft on a blank panel.
    #[test]
    fn the_first_row_seeds_the_field_outright() {
        let _screen = alone();
        publish_heat(&hot_row(64, 4, 5), 64, 4);
        let (f, lo, hi) = with(|s| (s.field.clone(), s.lo, s.hi));
        assert_eq!(lo, 0.0);
        assert!(hi > 0.0 && f[5] == hi);
    }

    /// The whole point of the smoothing: a field that changes must MOVE toward
    /// the new one, not snap to it, or a still scene strobes as each window
    /// rescales the picture.
    #[test]
    fn later_rows_ease_the_field_and_the_range() {
        let _screen = alone();
        publish_heat(&hot_row(64, 4, 5), 64, 4);
        let first = with(|s| s.field[5]);
        publish_heat(&hot_row(64, 4, 9), 64, 4);
        let (f5, f9, hi) = with(|s| (s.field[5], s.field[9], s.hi));
        assert!(f5 < first && f5 > 0.0, "cell 5 eased, not snapped: {f5} vs {first}");
        assert!(f9 > 0.0 && f9 < first, "cell 9 rose part way: {f9}");
        assert!(hi > f5.max(f9), "the range still remembers the old peak");
    }

    /// Attention and band energy are different quantities on different scales,
    /// so a run that switches sources reseeds instead of easing one into the
    /// other -- otherwise the seconds after the switch draw a blend of two
    /// things that were never measured together.
    #[test]
    fn changing_source_reseeds() {
        let _screen = alone();
        publish_heat(&hot_row(64, 4, 5), 64, 4);
        assert!(publish_gate(&gate(4, 1, 0, 5), 1, 4));
        let (f, hi) = with(|s| (s.field[5], s.hi));
        assert_eq!(f, 1.0, "the gate seeded outright, not eased from band energy");
        assert_eq!(hi, 1.0);
    }

    #[test]
    fn the_stage_gets_a_normalized_field_and_drops_it_between_drafts() {
        let _screen = alone();
        assert!(seen().is_none());
        assert!(publish_gate(&gate(4, 1, 0, 7), 1, 4));
        let preview = seen().unwrap();
        assert_eq!(preview.g, 4);
        assert_eq!(preview.field[7], 1.0);
        assert_eq!(preview.field[0], 0.0);
        clear();
        assert!(seen().is_none());
    }

    /// A frame is averaged onto the grid, so a picture split down the middle
    /// comes out split down the middle -- and one that is the wrong size is
    /// dropped rather than drawn from whatever bytes were there.
    #[test]
    fn a_frame_is_averaged_onto_the_grid() {
        let _screen = alone();
        let (w, g) = (48usize, 4usize);
        let mut rgb = vec![0u8; w * w * 3];
        for y in 0..w {
            for x in 0..w {
                // left half red, right half blue
                let px = if x < w / 2 { [200u8, 0, 0] } else { [0, 0, 200] };
                rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&px);
            }
        }
        publish_frame(&rgb, w, w, g);
        let f = with(|s| s.frame.clone());
        assert_eq!(f.len(), g * g);
        assert_eq!(f[0], [200, 0, 0], "left cell is the red half");
        assert_eq!(f[g - 1], [0, 0, 200], "right cell is the blue half");
        publish_frame(&rgb[..10], w, w, g);
        assert_eq!(with(|s| s.frame.len()), g * g, "a short frame changed nothing");
    }
}
