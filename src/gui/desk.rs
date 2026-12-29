//! What lies on the bench: one script, how it is styled, what a hand changed on
//! it -- and the thread that writes it down.
//!
//! Every change goes one way: the desk is changed, a wish for a re-style goes
//! to the styler, and the newest look that comes back is what is drawn. The
//! window never waits for a decode, and never holds a draft's lock.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc, Mutex};
use std::time::SystemTime;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::player::Reel;
use crate::bundle::Bundle;
use crate::style::{lay_in, Action, Edits, Params, Passage};
use crate::{artifacts, autocrop, cancel, keep, retrack, seed_for, style, style_draft, write_styled, DraftOut, Held, Styled};

/// The line under the script.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Rival {
    #[default]
    None,
    /// Another model, with this script's own knobs.
    Model(String),
    /// A version of this script somebody set aside.
    Pinned,
    /// The script this draft replaced.
    Before,
    /// Any funscript on disk.
    File(PathBuf),
}

/// One version of a script: everything that decides what is written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub params: Params,
    /// The model, by pack name. Empty until the draft says.
    pub pack: String,
    #[serde(default)]
    pub edits: Edits,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Desk {
    #[serde(flatten)]
    pub take: Take,
    /// The version it was drafted as.
    pub base: Take,
    #[serde(default)]
    pub pinned: Option<Take>,
    #[serde(default)]
    pub rival: Rival,
    /// Where the playhead was left, and how much of the strip was in view: a
    /// script is come back to where it was put down.
    #[serde(default)]
    pub at_ms: f64,
    #[serde(default = "ten")]
    pub span_s: f64,
    /// The cut speed from before smoothing was switched off.
    #[serde(default)]
    pub ease: Option<f64>,
    /// The file as this app last wrote it, so a change made elsewhere is
    /// noticed before it is written over.
    #[serde(default)]
    pub stamp: Option<u64>,
    /// A bench write is outstanding or its last attempt failed.
    #[serde(default)]
    pub pending: bool,
}

fn ten() -> f64 {
    10.0
}

impl Desk {
    pub fn new(params: Params, pack: &str) -> Desk {
        let take = Take { params, pack: pack.to_string(), edits: Edits::default() };
        Desk {
            base: take.clone(),
            take,
            pinned: None,
            rival: Rival::None,
            at_ms: 0.0,
            span_s: ten(),
            ease: None,
            stamp: None,
            pending: false,
        }
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/desk.rs");

type Moved = Arc<dyn Fn(&Params) + Send + Sync>;

/// One script the bench can show.
pub struct Script {
    pub name: String,
    pub held: Held,
    pub desk: Mutex<Desk>,
    /// Another model is reading its latents, without holding the draft.
    pub reading: AtomicBool,
    before: Mutex<Option<Vec<Action>>>,
    /// Told about every accepted style: the API's session reads it.
    pub moved: Option<Moved>,
}

impl Script {
    pub fn new(name: String, desk: Desk) -> Script {
        Script {
            name,
            held: Held::default(),
            desk: Mutex::new(desk),
            reading: AtomicBool::new(false),
            before: Mutex::new(None),
            moved: None,
        }
    }

    /// A script somebody else drafted and still holds.
    pub fn of(held: &Held, params: &Params, moved: Option<Moved>) -> Script {
        let (name, pack, dst) = held
            .lock()
            .unwrap()
            .as_ref()
            .map_or_else(Default::default, |d| (d.name.clone(), d.pack.clone(), d.dst.clone()));
        let mut desk = Desk::new(*params, &pack);
        desk.stamp = stamp(&dst);
        Script { held: held.clone(), moved, ..Script::new(name, desk) }
    }

    /// The draft landed. `fresh` when it wrote the script just now.
    pub fn fill(&self, d: DraftOut, fresh: bool) {
        // read before the lock, which the window takes too
        let now = fresh.then(|| stamp(&d.dst));
        let mut desk = self.desk.lock().unwrap();
        let Desk { take, base, .. } = &mut *desk;
        for t in [take, base] {
            if t.pack.is_empty() {
                t.pack = d.pack.clone();
            }
        }
        if let Some(now) = now {
            desk.stamp = now;
            desk.pending = false;
            desk.take = desk.base.clone();
        }
        drop(desk);
        *self.held.lock().unwrap() = Some(d);
    }

    /// Serialize with the bench writer. If its most recent save failed or
    /// is still queued, finish that exact take before authorizing a redraft.
    pub fn protect(&self, bundle: &Bundle, dst: &Path) -> Result<()> {
        let mut held = self.held.lock().unwrap();
        let desk = self.desk.lock().unwrap().clone();
        if desk.pending {
            let d = held.as_mut().context("open the script to finish saving its edits")?;
            let (s, bb) = version(d, bundle, &desk.take)?;
            save_theirs(dst, desk.stamp)?;
            keep::work(dst)?;
            let bytes = crate::styled_bytes(&s, &bb.manifest, &desk.take.params, &desk.take.edits)?;
            if !desk.take.edits.is_empty() { keep::copy_bytes(dst, &bytes)?; }
            crate::cache::replace(dst, &bytes)?;
            let mut current = self.desk.lock().unwrap();
            current.stamp = stamp(dst);
            current.pending = false;
        }
        keep::work(dst)?;
        Ok(())
    }

    /// Keep what is about to be written over, to compare the new draft with.
    pub fn keep_before(&self, dst: &Path) {
        *self.before.lock().unwrap() = read_script(dst);
    }
    pub fn has_before(&self) -> bool {
        self.before.lock().unwrap().is_some()
    }
}

/// Any funscript's actions, in order. `None` when it is not one.
pub fn read_script(path: &Path) -> Option<Vec<Action>> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let mut a: Vec<Action> = v
        .get("actions")?
        .as_array()?
        .iter()
        .filter_map(|a| {
            Some(Action {
                at: a.get("at")?.as_f64()?.round() as i64,
                pos: (a.get("pos")?.as_f64()?.round() as i64).clamp(0, 100),
            })
        })
        .collect();
    a.sort_by_key(|a| a.at);
    Some(a)
}

/// FNV-1a: it has to read the same after an update of the compiler as before.
fn stamp(path: &Path) -> Option<u64> {
    let bytes = std::fs::read(path).ok()?;
    Some(bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)))
}

/// A script on disk that is not the one this app wrote is somebody's work:
/// set aside beside it before anything is written over it. `None` when there
/// was nothing to save.
fn save_theirs(path: &Path, ours: Option<u64>) -> Result<Option<PathBuf>> {
    match stamp(path) {
        Some(now) if ours != Some(now) => {}
        _ => return Ok(None),
    }
    keep::set_aside(path).map(Some)
}

/// Everything there is to draw about a script at one moment. Times are on the
/// source clock, like the script itself.
#[derive(Default)]
pub struct Look {
    pub idx: usize,
    pub actions: Vec<Action>,
    pub rival: Vec<Action>,
    pub filler: Vec<[i64; 2]>,
    pub artifacts: Vec<[i64; 2]>,
    pub cuts: Vec<f64>,
    /// Confidence, thinned to what a screen can show: (ms, 0..1).
    pub conf: Vec<(f64, f32)>,
    /// Where the two scripts part: every stretch that differs.
    pub diffs: Vec<[i64; 2]>,
    pub t0: f64,
    pub dur: f64,
    pub crop: Option<autocrop::View>,
    pub reel: Option<(Reel, (usize, usize))>,
    pub dst: PathBuf,
    /// Another program had changed the file; its version is here now.
    pub saved: Option<PathBuf>,
    pub error: Option<String>,
}

pub struct Wish {
    pub idx: usize,
    pub script: Arc<Script>,
    /// Write the script too: something was changed, not just looked at.
    pub write: bool,
    /// A passage that is only being looked at. It is never written.
    pub trial: Option<Passage>,
}

pub struct Styler {
    tx: mpsc::Sender<Wish>,
    out: Arc<Mutex<Option<Look>>>,
    /// Wishes sent and looks that came back, to know whether one is out.
    busy: Arc<std::sync::atomic::AtomicUsize>,
}

impl Styler {
    pub fn new(bundle: Arc<Bundle>) -> Styler {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (tx, rx) = mpsc::channel::<Wish>();
        let out: Arc<Mutex<Option<Look>>> = Arc::default();
        let busy = Arc::new(AtomicUsize::new(0));
        let (put, left) = (out.clone(), busy.clone());
        if cfg!(feature = "ui-lab") {
            return Styler { tx, out, busy };
        }
        std::thread::spawn(move || {
            let mut sizes = Sizes::new();
            while let Ok(first) = rx.recv() {
                let mut wishes = vec![first];
                wishes.extend(rx.try_iter());
                let n = wishes.len();
                // the newest wish for a script stands for every one before it
                let mut todo: Vec<Wish> = Vec::new();
                for w in wishes {
                    match todo.iter().position(|t| t.idx == w.idx) {
                        Some(i) => {
                            let write = todo.remove(i).write || w.write;
                            todo.push(Wish { write, ..w });
                        }
                        None => todo.push(w),
                    }
                }
                for w in todo {
                    let look = work(&bundle, &w, &mut sizes)
                        .unwrap_or_else(|e| Look { idx: w.idx, error: Some(format!("{e:#}")), ..Look::default() });
                    *put.lock().unwrap() = Some(look);
                }
                left.fetch_sub(n, Ordering::Release);
            }
        });
        Styler { tx, out, busy }
    }

    pub fn ask(&self, w: Wish) {
        #[cfg(feature = "ui-lab")]
        if cfg!(feature = "ui-lab") {
            self.lab_answer(&w);
            return;
        }
        self.busy.fetch_add(1, std::sync::atomic::Ordering::Acquire);
        let _ = self.tx.send(w);
    }
    pub fn take(&self) -> Option<Look> {
        self.out.lock().unwrap().take()
    }
    pub fn busy(&self) -> bool {
        self.busy.load(std::sync::atomic::Ordering::Acquire) > 0
    }
}

/// The tracks a version needs, in hand: a head pass when nobody made them yet.
fn hand(d: &mut DraftOut, bundle: &Bundle, t: &Take) -> Result<Bundle> {
    let bb = bundle.select(if t.pack.is_empty() { &d.pack } else { &t.pack })?;
    let seed = seed_for(&bb, &t.params);
    let key = (bb.trunk(), seed);
    if (d.trunk == key.0 && d.tracks_seed == seed) || d.shelf.contains_key(&key) {
        retrack(d, &bb, seed)?;
    } else {
        let _turn = cancel::borrow_gpu();
        retrack(d, &bb, seed)?;
    }
    Ok(bb)
}

/// One version of a script, its passages out of the models they were given to.
/// The version's own model is the one left in hand.
fn version(d: &mut DraftOut, bundle: &Bundle, t: &Take) -> Result<(Styled, Bundle)> {
    let own = if t.pack.is_empty() { d.pack.clone() } else { t.pack.clone() };
    let theirs: Vec<&Passage> = t.edits.passages.iter().filter(|p| p.pack != own).collect();
    let mut packs: Vec<&str> = theirs.iter().map(|p| p.pack.as_str()).collect();
    packs.sort();
    packs.dedup();
    // cuts in a passage the model has anyway are its own
    let edits = Edits { passages: theirs.iter().map(|p| (*p).clone()).collect(), ..t.edits.clone() };
    let mut others = Vec::new();
    for pack in packs {
        let bb = hand(d, bundle, &Take { pack: pack.to_string(), ..t.clone() })?;
        others.push((pack, style_draft(d, &bb.manifest, &t.params, &edits.of(Some(pack)))));
    }
    let bb = hand(d, bundle, t)?;
    let mut s = style_draft(d, &bb.manifest, &t.params, &edits.of(None));
    for p in &theirs {
        let Some((_, other)) = others.iter().find(|o| o.0 == p.pack) else { continue };
        s.actions = lay_in(&s.actions, &other.actions, p.from, p.to, t.params.cut_ease, &edits.set());
        s.filler = spliced(&s.filler, &other.filler, p);
    }
    if !theirs.is_empty() {
        (s.artifacts, s.art_rate) = artifacts::artifact_events(&s.actions);
    }
    Ok((s, bb))
}

/// The spans of one list outside of a passage, and of the other inside of it.
fn spliced(own: &[[i64; 2]], other: &[[i64; 2]], p: &Passage) -> Vec<[i64; 2]> {
    let part = |l: &[[i64; 2]], a: i64, z: i64| l.iter().map(|s| [s[0].max(a), s[1].min(z)]).filter(|s| s[1] > s[0]).collect::<Vec<_>>();
    [part(own, i64::MIN, p.from), part(other, p.from, p.to), part(own, p.to, i64::MAX)].concat()
}

/// What a desk writes, and the line under it. The compared line is made first,
/// so the script's own model is the one left in hand.
pub fn compose(
    d: &mut DraftOut,
    bundle: &Bundle,
    desk: &Desk,
    before: Option<Vec<Action>>,
) -> Result<(Styled, Vec<Action>, Bundle)> {
    let other = match &desk.rival {
        // that model alone, whatever passages the script has
        Rival::Model(m) => Some(Take {
            pack: m.clone(),
            edits: Edits { passages: Vec::new(), ..desk.take.edits.clone() },
            ..desk.take.clone()
        }),
        Rival::Pinned => desk.pinned.clone(),
        _ => None,
    };
    let rival = match (&desk.rival, other) {
        (_, Some(t)) => version(d, bundle, &t)?.0.actions,
        (Rival::Before, _) => before.unwrap_or_default(),
        (Rival::File(p), _) => read_script(p).unwrap_or_default(),
        _ => Vec::new(),
    };
    let (s, bb) = version(d, bundle, &desk.take)?;
    Ok((s, rival, bb))
}

/// The frame size of a video that was looked at, and the state it was in. Asking
/// ffprobe costs more than a restyle, and every change is one.
type Sizes = HashMap<PathBuf, ((u64, Option<SystemTime>), (usize, usize))>;

fn size_of(video: &Path, sizes: &mut Sizes) -> Result<(usize, usize)> {
    let m = std::fs::metadata(video)?;
    let now = (m.len(), m.modified().ok());
    if let Some((_, dims)) = sizes.get(video).filter(|s| s.0 == now) {
        return Ok(*dims);
    }
    let dims = crate::ffmpeg::dims(video)?;
    sizes.insert(video.to_path_buf(), (now, dims));
    Ok(dims)
}

fn work(bundle: &Bundle, w: &Wish, sizes: &mut Sizes) -> Result<Look> {
    let mut guard = w.script.held.lock().unwrap();
    let mut desk = w.script.desk.lock().unwrap().clone();
    let before = w.script.before.lock().unwrap().clone();
    let d = guard.as_mut().context("this script is not in hand")?;
    let mut saved = None;
    let mut made = None;
    if w.write || w.trial.is_none() {
        made = Some(compose(d, bundle, &desk, before.clone())?);
    }
    if let Some((s, _, bb)) = made.as_ref().filter(|_| w.write && desk.pending) {
        saved = save_theirs(&d.dst, desk.stamp)?;
        write_styled(&d.dst, s, &bb.manifest, &desk.take.params, &desk.take.edits)?;
        let mut current = w.script.desk.lock().unwrap();
        current.stamp = stamp(&d.dst);
        current.pending = current.take != desk.take;
        drop(current);
        if let Some(moved) = &w.script.moved {
            moved(&desk.take.params);
        }
    }
    // looked at only once what is written has been written without it
    if let Some(p) = &w.trial {
        desk.take.edits.give(p.clone());
        made = Some(compose(d, bundle, &desk, before)?);
    }
    let (s, rival, bb) = made.context("nothing was made")?;
    let video = d.norm.clone().unwrap_or_else(|| d.src.clone());
    let dims = size_of(&video, sizes)?;
    let every = (d.tracks.conf.len() / 3000).max(1);
    Ok(Look {
        idx: w.idx,
        diffs: if rival.is_empty() { Vec::new() } else { diffs(&s.actions, &rival) },
        actions: s.actions,
        rival,
        filler: s.filler,
        artifacts: s.artifacts,
        cuts: d.cuts_ms.iter().map(|c| c + d.t0_ms).collect(),
        conf: d
            .times
            .iter()
            .zip(&d.tracks.conf)
            .step_by(every)
            .filter(|(_, c)| c.is_finite())
            .map(|(t, c)| (t + d.t0_ms, *c as f32))
            .collect(),
        t0: d.t0_ms,
        dur: d.dur_ms,
        crop: d.crop.clone(),
        reel: Some((
            Reel {
                video,
                sound: Some((d.src.clone(), d.t0_ms)),
                dur_ms: d.dur_ms,
                fps: bb.manifest.grid_fps,
            },
            dims,
        )),
        dst: d.dst.clone(),
        saved,
        error: None,
    })
}

/// Two scripts this far apart feel different.
const APART: f64 = 12.0;

fn diffs(a: &[Action], b: &[Action]) -> Vec<[i64; 2]> {
    let end = a.last().map_or(0, |x| x.at).max(b.last().map_or(0, |x| x.at));
    let mut out: Vec<[i64; 2]> = Vec::new();
    for t in (0..=end).step_by(50) {
        if (style::level_at(a, t as f64) - style::level_at(b, t as f64)).abs() >= APART {
            // one stretch, until they have agreed for a second
            match out.last_mut().filter(|d| t - d[1] <= 1000) {
                Some(d) => d[1] = t,
                None => out.push([t, t]),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(at: i64, pos: i64) -> Action {
        Action { at, pos }
    }

    #[test]
    fn the_two_scripts_part_where_they_part() {
        let one = [a(0, 0), a(1000, 100), a(2000, 0), a(10_000, 0), a(11_000, 100)];
        let two = [a(0, 0), a(1000, 100), a(2000, 0), a(10_000, 0), a(11_000, 20)];
        assert!(diffs(&one, &one).is_empty());
        let d = diffs(&one, &two);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!((10_000..10_300).contains(&d[0][0]) && d[0][1] == 11_000, "{d:?}");
    }

    /// Somebody else's work is never written over without a copy of it, and
    /// our own is not copied every time a knob turns.
    #[test]
    fn a_script_changed_elsewhere_is_kept() {
        let dir = std::env::temp_dir().join(format!("goblin-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("clip.funscript");
        std::fs::write(&f, "ours").unwrap();
        let ours = stamp(&f);
        assert!(save_theirs(&f, ours).unwrap().is_none());
        std::fs::write(&f, "theirs").unwrap();
        let kept = save_theirs(&f, ours).unwrap().expect("a copy");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "theirs");
        std::fs::write(&f, "theirs again").unwrap();
        let second = save_theirs(&f, ours).unwrap().expect("a second copy");
        assert_ne!(kept, second);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "theirs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_desk_survives_the_board_file() {
        let mut d = Desk::new(Params::default(), "house");
        d.take.edits.pins.push(a(1200, 40));
        d.take.edits.give(Passage { from: 2000, to: 4000, pack: "other".into() });
        d.take.edits.place(a(1500, 60));
        d.pinned = Some(d.take.clone());
        d.rival = Rival::Model("other".into());
        d.at_ms = 1234.5;
        let back: Desk = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back.take, d.take);
        assert_eq!(back.pinned, d.pinned);
        assert_eq!(back.rival, d.rival);
        assert_eq!(back.at_ms, d.at_ms);
        // one that was written before there were passages
        let old = serde_json::to_string(&d).unwrap().replace(r#","passages":[{"from":2000,"to":4000,"pack":"other"}]"#, "");
        assert!(!old.contains("passages"));
        assert_eq!(serde_json::from_str::<Desk>(&old).unwrap().take.edits.pins, d.take.edits.pins);
    }
}
