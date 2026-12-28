//! The crop check: see what the goblins will be shown, and move it.
//!
//! The auto-crop plan goes in front of a person BEFORE the expensive stage
//! reads a single frame through it. The crop screen (`gui/crop.rs`) plays the
//! normalized copy with each shot's rect drawn on it, and the rect is
//! draggable: a hand-drawn one replaces the attention's own for that shot, for
//! every shot, or nowhere at all. This is the model under that screen.
//!
//! Three things make this cheap rather than a second pipeline:
//!
//! * **It runs between the probe and the encode.** The normalized copy already
//!   exists (the crop is applied to it), the plan already exists, and nothing
//!   downstream has been computed yet -- so a correction costs the person's
//!   attention and no GPU seconds at all. Correcting AFTER a draft would mean
//!   re-encoding the whole video.
//! * **One rect, one number.** A plan carries fractions of the frame
//!   (`autocrop::Rect`), so the drawing, the saving and the decode all read
//!   the same thing.
//! * **The correction outlives the recipe.** A hand-drawn plan is written to
//!   the same `autocrop.json` the probe writes, marked `manual`, and
//!   `autocrop::read_cached` then keeps it through a new checkpoint or a
//!   retuned constant. The aim was made against the picture, not against the
//!   recipe.
//!
//! What it deliberately does NOT do is change WHEN a rect changes: the segment
//! starts are the detected cuts, and a rect that moved mid-shot would be a
//! camera move the source never had. The encoder reads it as motion: on four
//! drawn clips, a rect that changed from the whole frame to a 0.7 zoom inside a
//! shot threw the script off for 3 s after it and for 3 s and more before it,
//! by 15 to 24 of 100 at its worst. It edits which rect a shot gets.

use std::path::PathBuf;

use crate::autocrop::{Plan, Rect, IDENTITY, MIN_SIDE_FRAC};

/// A plan waiting for a person to look at it.
#[derive(Clone)]
pub struct Ask {
    pub name: String,
    /// The normalized copy: the picture the crop is applied to, so a rect
    /// drawn on it is a rect of the frames the encoder will read.
    pub video: PathBuf,
    pub plan: Plan,
    pub dur_ms: f64,
    /// The frame grid the segment starts are counted on.
    pub fps: f64,
    /// Where an edited plan is remembered, and the exposure it was read under.
    pub dir: PathBuf,
    pub gamma: f64,
}

/// What came of it.
pub enum Answer {
    /// The goblins' own rects.
    Keep,
    Edited(Plan),
    /// Nobody has answered yet and the batch has other work: put the video
    /// aside and come back with the answer.
    Park,
}

/// A draft set aside until its crop is answered. Not a failure: the working
/// files are where they were, and the next run starts from them.
#[derive(Debug)]
pub struct Parked;

impl std::fmt::Display for Parked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "waiting for its crop check")
    }
}

impl std::error::Error for Parked {}

/// The rects as a person moves them.
#[derive(Clone)]
pub struct Editor {
    /// The plan that came in.
    src: Plan,
    /// One entry per shot: where it starts (frame), and the rect it is to be
    /// drafted with.
    pub segs: Vec<(usize, Rect)>,
    /// The probe's own rects for those same shots -- what "auto" restores.
    auto: Vec<(usize, Rect)>,
    /// A rect here was drawn by hand rather than voted for.
    pub hand: Vec<bool>,
    /// The rects it was opened with.
    was: Vec<(usize, Rect)>,
}

/// The rect in force at a frame.
fn at(segs: &[(usize, Rect)], frame: usize) -> Rect {
    segs.get(segs.partition_point(|s| s.0 <= frame).saturating_sub(1)).map_or(IDENTITY, |s| s.1)
}

impl Editor {
    /// Open a plan, also one that was edited before: there, shots that were
    /// given the same rect are one segment (`finish`), and the probe's own list
    /// is what still knows where each of them starts.
    pub fn new(plan: &Plan) -> Editor {
        let mut starts: Vec<usize> = plan.auto.iter().chain(&plan.segs).map(|s| s.0).collect();
        starts.sort_unstable();
        starts.dedup();
        let segs: Vec<_> = starts.iter().map(|&f| (f, at(&plan.segs, f))).collect();
        let auto: Vec<_> = starts.iter().map(|&f| (f, at(&plan.auto, f))).collect();
        Editor {
            hand: segs.iter().zip(&auto).map(|(s, a)| !same(s.1, a.1)).collect(),
            was: segs.clone(),
            segs,
            auto,
            src: plan.clone(),
        }
    }

    /// Whether any shot has another rect than it was opened with.
    pub fn changed(&self) -> bool {
        self.segs.iter().zip(&self.was).any(|(a, b)| !same(a.1, b.1))
    }

    /// The shot a frame falls in.
    pub fn shot_at(&self, frame: usize) -> usize {
        self.segs.partition_point(|s| s.0 <= frame).saturating_sub(1)
    }

    /// Draw one shot's rect. A rect nothing would honour is brought back into
    /// the frame, or refused when it is not made of numbers.
    pub fn set(&mut self, shot: usize, r: Rect) {
        if let (Some(r), Some(s)) = (legal(r), self.segs.get_mut(shot)) {
            s.1 = r;
            self.hand[shot] = true;
        }
    }

    pub fn set_all(&mut self, r: Rect) {
        for i in 0..self.segs.len() {
            self.set(i, r);
        }
    }

    /// Back to the probe's own rect, and no longer counted as drawn.
    pub fn auto(&mut self, shot: usize) {
        if shot < self.segs.len() {
            self.segs[shot].1 = self.auto[shot].1;
            self.hand[shot] = false;
        }
    }

    pub fn auto_all(&mut self) {
        for i in 0..self.segs.len() {
            self.auto(i);
        }
    }

    pub fn drawn(&self) -> usize {
        self.hand.iter().filter(|h| **h).count()
    }

    /// What the person settled on: the goblins' own rects when nothing was
    /// moved -- the automatic plan stays, cache stamp and all -- and otherwise
    /// a plan of the rects as drawn, with everything else still the probe's.
    /// A plan that came in drawn by hand is never "the goblins' own", also when
    /// it was left as it is or every shot was given back.
    pub fn finish(&self) -> Answer {
        if self.drawn() == 0 && !self.src.manual {
            return Answer::Keep;
        }
        // consecutive equal rects are one decode segment again: the merge the
        // probe does for its own rects, redone now that some of them moved
        let mut segs: Vec<(usize, Rect)> = Vec::with_capacity(self.segs.len());
        for &(start, r) in &self.segs {
            match segs.last() {
                Some(&(_, last)) if same(last, r) => {}
                _ => segs.push((start, r)),
            }
        }
        Answer::Edited(Plan {
            auto: self.auto.clone(),
            segs,
            manual: true,
            grid: self.src.grid,
            escape_share: self.src.escape_share,
            placed: 0,
        })
    }
}

fn same(a: Rect, b: Rect) -> bool {
    (a.0 - b.0).abs() < 1e-9
        && (a.1 - b.1).abs() < 1e-9
        && (a.2 - b.2).abs() < 1e-9
        && (a.3 - b.3).abs() < 1e-9
}

/// A rect the decode can be handed: inside the frame, no smaller than the zoom
/// cap on either axis, and made of real numbers.
pub fn legal(r: Rect) -> Option<Rect> {
    let (x, y, w, h) = r;
    if ![x, y, w, h].iter().all(|v| v.is_finite()) {
        return None;
    }
    let w = w.clamp(MIN_SIDE_FRAC, 1.0);
    let h = h.clamp(MIN_SIDE_FRAC, 1.0);
    let x = x.clamp(0.0, 1.0 - w);
    let y = y.clamp(0.0, 1.0 - h);
    Some(if w >= 1.0 && h >= 1.0 { IDENTITY } else { (x, y, w, h) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A probe's plan opened for editing -- one shot per rect, each starting
    /// 900 frames after the one before.
    fn opened(rects: &[Rect]) -> Editor {
        let segs: Vec<(usize, Rect)> =
            rects.iter().enumerate().map(|(i, &r)| (i * 900, r)).collect();
        Editor::new(&Plan {
            auto: segs.clone(),
            segs,
            manual: false,
            grid: 24,
            escape_share: 0.03,
            placed: 0,
        })
    }

    fn edited(e: &Editor) -> Plan {
        match e.finish() {
            Answer::Edited(p) => p,
            _ => panic!("a hand-drawn rect is a plan"),
        }
    }

    /// An untouched check leaves the probe's plan exactly as it was --
    /// including its cache stamp, which a manual plan would have replaced.
    #[test]
    fn an_untouched_check_keeps_the_goblins_plan() {
        let e = opened(&[(0.1, 0.1, 0.7, 0.7), IDENTITY]);
        assert!(matches!(e.finish(), Answer::Keep));
    }

    #[test]
    fn a_drawn_rect_replaces_one_shot_and_survives_the_merge() {
        let mut e = opened(&[(0.1, 0.1, 0.7, 0.7), (0.1, 0.1, 0.7, 0.7), IDENTITY]);
        e.set(1, (0.2, 0.05, 0.75, 0.75));
        let p = edited(&e);
        assert!(p.manual);
        // three shots, three rects, none of them equal to its neighbour now
        assert_eq!(p.segs.len(), 3);
        assert!((p.segs[1].1 .0 - 0.2).abs() < 1e-12);
        assert_eq!(p.segs[1].0, 900);
        // and the probe's own rects are still there for the next check to show
        assert!((p.auto[1].1 .0 - 0.1).abs() < 1e-12);
    }

    #[test]
    fn one_rect_for_every_shot_merges_into_one_segment() {
        let mut e = opened(&[(0.1, 0.1, 0.7, 0.7), IDENTITY, (0.2, 0.2, 0.7, 0.7)]);
        e.set_all((0.15, 0.15, 0.7, 0.7));
        let p = edited(&e);
        assert_eq!(p.segs.len(), 1, "one rect throughout is one decode segment");
        assert_eq!(p.segs[0].0, 0);
    }

    /// "Auto" is a real undo: the shot goes back to the probe's rect AND stops
    /// counting as hand-drawn, so a check fully reset hands back nothing.
    #[test]
    fn auto_puts_a_shot_back_and_a_full_reset_keeps_the_plan() {
        let mut e = opened(&[(0.1, 0.1, 0.7, 0.7), IDENTITY]);
        e.set(0, (0.2, 0.2, 0.7, 0.7));
        assert_eq!(e.drawn(), 1);
        e.auto(0);
        assert!(matches!(e.finish(), Answer::Keep));
        assert!((e.segs[0].1 .0 - 0.1).abs() < 1e-12);
    }

    /// A plan that was edited opens as it was left: every shot is still there
    /// with the probe's own rect behind it, and what was drawn is an answer
    /// without being touched again.
    #[test]
    fn an_edited_plan_opens_as_it_was_left() {
        let own = [(0.1, 0.1, 0.7, 0.7), IDENTITY, (0.2, 0.2, 0.7, 0.7)];
        let mut e = opened(&own);
        e.set_all((0.15, 0.15, 0.7, 0.7));
        let mut again = Editor::new(&edited(&e));
        assert_eq!((again.segs.len(), again.drawn(), again.changed()), (3, 3, false));
        assert_eq!(edited(&again).segs, edited(&e).segs);
        again.auto(1);
        assert!(again.changed());
        assert_eq!(edited(&again).segs.len(), 3);
        again.auto_all();
        // given back is an answer too: the drawn plan must not stay in force
        assert_eq!(edited(&again).segs, opened(&own).segs);
    }

    #[test]
    fn a_frame_belongs_to_the_shot_that_started_last() {
        let e = opened(&[IDENTITY, IDENTITY, IDENTITY]);
        assert_eq!(e.shot_at(0), 0);
        assert_eq!(e.shot_at(899), 0);
        assert_eq!(e.shot_at(900), 1);
        assert_eq!(e.shot_at(99_999), 2);
    }

    /// Whatever a drag produced is checked before it can become a crop filter.
    #[test]
    fn an_impossible_rect_is_refused_or_brought_back_in() {
        assert_eq!(legal((0.0, 0.0, 1.0, 1.0)), Some(IDENTITY));
        assert!(legal((f64::NAN, 0.0, 0.5, 0.5)).is_none());
        // past the zoom cap on either axis: lifted to it
        let r = legal((0.4, 0.4, 0.2, 0.2)).unwrap();
        assert!((r.2 - MIN_SIDE_FRAC).abs() < 1e-12);
        // off the frame: brought back inside it, whole
        let r = legal((0.9, -0.5, 0.8, 0.8)).unwrap();
        assert!(r.0 + r.2 <= 1.0 + 1e-12 && r.1 >= 0.0);
    }
}
