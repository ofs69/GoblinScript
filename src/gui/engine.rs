//! The batch behind the window: a list of videos, one goblin on the GPU, and a
//! note of where every one of them stands that outlives the app.
//!
//! Three hands work on it. The SCOUT looks at each video the moment it is
//! queued -- already scripted? VR nobody has aimed? -- so every question that
//! can be asked early is asked early, not two hours in. The WORKER drafts, one
//! video at a time, and never waits on a person: it takes the videos that will
//! have a crop to check as far as that question first, so all of them are asked
//! in one go, and then drafts the lot. A question nobody is there to answer is
//! answered by the goblins once there is nothing else to do. The window only
//! ever reads the list and changes what is on it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use super::Instant;
use std::time::{Duration, SystemTime};

use anyhow::Result;
use indicatif::ProgressBar;
use serde::{Deserialize, Serialize};

use crate::cue::{self, Cue};
use super::desk::{Desk, Script};
use super::files::{self, Census, Kind, Lot, Whose};
use crate::bundle::Bundle;
use crate::settings::{Keep, Settings};
use crate::{
    autocrop, cancel, cropedit, draft, errlog, prefetch, pretrack_shared, script_dst, style, vr,
    vr_need, will_skip, Cli, Outcome, StageSink, VrMap,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Phase {
    /// The scout has not looked at it yet.
    Checking,
    Waiting,
    Working,
    /// VR, and nobody has pointed the viewport.
    NeedsAim,
    /// The crop rects are up for a look.
    NeedsCrop,
    Ready,
    /// A script was there already, and nobody said to replace it.
    Skipped,
    Failed,
    Stopped,
}

impl Phase {
    pub fn key(self) -> &'static str {
        match self {
            Phase::Checking => "board.phase.checking",
            Phase::Waiting => "board.phase.waiting",
            Phase::Working => "board.phase.working",
            Phase::NeedsAim => "board.phase.aim",
            Phase::NeedsCrop => "board.phase.crop",
            Phase::Ready => "board.phase.ready",
            Phase::Skipped => "board.phase.skipped",
            Phase::Failed => "board.phase.failed",
            Phase::Stopped => "board.phase.stopped",
        }
    }
    /// It goes nowhere until a person does something.
    pub fn needs_you(self) -> bool {
        matches!(self, Phase::NeedsAim | Phase::NeedsCrop)
    }
    pub fn over(self) -> bool {
        matches!(self, Phase::Ready | Phase::Skipped | Phase::Failed | Phase::Stopped)
    }
}

#[cfg(feature = "ui-lab")]
include!("lab/engine.rs");

/// How long nobody has to have touched the window before the goblins use their
/// own crop for a video that waits for a check.
pub const AWAY: Duration = Duration::from_secs(5 * 60);

/// Bytes the normalized copy of a second of video takes, about.
const COPY: f64 = 300_000.0;

/// The stages of a draft: where in it each one starts and how much of it it is,
/// timed on 1080p video.
const COURSE: [(&str, f32, f32); 4] = [
    ("console.stage.normalize", 0.0, 0.33),
    ("console.stage.cuts", 0.33, 0.06),
    ("console.stage.autocrop", 0.39, 0.12),
    ("console.stage.encode", 0.51, 0.49),
];

/// How one video is to be drafted.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opts {
    pub overwrite: bool,
    pub autocrop: bool,
    pub crop_edit: bool,
    /// Marked VR by hand, whatever the detector thinks.
    pub vr: bool,
    /// The model by name; empty is the bundle's default.
    pub model: String,
}

/// Recent progress within one stage. The first reading can already include
/// work prefetched during another draft. Measure only changes after that.
#[derive(Default)]
struct StageRate {
    samples: VecDeque<(Instant, f64)>,
}

impl StageRate {
    fn sample(&mut self, now: Instant, fraction: f64) {
        if let Some(&(last, previous)) = self.samples.back() {
            if fraction < previous {
                self.samples.clear();
            } else if now - last < Duration::from_millis(250) {
                return;
            }
        }
        while self.samples.front().is_some_and(|(t, _)| now - *t > Duration::from_secs(3)) {
            self.samples.pop_front();
        }
        self.samples.push_back((now, fraction));
    }

    fn per_second(&self) -> Option<f64> {
        let &(start, from) = self.samples.front()?;
        let &(end, to) = self.samples.back()?;
        let seconds = (end - start).as_secs_f64();
        (to > 0.0 && seconds >= 0.5).then(|| (to - from) / seconds)
    }
}

/// Bind an unfinished correction to its render. Old ledgers stored only
/// rectangles. An edit for a different VR view cannot be applied here.
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum ParkedCrop {
    Current { dir: PathBuf, segs: Vec<(usize, autocrop::Rect)>, shots: autocrop::Shots, manual: bool },
    Legacy(Vec<(usize, autocrop::Rect)>),
}

impl ParkedCrop {
    fn restore(&self, ask: &cropedit::Ask) -> Option<autocrop::Plan> {
        let mut plan = ask.plan.clone();
        match self {
            Self::Current { dir, segs, shots, manual } => {
                if *dir != ask.dir { return None; }
                plan.segs.clone_from(segs);
                plan.shots.clone_from(shots);
                plan.manual = *manual;
            }
            Self::Legacy(segs) => {
                plan.segs.clone_from(segs);
                plan.manual = true;
            }
        }
        plan.is_runnable().then_some(plan)
    }
}

pub struct JobState {
    pub phase: Phase,
    /// The stage in flight: its catalog key, and its counter where it has one.
    pub stage: Option<(String, Option<ProgressBar>)>,
    rate: StageRate,
    /// Stages done, as the console would have printed them.
    pub log: Vec<(String, String)>,
    pub failure: Option<errlog::Failure>,
    pub aim: Option<vr::Clip>,
    pub crop: Option<cropedit::Ask>,
    /// Its crop has been answered, by a person or for want of one, and is not
    /// asked about again until this draft is finished. It outlives the window.
    settled: bool,
    /// The rects somebody drew before putting the check off.
    drawn: Option<ParkedCrop>,
    pub cfg: Option<vr::Config>,
    /// `cfg` is somebody's answer in this session, and the next draft uses it as
    /// it is: `--vr` does not ask again, and `--no-vr` does not drop it.
    chosen: bool,
    source_ms: f64,
    pub opts: Opts,
    pub began: Option<Instant>,
    /// How long the goblins have worked on it, up to `began`.
    pub took_s: f64,
    /// How long the video runs, once somebody has looked.
    pub dur_ms: f64,
    /// How far the draft had got when its last stage ended. It never goes back,
    /// also not when a video comes back from its crop check.
    done: f32,
    /// The run of the queue it belongs to, for how far that is.
    batch: u64,
    /// The goblins used their own crop because nobody came to check it.
    pub unchecked: bool,
    /// The name of the copy made of the script this one was written over.
    pub kept: Option<String>,
    pub actions: usize,
    /// Somebody has opened it since it was drafted.
    pub seen: bool,
    /// Drafted in an earlier session: the script is on disk and the tracks have
    /// to be read back before the bench can hold it.
    pub reopen: bool,
    /// The fingerprint its working files go by, once somebody has read it.
    pub print: Option<String>,
    /// It could not be read, and nobody tries again.
    unread: bool,
    /// Files of videos that were taken off the list are still being deleted, and
    /// its own may be among them. Until they are gone it lays no claim to any.
    behind: bool,
    /// The goblins have worked on it in this queue: only then are its files the
    /// queue's to delete. Another run may have kept some on purpose.
    made: bool,
}

impl JobState {
    /// Each counter covers one pass through the video, regardless of its units.
    pub fn stage_fraction(&self) -> Option<f64> {
        let bar = self.stage.as_ref()?.1.as_ref()?;
        let total = bar.length().filter(|&n| n > 0)?;
        Some(bar.position().min(total) as f64 / total as f64)
    }

    /// Video seconds per second of work. The queue clock excludes human waits.
    pub fn speed(&self) -> Option<f64> {
        if self.dur_ms <= 0.0 || !self.dur_ms.is_finite() {
            return None;
        }
        let passes = match self.phase {
            Phase::Working => self.rate.per_second()?,
            Phase::Ready if self.took_s > 0.0 && self.took_s.is_finite() => 1.0 / self.took_s,
            _ => return None,
        };
        let speed = self.dur_ms / 1000.0 * passes;
        speed.is_finite().then_some(speed)
    }

    /// How much of its draft is behind it, 0 to 1.
    pub fn far(&self) -> f32 {
        let now = self.stage.as_ref().map_or(0.0, |(key, _)| {
            let Some((_, from, wide)) = COURSE.iter().find(|c| c.0 == key) else { return 0.0 };
            from + wide * self.stage_fraction().unwrap_or(0.0) as f32
        });
        self.done.max(now)
    }

    /// Somebody is to see its crop before it is drafted, also one that is in the
    /// cache from an earlier draft.
    fn unsettled(&self) -> bool {
        self.opts.autocrop && self.opts.crop_edit && !self.settled
    }

    /// Its crop is yet to be found and put to a person.
    fn asks(&self) -> bool {
        self.done == 0.0 && self.unsettled()
    }

    /// The crop in the cache will do: back in line with it.
    fn keep_crop(&mut self) {
        (self.crop, self.drawn, self.settled) = (None, None, true);
        self.phase = Phase::Waiting;
    }

    fn worked_s(&self) -> f64 {
        self.took_s + self.began.map_or(0.0, |t| t.elapsed().as_secs_f64())
    }
}

pub struct Job {
    pub id: u64,
    pub video: PathBuf,
    pub name: String,
    pub st: Mutex<JobState>,
    pub script: Arc<Script>,
    /// Asked to stop, so a cancel is this video's and not the batch's.
    stopped: AtomicBool,
}

impl Job {
    pub fn phase(&self) -> Phase {
        self.st.lock().unwrap().phase
    }
}

/// The bundle, as far as it has got.
pub enum Goblin {
    Waking,
    Up(Arc<Bundle>),
    /// He will not come out, and why.
    Sick(String),
}

#[derive(Default)]
pub struct Summary {
    /// Those that are looked at first are among them.
    pub waiting: usize,
    pub checking: usize,
    pub working: usize,
    pub needs_you: usize,
    pub ready: usize,
    pub unseen: usize,
    pub failed: usize,
    pub other: usize,
    /// Of the run the queue is on: how many videos it has, how many of them are
    /// through, and how much of the whole work is behind it.
    pub of: usize,
    pub through: usize,
    pub far: f32,
}

impl Summary {
    /// How many go on by themselves.
    pub fn going(&self) -> usize {
        self.waiting + self.working
    }
}

struct Inner {
    jobs: Mutex<Vec<Arc<Job>>>,
    /// Just taken off it, and the places they had.
    away: Mutex<Vec<(usize, Arc<Job>)>>,
    cv: Condvar,
    goblin: Mutex<Goblin>,
    cli: Cli,
    /// The style the next batch is drafted with.
    params: Mutex<style::Params>,
    root: PathBuf,
    ids: AtomicU64,
    /// The worker takes nothing new.
    held: AtomicBool,
    /// It holds only because the list is from an earlier session: the first
    /// answer that asks for a draft gets it going again.
    resting: AtomicBool,
    /// The list changed since it was last written down.
    dirty: AtomicBool,
    /// Bumped on every change a person should hear about.
    news: AtomicU64,
    closing: AtomicBool,
    /// Counts the runs of the queue: a new one starts when videos are queued
    /// and nothing was left to do.
    batch: AtomicU64,
    /// Seconds of work for a second of video on this computer; 0 is not known.
    pace: Mutex<f64>,
    /// When somebody last touched the window.
    touched: Mutex<Instant>,
    /// The video whose crop somebody has open right now.
    looked_at: AtomicU64,
    /// Which working files stay when their video leaves the queue.
    keep: Mutex<Keep>,
    /// Held while a folder of working files is deleted. Whoever is about to
    /// work on a video says so first and then waits for this once.
    deleting: Mutex<()>,
    /// Deletions the videos marked `behind` wait for. Changed only together with
    /// the list.
    going: Mutex<Vec<std::thread::JoinHandle<()>>>,
    /// The videos taken off the list since the app was started.
    ours: Mutex<HashSet<String>>,
    /// Those whose files go: some are in use for a moment longer.
    doomed: Mutex<HashSet<String>>,
    census: Mutex<Census>,
    /// Bumped whenever it changes.
    counted: AtomicU64,
    /// Count again now, and not when it is time to.
    recount: AtomicBool,
}

#[derive(Clone)]
pub struct Engine(Arc<Inner>);

/// One line of `board.json`.
#[derive(Serialize, Deserialize)]
struct Note {
    video: PathBuf,
    phase: Phase,
    opts: Opts,
    #[serde(default)]
    took_s: f64,
    #[serde(default)]
    actions: usize,
    #[serde(default)]
    seen: bool,
    #[serde(default)]
    settled: bool,
    #[serde(default)]
    error: Option<(Option<String>, Vec<String>)>,
    #[serde(default)]
    print: Option<String>,
    #[serde(default)]
    made: bool,
    /// Where an earlier version wrote down whose files are whose.
    #[serde(default, skip_serializing)]
    cache_dir: Option<PathBuf>,
    #[serde(default)]
    dur_ms: f64,
    #[serde(default)]
    unchecked: bool,
    #[serde(default)]
    kept: Option<String>,
    #[serde(default)]
    drawn: Option<ParkedCrop>,
    #[serde(default)]
    cfg: Option<vr::Config>,
    #[serde(default)]
    source_ms: f64,
    desk: Desk,
}

impl Engine {
    pub fn start(cli: Cli, root: PathBuf, params: style::Params, remembered: Option<String>) -> (Engine, Option<mpsc::Sender<()>>) {
        let e = Engine::idle(cli, root, params);
        let set = Settings::load();
        *e.0.pace.lock().unwrap() = set.pace;
        if !e.keeps_all() {
            *e.0.keep.lock().unwrap() = set.keep;
        }
        e.recall();
        // Loading the CUDA provider can stall the first few frames. Only a
        // launch with time for the splash should wait for the window.
        let defer = cfg!(any(feature = "cuda", not(windows)))
            && !crate::bundle::force_cpu()
            && super::splashes(&set, !e.0.cli.videos.is_empty(), !e.jobs().is_empty(), false);
        let (probe, wait) = defer.then(mpsc::channel).unzip();
        let w = e.clone();
        std::thread::spawn(move || w.work(remembered, wait));
        let s = e.clone();
        std::thread::spawn(move || s.scout());
        let c = e.clone();
        std::thread::spawn(move || c.count());
        (e, probe)
    }

    /// An empty queue, and nobody at work on it.
    fn idle(cli: Cli, root: PathBuf, params: style::Params) -> Engine {
        let keep = if cli.keep_cache { Keep::Everything } else { Keep::Nothing };
        Engine(Arc::new(Inner {
            jobs: Mutex::new(Vec::new()),
            away: Mutex::new(Vec::new()),
            cv: Condvar::new(),
            goblin: Mutex::new(Goblin::Waking),
            cli,
            params: Mutex::new(params),
            root,
            ids: AtomicU64::new(1),
            held: AtomicBool::new(false),
            resting: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
            news: AtomicU64::new(0),
            closing: AtomicBool::new(false),
            batch: AtomicU64::new(1),
            pace: Mutex::new(0.0),
            touched: Mutex::new(Instant::now()),
            looked_at: AtomicU64::new(0),
            keep: Mutex::new(keep),
            deleting: Mutex::new(()),
            going: Mutex::default(),
            ours: Mutex::default(),
            doomed: Mutex::default(),
            census: Mutex::default(),
            counted: AtomicU64::new(0),
            recount: AtomicBool::new(false),
        }))
    }

    pub fn jobs(&self) -> Vec<Arc<Job>> {
        self.0.jobs.lock().unwrap().clone()
    }
    pub fn job(&self, id: u64) -> Option<Arc<Job>> {
        self.0.jobs.lock().unwrap().iter().find(|j| j.id == id).cloned()
    }
    pub fn bundle(&self) -> Option<Arc<Bundle>> {
        match &*self.0.goblin.lock().unwrap() {
            Goblin::Up(b) => Some(b.clone()),
            _ => None,
        }
    }
    pub fn sick(&self) -> Option<String> {
        match &*self.0.goblin.lock().unwrap() {
            Goblin::Sick(e) => Some(e.clone()),
            _ => None,
        }
    }
    /// Try to wake him again, once whatever kept him in bed has been fixed.
    pub fn rouse(&self) {
        let mut g = self.0.goblin.lock().unwrap();
        if matches!(*g, Goblin::Sick(_)) {
            *g = Goblin::Waking;
        }
        drop(g);
        self.0.cv.notify_all();
    }
    pub fn root(&self) -> &Path {
        &self.0.root
    }
    pub fn held(&self) -> bool {
        self.0.held.load(Ordering::Relaxed)
    }
    pub fn news(&self) -> u64 {
        self.0.news.load(Ordering::Relaxed)
    }

    /// A number that changes with anything a screen shows of the queue, how far
    /// a video has got included.
    pub fn pulse(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (self.news(), self.held(), self.sick().is_some(), crate::viz::beat(), self.counted()).hash(&mut h);
        for j in self.jobs() {
            let mut st = j.st.lock().unwrap();
            if let Some(fraction) = st.stage_fraction() {
                st.rate.sample(Instant::now(), fraction);
                st.speed().map(|x| (x * 10.0).round() as u64).hash(&mut h);
            }
            (j.id, st.phase as u8, st.seen, st.log.len(), st.dur_ms.to_bits()).hash(&mut h);
            if let Some((key, pb)) = &st.stage {
                (key, pb.as_ref().map(|p| p.position())).hash(&mut h);
            }
        }
        h.finish()
    }

    /// The little of it that Videos shows.
    pub fn mood(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (self.sick().is_some(), self.bundle().is_some(), self.counted()).hash(&mut h);
        for j in self.jobs() {
            let st = j.st.lock().unwrap();
            (j.id, st.phase as u8, st.seen).hash(&mut h);
        }
        h.finish()
    }

    /// Somebody is at the window.
    pub fn here(&self) {
        *self.0.touched.lock().unwrap() = Instant::now();
    }

    /// Somebody has the crop of this video open, or of none.
    pub fn looking_at(&self, id: Option<u64>) {
        self.0.looked_at.store(id.unwrap_or(0), Ordering::Relaxed);
    }

    /// Seconds of work for a second of video, where anything is known of it:
    /// from earlier drafts, or from the one in hand.
    pub fn pace(&self) -> Option<f64> {
        let known = *self.0.pace.lock().unwrap();
        if known > 0.0 {
            return Some(known);
        }
        self.jobs().iter().find_map(|j| {
            let st = j.st.lock().unwrap();
            let far = st.far() as f64;
            (st.phase == Phase::Working && far > 0.2 && st.dur_ms > 0.0)
                .then(|| st.worked_s() / far / (st.dur_ms / 1000.0))
        })
    }

    fn learn_pace(&self, work_s: f64, dur_ms: f64) {
        if dur_ms <= 0.0 {
            return;
        }
        let new = work_s / (dur_ms / 1000.0);
        let mut p = self.0.pace.lock().unwrap();
        // one that found its files in the cache says little about the next
        *p = if *p > 0.0 { *p * 0.6 + new.clamp(*p / 3.0, *p * 3.0) * 0.4 } else { new };
    }

    /// How long the one on the card still takes, in seconds.
    pub fn left_of(&self, j: &Job) -> Option<f64> {
        let pace = self.pace()?;
        let st = j.st.lock().unwrap();
        (st.phase == Phase::Working && !st.reopen && st.dur_ms > 0.0)
            .then(|| st.dur_ms / 1000.0 * pace * (1.0 - st.far() as f64))
    }

    /// How many other crops there are to be checked, asked for already or not.
    pub fn crops_ahead(&self, id: u64) -> usize {
        let ahead = |st: &JobState| match st.phase {
            Phase::NeedsCrop => true,
            Phase::Checking | Phase::Waiting | Phase::Working => st.asks(),
            _ => false,
        };
        self.jobs().iter().filter(|j| j.id != id && ahead(&j.st.lock().unwrap())).count()
    }

    /// How long until everything that can go on without anybody is drafted, in
    /// seconds.
    /// `None` while nobody can tell.
    pub fn left_s(&self) -> Option<f64> {
        let pace = self.pace()?;
        let mut left = 0.0;
        for j in self.jobs() {
            let st = j.st.lock().unwrap();
            // a crop nobody checks is drafted as well; a view nobody aims is not
            if st.reopen || !matches!(st.phase, Phase::Checking | Phase::Waiting | Phase::Working | Phase::NeedsCrop) {
                continue;
            }
            // one that was looked at and has no length cannot be read, and will
            // take no time either
            if st.phase == Phase::Checking {
                return None;
            }
            left += st.dur_ms / 1000.0 * pace * (1.0 - st.far() as f64);
        }
        Some(left)
    }

    pub fn params(&self) -> style::Params {
        *self.0.params.lock().unwrap()
    }
    pub fn set_params(&self, p: style::Params) {
        *self.0.params.lock().unwrap() = p;
    }

    /// Something changed: write the list down, and wake whoever waits on it.
    pub fn touch(&self) {
        self.0.dirty.store(true, Ordering::Relaxed);
        self.0.cv.notify_all();
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary::default();
        let batch = self.0.batch.load(Ordering::Relaxed);
        let (mut all, mut behind) = (0.0, 0.0);
        for j in self.0.jobs.lock().unwrap().iter() {
            let st = j.st.lock().unwrap();
            if st.batch == batch && !matches!(st.phase, Phase::Skipped | Phase::Stopped) {
                // a long video is more of the work than a short one
                let long = st.dur_ms.max(1000.0) as f32;
                (all, behind) = (all + long, behind + long * if st.phase.over() { 1.0 } else { st.far() });
                s.of += 1;
                s.through += usize::from(st.phase.over());
            }
            s.checking += usize::from(st.phase == Phase::Checking);
            match st.phase {
                Phase::Checking | Phase::Waiting => s.waiting += 1,
                Phase::Working => s.working += 1,
                Phase::NeedsAim | Phase::NeedsCrop => s.needs_you += 1,
                Phase::Ready => {
                    s.ready += 1;
                    s.unseen += usize::from(!st.seen);
                }
                Phase::Failed => s.failed += 1,
                Phase::Skipped | Phase::Stopped => s.other += 1,
            }
        }
        s.far = if all > 0.0 { behind / all } else { 0.0 };
        s
    }

    /// What is being done to the video that is drafted.
    pub fn order(&self) -> Option<super::stage::Order> {
        self.0.jobs.lock().unwrap().iter().find_map(|j| {
            let st = j.st.lock().unwrap();
            (st.phase == Phase::Working).then(|| super::stage::Order {
                of: j.id,
                stage: st.stage.as_ref().map(|(key, _)| (key.clone(), st.stage_fraction().unwrap_or(0.0) as f32)),
                secs: (st.dur_ms / 1000.0) as f32,
            })
        })
    }

    /// The run of the queue that what is queued now belongs to.
    fn run(&self, jobs: &[Arc<Job>]) -> u64 {
        if jobs.iter().all(|j| j.phase().over()) {
            self.0.batch.fetch_add(1, Ordering::Relaxed);
        }
        self.0.batch.load(Ordering::Relaxed)
    }

    fn make(&self, video: PathBuf, phase: Phase, opts: Opts, desk: Desk) -> Arc<Job> {
        let name = video.file_name().unwrap_or_default().to_string_lossy().to_string();
        Arc::new(Job {
            id: self.0.ids.fetch_add(1, Ordering::Relaxed),
            script: Arc::new(Script::new(name.clone(), desk)),
            name,
            video,
            st: Mutex::new(JobState {
                phase,
                stage: None,
                rate: StageRate::default(),
                log: Vec::new(),
                failure: None,
                aim: None,
                crop: None,
                settled: false,
                drawn: None,
                cfg: None,
                chosen: false,
                source_ms: 0.,
                opts,
                began: None,
                took_s: 0.0,
                dur_ms: 0.0,
                done: 0.0,
                batch: 0,
                unchecked: false,
                kept: None,
                actions: 0,
                seen: false,
                reopen: false,
                print: None,
                unread: false,
                behind: false,
                made: false,
            }),
            stopped: AtomicBool::new(false),
        })
    }

    /// Queue videos. One that is on the board and still to be done is there
    /// already; one that is finished starts over in its old place. Called on the
    /// window's own thread, so the scout does the waiting for what is deleted.
    pub fn enqueue(&self, videos: Vec<PathBuf>, params: style::Params, opt: impl Fn(&Path) -> Opts) {
        // it may be one of them that comes back, and it gets a clean folder
        let going = self.taken_off().then(|| self.forget());
        let mut jobs = self.0.jobs.lock().unwrap();
        let behind = {
            let mut all = self.0.going.lock().unwrap();
            all.extend(going);
            !all.is_empty()
        };
        let run = self.run(&jobs);
        let mut at: HashMap<PathBuf, usize> = jobs.iter().enumerate().map(|(i, j)| (j.video.clone(), i)).collect();
        for v in videos {
            let opts = opt(&v);
            let fresh = self.make(v.clone(), Phase::Checking, opts.clone(), Desk::new(params, &opts.model));
            {
                let mut st = fresh.st.lock().unwrap();
                (st.batch, st.behind) = (run, behind);
            }
            match at.get(&v).copied() {
                Some(i) if jobs[i].phase().over() => {
                    {
                        let (mut st, mut old) = (fresh.st.lock().unwrap(), jobs[i].st.lock().unwrap());
                        st.drawn = old.drawn.take();
                        (st.print, st.made) = (old.print.clone(), old.made);
                    }
                    jobs[i] = fresh;
                }
                Some(_) => {}
                None => {
                    at.insert(v, jobs.len());
                    jobs.push(fresh);
                }
            }
        }
        drop(jobs);
        self.0.held.store(false, Ordering::Relaxed);
        self.touch();
    }

    /// Run it again: a failure, a stop, or a script that is to be replaced.
    pub fn retry(&self, id: u64, overwrite: bool) {
        if let Some(j) = self.job(id) {
            j.stopped.store(false, Ordering::Relaxed);
            let run = self.run(&self.jobs());
            let mut st = j.st.lock().unwrap();
            if !st.phase.over() {
                return;
            }
            st.opts.overwrite |= overwrite;
            (st.phase, st.failure) = (Phase::Checking, None);
            (st.batch, st.done, st.took_s, st.unchecked) = (run, 0.0, 0.0, false);
            st.log.clear();
        }
        self.0.held.store(false, Ordering::Relaxed);
        self.touch();
    }

    /// The jobs that can be acted on together.
    pub fn alike(&self, p: Phase) -> Vec<u64> {
        if !matches!(p, Phase::NeedsCrop | Phase::Failed | Phase::Stopped | Phase::Skipped) {
            return Vec::new();
        }
        self.jobs().iter().filter(|j| j.phase() == p).map(|j| j.id).collect()
    }

    /// A script skipped since the button was drawn was never agreed to.
    pub fn same_for_all(&self, p: Phase, ids: &[u64]) {
        if p == Phase::NeedsCrop {
            return self.trust(None);
        }
        for &id in ids {
            if self.job(id).is_some_and(|j| j.phase() == p) {
                self.retry(id, p == Phase::Skipped);
            }
        }
    }

    /// No more questions about crops: the goblins use their own for everything
    /// that is on the list now. With one that is being answered, that is about
    /// the others and the questions: what was drawn for them already is used.
    pub fn trust(&self, but: Option<u64>) {
        for j in self.jobs().iter().filter(|j| Some(j.id) != but) {
            let mut st = j.st.lock().unwrap();
            if but.is_none() {
                if let Err(e) = self.automatic(&mut st) {
                    eprintln!("{e:#}");
                    continue;
                }
            }
            if st.phase == Phase::NeedsCrop {
                self.settle(&mut st);
            }
            // the one on the card looks here before it asks
            if matches!(st.phase, Phase::Checking | Phase::Waiting | Phase::Working) {
                st.opts.crop_edit = false;
            }
        }
        self.end_rest();
        self.touch();
    }

    /// The crop a finished script was drafted with, to be changed. `None` when
    /// it had none, or its working files are not in hand.
    pub fn crop_of(&self, id: u64) -> Option<cropedit::Ask> {
        #[cfg(feature = "ui-lab")]
        if self.job(id).is_some_and(|j| j.phase() == Phase::Ready) {
            return Some(super::lab::crop(id as usize));
        }
        let (j, b) = (self.job(id)?, self.bundle()?);
        let held = j.script.held.try_lock().ok()?;
        let d = held.as_ref()?;
        let mut plan = autocrop::read_drafted(&d.cache_dir)?;
        if plan.0.shots.active.is_empty() {
            plan.0.prepare(&autocrop::shot_frames(&d.cuts_ms, b.manifest.grid_fps), vec![]);
        }
        Some(cropedit::Ask {
            name: j.name.clone(),
            video: d.norm.clone()?,
            dur_ms: d.dur_ms,
            fps: b.manifest.grid_fps,
            dir: d.cache_dir.clone(),
            gamma: plan.1,
            plan: plan.0,
        })
    }

    /// Whether a new draft would replace a script somebody worked on.
    pub fn edited(&self, j: &Job) -> bool {
        let st = j.st.lock().unwrap();
        if st.phase != Phase::Ready && !st.opts.overwrite { return false; }
        drop(st);
        !j.script.desk.lock().unwrap().take.edits.is_empty()
            || crate::keep::edited(&script_dst(&self.0.cli, &j.video))
    }

    /// An answered view is edited as a copy. Cancel leaves the sidecar,
    /// queue, draft and previous render untouched.
    pub fn view_of(&self, j: &Job) -> Option<vr::Clip> {
        let st = j.st.lock().unwrap();
        let cfg = st.cfg.clone().filter(|c| !c.skip)?;
        #[cfg(feature = "ui-lab")]
        if super::lab::has("vr") {
            return Some(vr::Clip { cfg, ..super::lab::clip(j.id as usize) });
        }
        let dur_ms = if st.source_ms > 0. { st.source_ms } else {
            crate::ffmpeg::duration_ms(&j.video).ok()?
        };
        let sidecar = vr::sidecar_path(&self.0.root, &j.video).ok()?;
        Some(vr::Clip {
            name: j.name.clone(), src: j.video.clone(), sidecar, cfg, dur_ms, src_w: 0, src_h: 0,
        })
    }

    pub fn fps(&self) -> f64 {
        self.bundle().map_or(30., |b| b.manifest.grid_fps)
    }

    pub fn manual_crop(&self, j: &Job) -> bool {
        let st = j.st.lock().unwrap();
        if !st.opts.autocrop { return false; }
        match &st.drawn {
            Some(ParkedCrop::Current { manual: true, .. } | ParkedCrop::Legacy(_)) => return true,
            _ => {}
        }
        let (Some(print), Some(c)) = (&st.print, &st.cfg) else { return false };
        let dir = self.0.root.join(format!("{print}-{}", c.key(self.fps())));
        autocrop::read_drafted(&dir).is_some_and(|(p, _)| p.manual)
    }

    fn protect(&self, j: &Job, b: &Bundle) -> Result<()> {
        j.script.protect(b, &script_dst(&self.0.cli, &j.video))
    }

    fn redraft(&self, j: &Job) {
        let mut desk = j.script.desk.lock().unwrap();
        desk.base = super::desk::Take { edits: Default::default(), ..desk.take.clone() };
        drop(desk);
        self.retry(j.id, true);
    }

    pub fn reaim(&self, j: &Job, clip: &vr::Clip) -> Result<bool> {
        let fps = self.fps();
        let phase = j.phase();
        let changed = j.st.lock().unwrap().cfg.as_ref().is_none_or(|old| old.key(fps) != clip.cfg.key(fps));
        if changed && phase == Phase::Ready {
            let b = self.bundle().ok_or_else(|| anyhow::anyhow!("the model is still loading"))?;
            self.protect(j, &b)?;
        }
        vr::save(&clip.sidecar, &clip.cfg)?;
        let mut st = j.st.lock().unwrap();
        (st.cfg, st.chosen) = (Some(clip.cfg.clone()), true);
        if changed {
            st.opts.vr = false;
            st.settled = false;
            st.drawn = None;
            st.crop = None;
            if st.phase == Phase::NeedsCrop {
                // the crop on offer is of a view that is gone
                st.dur_ms = spanned(&clip.cfg, clip.dur_ms);
                st.done = 0.0;
                st.phase = Phase::Waiting;
                self.end_rest();
            }
        }
        drop(st);
        match phase {
            Phase::Ready if changed => self.redraft(j),
            Phase::Failed | Phase::Stopped => self.retry(j.id, false),
            _ => self.touch(),
        }
        Ok(changed)
    }

    /// Draft a finished one again, through another crop. Without `redraft` the
    /// new rects cut out the same pixels, and the old ones stay: the latents on
    /// disk go by them, and another number would have them encoded again.
    pub fn recrop(&self, id: u64, ask: &cropedit::Ask, plan: &autocrop::Plan, redraft: bool) -> Result<()> {
        let Some(j) = self.job(id) else { return Ok(()) };
        if !redraft { return Ok(()); }
        let b = self.bundle().ok_or_else(|| anyhow::anyhow!("the model is still loading"))?;
        self.protect(&j, &b)?;
        autocrop::write_cached(&ask.dir, &b.manifest, plan, ask.gamma)?;
        {
            let mut st = j.st.lock().unwrap();
            (st.opts.autocrop, st.opts.vr, st.unchecked) = (true, false, false);
            st.settled = true;
            // the crop was drawn on this view's picture
            st.chosen = st.cfg.is_some();
        }
        self.redraft(&j);
        Ok(())
    }

    /// Draft one that came to nothing after all, or whose script is to be
    /// replaced, and put its crop to a person first, whatever was chosen for it.
    pub fn check_crop(&self, id: u64) {
        let Some(j) = self.job(id) else { return };
        let replace = {
            let mut st = j.st.lock().unwrap();
            if !matches!(st.phase, Phase::Skipped | Phase::Failed | Phase::Stopped) {
                return;
            }
            (st.opts.autocrop, st.opts.crop_edit, st.settled) = (true, true, false);
            st.phase == Phase::Skipped
        };
        self.retry(id, replace);
    }

    /// Read a script drafted in an earlier session back onto the bench.
    pub fn reopen(&self, id: u64) {
        if let Some(j) = self.job(id) {
            let mut st = j.st.lock().unwrap();
            if st.phase == Phase::Ready {
                st.reopen = true;
                st.phase = Phase::Waiting;
            }
        }
        self.touch();
    }

    pub fn aimed(&self, id: u64, clip: vr::Clip) {
        if let Some(j) = self.job(id) {
            let mut st = j.st.lock().unwrap();
            if st.phase == Phase::NeedsAim {
                st.source_ms = clip.dur_ms;
                st.dur_ms = spanned(&clip.cfg, clip.dur_ms);
                st.opts.vr = false;
                (st.cfg, st.aim, st.chosen) = (Some(clip.cfg), None, true);
                st.phase = Phase::Waiting;
                self.end_rest();
            }
        }
        self.touch();
    }

    /// The check is put off, and what was drawn so far waits for it.
    pub fn put_off(&self, id: u64, plan: autocrop::Plan) {
        if let Some(j) = self.job(id) {
            let mut st = j.st.lock().unwrap();
            let Some(ask) = &st.crop else { return };
            st.drawn = Some(ParkedCrop::Current {
                dir: ask.dir.clone(), segs: plan.segs.clone(), shots: plan.shots.clone(), manual: plan.manual,
            });
            if let Some(a) = &mut st.crop {
                a.plan = plan;
            }
        }
        self.touch();
    }

    /// A check that will not be made after all: what was drawn before it was
    /// put off counts, and the goblins' own crop where nothing was. `false`
    /// when it could not be written down; then the question stays open.
    fn settle(&self, st: &mut JobState) -> bool {
        if let (Some(_), Some(ask)) = (&st.drawn, &st.crop) {
            let Some(b) = self.bundle() else { return false };
            if let Err(e) = autocrop::write_cached(&ask.dir, &b.manifest, &ask.plan, ask.gamma) {
                eprintln!("{e:#}");
                return false;
            }
        }
        st.keep_crop();
        true
    }

    fn automatic(&self, st: &mut JobState) -> Result<()> {
        if let Some(ask) = &mut st.crop {
            if ask.plan.manual {
                let mut p = ask.plan.clone();
                p.reset();
                if let Some(b) = self.bundle() {
                    autocrop::write_cached(&ask.dir, &b.manifest, &p, ask.gamma)?;
                }
                ask.plan = p;
            }
        }
        st.drawn = None;
        Ok(())
    }

    /// The crop is settled: remembered where the draft looks for it, and the
    /// video goes back in line.
    pub fn cropped(&self, id: u64, answer: cropedit::Answer) -> Result<()> {
        let (Some(j), Some(b)) = (self.job(id), self.bundle()) else { return Ok(()) };
        let mut st = j.st.lock().unwrap();
        if matches!(answer, cropedit::Answer::Keep) {
            self.automatic(&mut st)?;
        }
        if let (Some(ask), cropedit::Answer::Edited(plan)) = (&st.crop, &answer) {
            autocrop::write_cached(&ask.dir, &b.manifest, plan, ask.gamma)?;
        }
        if !matches!(answer, cropedit::Answer::Park) {
            st.keep_crop();
            self.end_rest();
        }
        drop(st);
        self.touch();
        Ok(())
    }

    /// Stop one video. The rest of the batch goes on.
    pub fn stop(&self, id: u64) {
        let Some(j) = self.job(id) else { return };
        let mut st = j.st.lock().unwrap();
        match st.phase {
            Phase::Working => {
                j.stopped.store(true, Ordering::Relaxed);
                cancel::request();
            }
            p if !p.over() => {
                st.phase = Phase::Stopped;
                (st.aim, st.crop) = (None, None);
            }
            _ => {}
        }
        drop(st);
        self.touch();
    }

    /// Take nothing new until told otherwise. What is on the card finishes.
    pub fn hold(&self, on: bool) {
        self.0.held.store(on, Ordering::Relaxed);
        self.0.resting.store(false, Ordering::Relaxed);
        self.touch();
    }

    /// Take videos off the list, all but the one being worked on. Return the
    /// total that can be put back, or zero if nothing was taken this time.
    pub fn take_off(&self, ids: &[u64]) -> usize {
        let mut jobs = self.0.jobs.lock().unwrap();
        let (mut stay, mut away) = (Vec::new(), Vec::new());
        for (i, j) in jobs.drain(..).enumerate() {
            if ids.contains(&j.id) && j.phase() != Phase::Working {
                away.push((i, j));
            } else {
                stay.push(j);
            }
        }
        *jobs = stay;
        if away.is_empty() {
            return 0;
        }
        // Pop the newest group first, each group in increasing position order.
        let n = {
            let mut stack = self.0.away.lock().unwrap();
            stack.extend(away.into_iter().rev());
            stack.len()
        };
        drop(jobs);
        self.touch();
        n
    }

    /// Undo all removals covered by the notice.
    pub fn put_back(&self) {
        let mut jobs = self.0.jobs.lock().unwrap();
        let away = std::mem::take(&mut *self.0.away.lock().unwrap());
        for (i, j) in away.into_iter().rev() {
            let i = i.min(jobs.len());
            jobs.insert(i, j);
        }
        drop(jobs);
        self.touch();
    }

    /// Whether there is anything to put back.
    pub fn taken_off(&self) -> bool {
        !self.0.away.lock().unwrap().is_empty()
    }

    /// Nobody asked for them back: their working files go, but for what is to be
    /// kept, which takes as long as the disk needs. Join what is returned to
    /// know that they are gone.
    pub fn forget(&self) -> std::thread::JoinHandle<()> {
        let away = std::mem::take(&mut *self.0.away.lock().unwrap());
        let e = self.clone();
        std::thread::spawn(move || {
            if away.is_empty() {
                return;
            }
            let made = away.iter().filter(|(_, j)| j.st.lock().unwrap().made);
            let prints: Vec<String> = made.filter_map(|(_, j)| Self::print_of(j)).collect();
            e.0.ours.lock().unwrap().extend(prints.iter().cloned());
            if e.keep() == Keep::Nothing {
                e.0.doomed.lock().unwrap().extend(prints);
                e.sweep();
            }
            e.trim();
        })
    }

    /// Wait for the deletions that were under way when videos were queued. Never
    /// on the window's own thread.
    fn catch_up(&self) {
        let (going, behind) = {
            let jobs = self.0.jobs.lock().unwrap();
            let going = std::mem::take(&mut *self.0.going.lock().unwrap());
            (going, jobs.iter().filter(|j| j.st.lock().unwrap().behind).cloned().collect::<Vec<_>>())
        };
        for g in going {
            let _ = g.join();
        }
        for j in behind {
            j.st.lock().unwrap().behind = false;
        }
    }

    /// The window is gone: delete what nobody can put back any more, and hold
    /// what is kept to its limit, which may have been lowered.
    pub fn clean_up(&self) {
        self.catch_up();
        // the scout may have been first, and is waiting for them
        while self.jobs().iter().any(|j| j.st.lock().unwrap().behind) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.forget().join();
        self.trim();
        // what was still in use when its video was taken off the list
        self.sweep();
    }

    /// Move a waiting video one place up or down.
    pub fn shift(&self, id: u64, up: bool) {
        let mut jobs = self.0.jobs.lock().unwrap();
        if let Some(i) = jobs.iter().position(|j| j.id == id) {
            let k = if up { i.checked_sub(1) } else { Some(i + 1).filter(|k| *k < jobs.len()) };
            if let Some(k) = k {
                jobs.swap(i, k);
            }
        }
        drop(jobs);
        self.touch();
    }

    /// The window is going: stop what runs, and write the list down as it is.
    pub fn close(&self) {
        self.0.closing.store(true, Ordering::Relaxed);
        cancel::request();
        self.0.cv.notify_all();
        self.record();
    }

    // ---- the working files ----

    /// The fingerprint a video's files go by. It reads the video once, so never
    /// on the window's own thread. One that is left alone is not worth it.
    fn print_of(j: &Job) -> Option<String> {
        {
            let st = j.st.lock().unwrap();
            if st.print.is_some() || st.unread || st.behind || st.phase == Phase::Skipped {
                return st.print.clone();
            }
        }
        let print = crate::cache::fingerprint(&j.video).ok();
        let mut st = j.st.lock().unwrap();
        (st.print, st.unread) = (print.clone(), print.is_none());
        print
    }

    fn whose(&self) -> Whose {
        let jobs = self.0.jobs.lock().unwrap();
        // what can still be put back is as good as in the queue
        let away = self.0.away.lock().unwrap();
        Whose {
            queued: jobs.iter().chain(away.iter().map(|(_, j)| j)).filter_map(|j| j.st.lock().unwrap().print.clone()).collect(),
            ours: self.0.ours.lock().unwrap().clone(),
        }
    }

    /// Learn whose files those of an earlier session are, before any of them is
    /// taken for nobody's.
    fn know(&self) {
        for j in self.jobs() {
            Self::print_of(&j);
        }
    }

    /// Delete a folder, unless its video is in the queue (again).
    fn remove(&self, l: &Lot) -> bool {
        let _g = self.0.deleting.lock().unwrap();
        !self.whose().queued.contains(&l.print) && std::fs::remove_dir_all(&l.dir).is_ok()
    }

    /// Delete what is left of the videos that went. A file that is in use, like
    /// the copy ffmpeg is still writing, goes the next time round.
    pub fn sweep(&self) {
        let doomed = self.0.doomed.lock().unwrap().clone();
        if doomed.is_empty() {
            return;
        }
        let queued = self.whose().queued;
        let left: HashSet<String> = files::lots(&self.0.root)
            .into_iter()
            .filter(|l| doomed.contains(&l.print) && !queued.contains(&l.print) && !self.remove(l))
            .map(|l| l.print)
            .collect();
        self.0.doomed.lock().unwrap().retain(|p| !doomed.contains(p) || left.contains(p));
        self.0.recount.store(true, Ordering::Relaxed);
    }

    /// Hold what was kept to its limit.
    pub fn trim(&self) {
        let Keep::Upto(gb) = self.keep() else { return };
        self.know();
        let gone = files::over(files::lots(&self.0.root), &self.whose(), gb as u64 * 1_000_000_000, SystemTime::now());
        for l in gone {
            self.remove(&l);
        }
        self.0.recount.store(true, Ordering::Relaxed);
    }

    /// Delete all of a kind that is not in the queue, or of one video of it.
    /// Returns how many folders could not be. Never on the window's own thread.
    pub fn clear(&self, kind: Kind, print: Option<&str>) -> usize {
        self.know();
        let (whose, now) = (self.whose(), SystemTime::now());
        let all = files::lots(&self.0.root).into_iter().filter(|l| {
            kind != Kind::Queue && whose.kind(l, now) == kind && print.is_none_or(|p| p == l.print)
        });
        let left = all.filter(|l| !self.remove(l)).count();
        self.0.recount.store(true, Ordering::Relaxed);
        left
    }

    /// Delete the large files of a video that stays in the queue. A script that
    /// was open has to be read anew for the editor. `None` while somebody still
    /// works with them; otherwise join it to know whether all of them went.
    pub fn free(&self, id: u64) -> Option<std::thread::JoinHandle<bool>> {
        let print = self.job(id)?.st.lock().unwrap().print.clone()?;
        // a copy of the same video shares its files
        let same: Vec<_> = self.jobs().into_iter().filter(|j| j.st.lock().unwrap().print.as_ref() == Some(&print)).collect();
        if !same.iter().all(|j| j.phase().over() && !j.script.reading.load(Ordering::Relaxed)) {
            return None;
        }
        let mut held: Vec<_> = same.iter().map(|j| j.script.held.try_lock().ok()).collect::<Option<_>>()?;
        held.iter_mut().for_each(|h| **h = None);
        drop(held);
        let e = self.clone();
        Some(std::thread::spawn(move || {
            let mut all = true;
            for l in files::lots(&e.0.root).iter().filter(|l| l.print == print) {
                let _g = e.0.deleting.lock().unwrap();
                // a player that was just closed takes a moment to let go, and
                // somebody may have asked for the video again meanwhile
                all &= (0..10).any(|i| {
                    std::thread::sleep(Duration::from_millis(100 * i));
                    same.iter().all(|j| j.phase().over()) && files::strip(&l.dir)
                });
            }
            e.0.recount.store(true, Ordering::Relaxed);
            all
        }))
    }

    /// Whether the command line said to keep them all.
    pub fn keeps_all(&self) -> bool {
        self.0.cli.keep_cache
    }
    pub fn keep(&self) -> Keep {
        *self.0.keep.lock().unwrap()
    }
    pub fn set_keep(&self, k: Keep) {
        *self.0.keep.lock().unwrap() = k;
    }

    pub fn census(&self) -> Census {
        self.0.census.lock().unwrap().clone()
    }
    pub fn counted(&self) -> u64 {
        self.0.counted.load(Ordering::Relaxed)
    }

    /// Keeps the count of them. It asks the disk, which may be slow.
    fn count(&self) {
        while !self.0.closing.load(Ordering::Relaxed) {
            self.sweep();
            self.0.recount.store(false, Ordering::Relaxed);
            self.know();
            let lots = files::lots(&self.0.root);
            // a folder from before they had names gets one while it is known
            for l in lots.iter().filter(|l| l.name.is_none()) {
                if let Some(j) = self.jobs().iter().find(|j| j.st.lock().unwrap().print.as_ref() == Some(&l.print)) {
                    crate::cache::set_name(&l.dir, &j.name);
                }
            }
            // to the tenth of a GB, or it changes with every look
            let free = files::free_space(&self.0.root).map(|b| b / 100_000_000 * 100_000_000);
            let now = Census::take(lots, &self.whose(), free, SystemTime::now());
            if std::mem::replace(&mut *self.0.census.lock().unwrap(), now.clone()) != now {
                self.0.counted.fetch_add(1, Ordering::Relaxed);
            }
            for _ in 0..60 {
                if self.0.closing.load(Ordering::Relaxed) || self.0.recount.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }

    /// What the queue and `more_s` seconds of video on top of it still have to
    /// write, and what is free, where that is not enough.
    pub fn short_of_space(&self, more_s: f64) -> Option<(u64, u64)> {
        let b = self.bundle()?;
        let c = self.0.census.lock().unwrap();
        let m = &b.manifest;
        let rate = (m.dim * m.grid * m.grid) as f64 * m.row_hz() + COPY;
        let mut need = more_s * rate;
        for j in self.jobs() {
            let st = j.st.lock().unwrap();
            if !st.phase.over() {
                // only the folder it will be drafted in: the files of another
                // view are of no use to this one
                let view = st.cfg.as_ref().or(st.aim.as_ref().map(|a| &a.cfg)).filter(|v| !v.skip);
                let has = st.print.as_ref().map_or(0, |p| c.folder(&crate::cache::dir_name(p, view, m.grid_fps)));
                need += (st.dur_ms / 1000.0 * rate - has as f64).max(0.0);
            }
        }
        c.free.filter(|f| need as u64 > *f).map(|f| (need as u64, f))
    }

    // ---- the list on disk ----

    fn ledger(&self) -> PathBuf {
        self.0.root.join("board.json")
    }

    fn record(&self) {
        let notes: Vec<Note> = self
            .jobs()
            .iter()
            .map(|j| {
                let st = j.st.lock().unwrap();
                Note {
                    video: j.video.clone(),
                    phase: if st.reopen { Phase::Ready } else { st.phase },
                    opts: st.opts.clone(),
                    took_s: st.took_s,
                    actions: st.actions,
                    seen: st.seen,
                    settled: st.settled,
                    error: st.failure.as_ref().map(|f| (f.stage.clone(), f.causes.clone())),
                    print: st.print.clone(),
                    made: st.made,
                    cache_dir: None,
                    dur_ms: st.dur_ms,
                    unchecked: st.unchecked,
                    kept: st.kept.clone(),
                    drawn: st.drawn.clone(),
                    cfg: st.cfg.clone(),
                    source_ms: st.source_ms,
                    desk: j.script.desk.lock().unwrap().clone(),
                }
            })
            .collect();
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&self.0.root)?;
            let tmp = self.ledger().with_extension("part");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&notes)?)?;
            std::fs::rename(&tmp, self.ledger())
        };
        if let Err(e) = write() {
            eprintln!("the board could not be written down: {e}");
        }
    }

    /// Bring back the board the last session left. Whatever was on the card
    /// when it closed waits in line again, and nothing starts by itself.
    fn recall(&self) {
        let Some(notes) = std::fs::read(self.ledger())
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Note>>(&b).ok())
        else {
            return;
        };
        let mut jobs = self.0.jobs.lock().unwrap();
        for n in notes {
            let phase = if n.phase.over() { n.phase } else { Phase::Checking };
            let j = self.make(n.video, phase, n.opts, n.desk);
            {
                let mut st = j.st.lock().unwrap();
                (st.took_s, st.actions, st.seen, st.settled) = (n.took_s, n.actions, n.seen, n.settled);
                (st.dur_ms, st.unchecked) = (n.dur_ms, n.unchecked);
                let named = n.cache_dir.as_ref().and_then(|d| files::print_in(d.file_name()?.to_str()?));
                st.made = n.made || named.is_some() || n.took_s > 0.0;
                st.print = n.print.or_else(|| named.map(str::to_string));
                (st.kept, st.drawn) = (n.kept, n.drawn);
                st.source_ms = n.source_ms;
                st.cfg = n.cfg;
                if phase == Phase::Ready && st.cfg.is_none() && !self.0.cli.no_vr {
                    st.cfg = st.print.as_ref().and_then(|id| {
                        vr::load(&self.0.root.join("vr").join(format!("{id}.json")))
                    }).filter(|c| c.answered());
                }
                st.batch = u64::from(!phase.over());
                st.failure = n.error.map(|(stage, causes)| errlog::Failure {
                    what: j.name.clone(),
                    stage,
                    causes,
                });
            }
            jobs.push(j);
        }
        let left = jobs.iter().any(|j| !j.phase().over());
        self.0.held.store(left, Ordering::Relaxed);
        self.0.resting.store(left, Ordering::Relaxed);
    }

    fn end_rest(&self) {
        if self.0.resting.swap(false, Ordering::Relaxed) {
            self.0.held.store(false, Ordering::Relaxed);
        }
    }

    // ---- the scout ----

    fn scout(&self) {
        loop {
            let next = {
                let mut jobs = self.0.jobs.lock().unwrap();
                loop {
                    if self.0.closing.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some(j) = jobs.iter().find(|j| j.phase() == Phase::Checking) {
                        break j.clone();
                    }
                    if self.0.dirty.swap(false, Ordering::Relaxed) {
                        drop(jobs);
                        self.record();
                        jobs = self.0.jobs.lock().unwrap();
                        continue;
                    }
                    jobs = self
                        .0
                        .cv
                        .wait_timeout(jobs, std::time::Duration::from_millis(500))
                        .unwrap()
                        .0;
                }
            };
            self.catch_up();
            let (opts, chosen) = {
                let st = next.st.lock().unwrap();
                (st.opts.clone(), st.cfg.clone().filter(|_| st.chosen))
            };
            let cli = self.cli_for(&next.video, &opts);
            let mut found = (Phase::Waiting, None, None);
            let mut long = 0.0;
            if !next.video.exists() {
                let e = anyhow::anyhow!("the video is not there any more");
                next.st.lock().unwrap().failure = Some(errlog::Failure::of(&next.name, &e));
                found.0 = Phase::Failed;
            } else if will_skip(&cli, &next.video) {
                found.0 = Phase::Skipped;
            } else {
                (long, found) = self.view_for(&cli, &next.video, opts.vr, chosen);
            }
            if found.0 == Phase::Waiting || found.0.needs_you() {
                // the file may be another one than the last time
                if let Ok(p) = crate::cache::fingerprint(&next.video) {
                    next.st.lock().unwrap().print = Some(p);
                }
                drop(self.0.deleting.lock().unwrap());
            }
            if long <= 0.0 && found.0 == Phase::Waiting {
                // one that cannot be read says so when it is drafted
                long = crate::ffmpeg::duration_ms(&next.video).unwrap_or(0.0);
            }
            if found.0.needs_you() {
                self.ask_person();
            }
            {
                let mut st = next.st.lock().unwrap();
                // it may have been stopped while the probe ran
                if st.phase == Phase::Checking {
                    st.source_ms = long;
                    st.dur_ms = found.2.as_ref().map_or(long, |c: &vr::Config| spanned(c, long));
                    (st.phase, st.aim, st.cfg) = found;
                }
            }
            self.touch();
        }
    }

    /// How long a video runs, where that was read, and whether it waits for its
    /// view or goes on with one. `chosen` is what somebody answered already.
    #[allow(clippy::type_complexity)]
    fn view_for(
        &self, cli: &Cli, video: &Path, marked: bool, chosen: Option<vr::Config>,
    ) -> (f64, (Phase, Option<vr::Clip>, Option<vr::Config>)) {
        if cli.no_vr {
            return (0.0, (Phase::Waiting, None, chosen));
        }
        let force = cli.vr && chosen.is_none();
        let (long, need) = vr_need(video, &self.0.root, marked, force);
        (long, match need {
            Some(n) if n.fresh || marked || force => (Phase::NeedsAim, Some(n.clip), None),
            Some(n) => (Phase::Waiting, None, Some(n.clip.cfg)),
            None => (Phase::Waiting, None, None),
        })
    }

    /// There is a question. One cue calls for all that are open.
    fn ask_person(&self) {
        self.0.news.fetch_add(1, Ordering::Relaxed);
        if self.summary().needs_you == 0 {
            cue::play(Cue::NeedsYou);
        }
    }

    /// The videos to be drafted, the next one first: those with a crop to check
    /// come before the others, as far as that check.
    fn line(jobs: &[Arc<Job>]) -> Vec<Arc<Job>> {
        let mut v: Vec<_> = jobs.iter().filter(|j| j.phase() == Phase::Waiting).cloned().collect();
        v.sort_by_key(|j| !j.st.lock().unwrap().asks());
        v
    }

    /// With nothing else to do and nobody there, the crop as it stands will do
    /// for one more video. Never for the one somebody has open.
    fn answer_one(&self, jobs: &[Arc<Job>]) -> bool {
        if self.0.touched.lock().unwrap().elapsed() < AWAY || jobs.iter().any(|j| j.phase() == Phase::Checking) {
            return false;
        }
        let open = self.0.looked_at.load(Ordering::Relaxed);
        let Some(j) = jobs.iter().find(|j| j.id != open && j.phase() == Phase::NeedsCrop) else { return false };
        let mut st = j.st.lock().unwrap();
        let own = st.drawn.is_none();
        let settled = self.settle(&mut st);
        st.unchecked = settled && own;
        settled
    }

    fn cli_for(&self, video: &Path, o: &Opts) -> Cli {
        let mut c = self.0.cli.clone();
        c.videos = vec![video.to_path_buf()];
        c.force = o.overwrite;
        c.no_autocrop = !o.autocrop;
        (c.crop_edit, c.no_crop_edit) = (false, !o.crop_edit);
        c
    }

    // ---- the worker ----

    fn wake(&self, remembered: Option<String>, wait: Option<mpsc::Receiver<()>>) -> Result<Option<Bundle>> {
        crate::ffmpeg::have_tools()?;
        let c = &self.0.cli;
        let b = crate::pick_model(crate::load_bundle(c.bundle.as_deref())?, c, remembered.as_deref())?;
        crate::check_cpu_runnable(&b.manifest)?;
        if let Some(wait) = wait {
            // A stalled animation must never leave the worker waiting forever.
            let disconnected = wait.recv_timeout(Duration::from_secs(10)) == Err(mpsc::RecvTimeoutError::Disconnected);
            if disconnected || self.0.closing.load(Ordering::Relaxed) {
                return Ok(None);
            }
        }
        b.probe_gpu()?;
        Ok(Some(b.with_seed(c.env_seed)))
    }

    fn work(&self, remembered: Option<String>, mut wait: Option<mpsc::Receiver<()>>) {
        let b = loop {
            match self.wake(remembered.clone(), wait.take()) {
                Ok(Some(b)) => break Arc::new(b),
                Ok(None) => return,
                Err(e) => {
                    errlog::record_fatal(&e);
                    *self.0.goblin.lock().unwrap() = Goblin::Sick(format!("{e:#}"));
                }
            }
            // whatever is missing can be put right and tried again
            let mut jobs = self.0.jobs.lock().unwrap();
            while self.sick().is_some() {
                if self.0.closing.load(Ordering::Relaxed) {
                    return;
                }
                jobs = self.0.cv.wait(jobs).unwrap();
            }
        };
        *self.0.goblin.lock().unwrap() = Goblin::Up(b.clone());
        let c = &self.0.cli;
        let pf = prefetch::Prefetch::new(!c.no_transcode && !c.no_prefetch, c.hwaccel);
        loop {
            let (job, next) = {
                let mut jobs = self.0.jobs.lock().unwrap();
                loop {
                    if self.0.closing.load(Ordering::Relaxed) {
                        return;
                    }
                    // a script somebody wants to look at now goes before the
                    // line, and through a hold: it costs seconds
                    let open = jobs.iter().find(|j| {
                        let st = j.st.lock().unwrap();
                        st.phase == Phase::Waiting && st.reopen
                    });
                    if let Some(j) = open {
                        break (j.clone(), None);
                    }
                    if !self.held() {
                        let mut line = Self::line(&jobs).into_iter();
                        if let Some(j) = line.next() {
                            break (j, line.next());
                        }
                        if self.answer_one(&jobs) {
                            continue;
                        }
                    }
                    jobs = self.0.cv.wait_timeout(jobs, Duration::from_secs(5)).unwrap().0;
                }
            };
            cancel::reset();
            {
                let mut st = job.st.lock().unwrap();
                if st.phase != Phase::Waiting {
                    continue;
                }
                st.phase = Phase::Working;
                st.made = true;
                st.began = Some(Instant::now());
                st.log.clear();
            }
            self.touch();
            self.one(&b, &job, next, &pf);
            // a stop was that video's; the bench's own passes read the same flag
            if !self.0.closing.load(Ordering::Relaxed) {
                cancel::reset();
            }
            let s = self.summary();
            if job.phase() == Phase::Ready && s.waiting + s.needs_you == 0 {
                cue::play(Cue::Done);
            }
            self.touch();
        }
    }

    fn one(&self, b: &Arc<Bundle>, job: &Arc<Job>, next: Option<Arc<Job>>, pf: &prefetch::Prefetch) {
        // from here on nobody deletes its files, and whoever is at it is done
        Self::print_of(job);
        drop(self.0.deleting.lock().unwrap());
        let (opts, mut cfg, reopen, unsettled) = {
            let st = job.st.lock().unwrap();
            (st.opts.clone(), st.cfg.clone(), st.reopen, st.unsettled())
        };
        let mut cli = self.cli_for(&job.video, &opts);
        cli.crop_edit = unsettled;
        // drafted in an earlier session: through the view that was aimed then
        if reopen && cfg.is_none() && !cli.no_vr {
            cfg = vr::sidecar_path(&self.0.root, &job.video).ok().and_then(|p| vr::load(&p));
        }
        let dst = script_dst(&cli, &job.video);
        if reopen {
            // the script on disk is the finished one, edits and all: what the
            // decode writes on its way goes into the cache instead
            cli.out = Some(self.0.root.join("reopened"));
            (cli.crop_edit, cli.no_crop_edit) = (false, true);
            cli.force = true;
        }
        let mut vrs: VrMap = HashMap::new();
        if let Some(c) = cfg {
            vrs.insert(job.video.clone(), c);
        }
        let desk = job.script.desk.lock().unwrap().clone();
        let result = (|| -> Result<Outcome> {
            if let Some(dir) = &cli.out {
                std::fs::create_dir_all(dir)?;
            }
            // what a new draft is about to replace is worth comparing with
            if !reopen {
                job.script.keep_before(&dst);
            }
            let next = next.as_ref().map(|n| {
                let mut st = n.st.lock().unwrap();
                // it gets a head start
                st.made = true;
                if let Some(c) = st.cfg.clone() {
                    vrs.insert(n.video.clone(), c);
                }
                n.video.clone()
            });
            let model = if desk.base.pack.is_empty() { b.manifest.pack.clone() } else { desk.base.pack.clone() };
            let bb = b.select(&model)?;
            let sink: Arc<dyn StageSink> = Arc::new(Watch { job: job.clone(), engine: self.clone() });
            draft(
                &cli, &bb, &job.video, &self.0.root, &desk.base.params, 0, 1, pf,
                next.as_deref(), &vrs, Some(sink),
            )
        })();
        // the window reads the state for every picture, so nothing is read from
        // the disk while it is locked
        let result = result.map(|o| match o {
            Outcome::Drafted(mut d) => {
                if reopen {
                    let _ = std::fs::remove_file(&d.dst);
                    d.dst = dst;
                }
                let kept = d.kept.as_ref().and_then(|k| k.file_name()).map(|n| n.to_string_lossy().to_string());
                let actions = count_actions(&d.dst);
                job.script.fill(d, !reopen);
                Some((kept, actions))
            }
            Outcome::Skipped => None,
        });
        let mut st = job.st.lock().unwrap();
        // the time a person took to answer is not the goblins'
        let worked = st.worked_s();
        st.began = None;
        st.stage = None;
        st.rate.samples.clear();
        let asked = std::mem::take(&mut st.reopen);
        if !reopen {
            st.took_s = worked;
        }
        match result {
            Ok(Some((kept, actions))) => {
                let whole = Instant::now();
                if !reopen {
                    // the next draft of it is another question
                    (st.seen, st.settled) = (false, false);
                    st.kept = kept.or(st.kept.take());
                }
                let dur_ms = st.dur_ms;
                st.actions = actions;
                // before anybody sees it is ready: its files are still in use
                job.script.reading.store(true, Ordering::Relaxed);
                st.phase = Phase::Ready;
                drop(st);
                if !asked {
                    self.0.news.fetch_add(1, Ordering::Relaxed);
                }
                self.touch();
                // the other models read the video while the card is warm, so the
                // bench switches to them at once
                if !self.0.closing.load(Ordering::Relaxed) {
                    if let Err(e) = pretrack_shared(&job.script.held, b, &desk.base.params) {
                        if !cancel::is_cancel(&e) {
                            eprintln!("another model could not read {}: {e:#}", job.name);
                        }
                    }
                }
                job.script.reading.store(false, Ordering::Relaxed);
                if !reopen {
                    // the next one waits for the other models, too
                    self.learn_pace(worked + whole.elapsed().as_secs_f64(), dur_ms);
                }
            }
            Ok(None) => st.phase = Phase::Skipped,
            Err(e) if e.downcast_ref::<cropedit::Parked>().is_some() => {
                drop(st);
                self.ask_person();
                job.st.lock().unwrap().phase = Phase::NeedsCrop;
            }
            Err(e) if cancel::is_cancel(&e) => {
                let mine = job.stopped.swap(false, Ordering::Relaxed);
                st.phase = match (reopen, mine) {
                    (true, _) => Phase::Ready,
                    (_, true) => Phase::Stopped,
                    // the window closed on it: it is first in line next time
                    _ => Phase::Waiting,
                };
            }
            Err(e) => {
                let f = errlog::Failure::of(&job.name, &e);
                errlog::record(&f);
                st.failure = Some(f);
                st.phase = Phase::Failed;
                self.0.news.fetch_add(1, Ordering::Relaxed);
                cue::play(Cue::Failed);
            }
        }
    }
}

/// How much of a video its aim leaves to be drafted, in milliseconds.
fn spanned(c: &vr::Config, dur_ms: f64) -> f64 {
    let (a, z) = c.range(dur_ms);
    z - a
}

fn count_actions(path: &Path) -> usize {
    super::desk::read_script(path).map_or(0, |a| a.len())
}

/// The draft's side of the board.
struct Watch {
    job: Arc<Job>,
    engine: Engine,
}

impl Watch {
    fn at(&self, key: &str, pb: Option<ProgressBar>) {
        let mut st = self.job.st.lock().unwrap();
        st.done = st.far();
        st.rate.samples.clear();
        st.stage = Some((key.to_string(), pb));
    }
}

impl StageSink for Watch {
    fn setup(&self, key: &str) {
        self.at(key, None);
    }
    fn stage(&self, key: &str, pb: &ProgressBar) {
        self.at(key, Some(pb.clone()));
    }
    fn waiting(&self, key: &str) {
        self.at(key, None);
    }
    fn done(&self, key: &str, info: &str) {
        let mut st = self.job.st.lock().unwrap();
        st.stage = None;
        st.rate.samples.clear();
        if let Some((_, from, wide)) = COURSE.iter().find(|c| c.0 == key) {
            st.done = st.done.max(from + wide);
        }
        st.log.push((key.to_string(), console::strip_ansi_codes(info).to_string()));
    }
    fn note(&self, line: &str) {
        let line = console::strip_ansi_codes(line).to_string();
        self.job.st.lock().unwrap().log.push((String::new(), line));
    }
    fn console(&self) -> bool {
        false
    }
    fn watched(&self) -> bool {
        true
    }
    fn crop(&self, ask: &cropedit::Ask) -> Option<Result<cropedit::Answer>> {
        let mut st = self.job.st.lock().unwrap();
        let mut ask = ask.clone();
        // drawn before it was put off, in this session or an earlier one
        let drawn = st.drawn.as_ref().and_then(|p| p.restore(&ask));
        if drawn.is_none() { st.drawn = None; }
        if !st.opts.crop_edit {
            return Some(Ok(drawn.map_or(cropedit::Answer::Keep, cropedit::Answer::Edited)));
        }
        if let Some(p) = drawn {
            ask.plan = p;
        }
        st.crop = Some(ask);
        drop(st);
        self.engine.touch();
        Some(Ok(cropedit::Answer::Park))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    /// A queue of videos nobody works on, each `s` seconds long, all of them
    /// looked at already.
    fn queue(crop_edit: bool, s: &[f64]) -> Engine {
        let root = std::env::temp_dir().join("goblinscript-no-such-queue");
        let e = Engine::idle(Cli::parse_from(["goblinscript"]), root, style::Params::default());
        let videos = (0..s.len()).map(|i| PathBuf::from(format!("{i}.mp4"))).collect();
        e.enqueue(videos, style::Params::default(), |_| Opts {
            overwrite: false,
            autocrop: true,
            crop_edit,
            vr: false,
            model: String::new(),
        });
        for (j, s) in e.jobs().iter().zip(s) {
            let mut st = j.st.lock().unwrap();
            (st.phase, st.dur_ms) = (Phase::Waiting, s * 1000.0);
        }
        e
    }

    fn set(e: &Engine, i: usize, p: Phase, done: f32) {
        let j = &e.jobs()[i];
        let mut st = j.st.lock().unwrap();
        (st.phase, st.done) = (p, done);
    }

    fn line(e: &Engine) -> Vec<String> {
        Engine::line(&e.jobs()).iter().map(|j| j.name.clone()).collect()
    }

    /// Every question is asked before the long work starts, and without
    /// questions the list is worked off as it stands.
    #[test]
    fn questions_come_before_drafts() {
        let e = queue(true, &[10.0; 4]);
        // two were taken as far as their crop check, and it was answered
        set(&e, 0, Phase::Waiting, 0.51);
        set(&e, 1, Phase::Waiting, 0.51);
        assert_eq!(line(&e), ["2.mp4", "3.mp4", "0.mp4", "1.mp4"]);
        assert_eq!(line(&queue(false, &[10.0; 3])), ["0.mp4", "1.mp4", "2.mp4"]);
    }

    /// A batch nobody watches goes on with the goblins' own crops, one at a
    /// time, and never takes the one somebody has open.
    #[test]
    fn a_question_nobody_comes_for_is_answered() {
        let e = queue(true, &[10.0; 3]);
        (0..3).for_each(|i| set(&e, i, Phase::NeedsCrop, 0.51));
        assert!(!e.answer_one(&e.jobs()), "somebody was here a moment ago");
        let Some(long_ago) = Instant::now().checked_sub(AWAY + Duration::from_secs(1)) else { return };
        *e.0.touched.lock().unwrap() = long_ago;
        e.looking_at(Some(e.jobs()[0].id));
        assert!(e.answer_one(&e.jobs()));
        let got: Vec<_> = e.jobs().iter().map(|j| (j.phase(), j.st.lock().unwrap().unchecked)).collect();
        assert_eq!(got, [(Phase::NeedsCrop, false), (Phase::Waiting, true), (Phase::NeedsCrop, false)]);
        e.here();
        assert!(!e.answer_one(&e.jobs()));
    }

    /// What was drawn before a check was put off is there when it is asked
    /// again, also in the next session, and is used when it is not asked again.
    #[test]
    fn a_crop_that_was_put_off_is_not_lost() {
        let (own, mine) = (vec![(0, (0.1, 0.1, 0.7, 0.7))], vec![(0, (0.2, 0.2, 0.7, 0.7))]);
        let plan = |segs: &Vec<_>, manual| autocrop::Plan {
            shots: Default::default(),
            segs: segs.clone(), auto: own.clone(), manual, grid: 24, escape_share: 0.0, placed: 0,
        };
        let ask = cropedit::Ask {
            name: "0.mp4".into(),
            video: "0.mp4".into(),
            plan: plan(&own, false),
            dur_ms: 10_000.0,
            fps: 30.0,
            dir: std::env::temp_dir(),
            gamma: 1.0,
        };
        let e = queue(true, &[10.0]);
        let j = e.jobs()[0].clone();
        let w = Watch { job: j.clone(), engine: e.clone() };
        assert!(matches!(w.crop(&ask), Some(Ok(cropedit::Answer::Park))));
        e.put_off(j.id, plan(&mine, true));
        assert_eq!(j.st.lock().unwrap().crop.as_ref().unwrap().plan.segs, mine);
        // another session: the question comes from the probe's own plan again
        j.st.lock().unwrap().crop = None;
        assert!(matches!(w.crop(&ask), Some(Ok(cropedit::Answer::Park))));
        let shown = j.st.lock().unwrap().crop.as_ref().unwrap().plan.clone();
        assert_eq!((shown.segs, shown.auto, shown.manual), (mine.clone(), own.clone(), true));
        // no more questions, while it is on the card
        set(&e, 0, Phase::Working, 0.4);
        e.trust(Some(u64::MAX));
        assert!(matches!(w.crop(&ask), Some(Ok(cropedit::Answer::Edited(p))) if p.segs == mine));
        // the automatic crop, asked for by name
        e.trust(None);
        assert!(matches!(w.crop(&ask), Some(Ok(cropedit::Answer::Keep))));
    }

    #[cfg(feature = "ui-lab")]
    #[test]
    fn parked_shots_survive_restart_timeout_and_reset_only_on_request() {
        let (e, root) = with_files("parked-shots", &["test.mp4"]);
        let j = e.jobs()[0].clone();
        let b = Arc::new(Bundle::lab());
        let mut plan = autocrop::Plan {
            shots: Default::default(), auto: vec![(0, autocrop::IDENTITY)],
            segs: vec![(0, autocrop::IDENTITY)], manual: false,
            grid: b.manifest.grid, escape_share: 0., placed: 0,
        };
        plan.prepare(&[90, 180], vec![180]);
        let ask = cropedit::Ask {
            name: "test".into(), video: j.video.clone(), plan: plan.clone(),
            dur_ms: 10000., fps: 30., dir: root.clone(), gamma: 1.,
        };
        {
            let mut st = j.st.lock().unwrap();
            st.opts.crop_edit = true;
            st.phase = Phase::NeedsCrop;
            st.crop = Some(ask.clone());
        }
        let mut editor = cropedit::Editor::new(&plan);
        editor.join(1);
        editor.split(181);
        let cropedit::Answer::Edited(edited) = editor.finish() else { panic!() };
        e.put_off(j.id, edited);
        e.record();
        let back = Engine::idle(Cli::parse_from(["goblinscript"]), root.clone(), style::Params::default());
        back.recall();
        *back.0.goblin.lock().unwrap() = Goblin::Up(b);
        let j = back.jobs()[0].clone();
        let watch = Watch { job: j.clone(), engine: back.clone() };
        let other = cropedit::Ask { dir: root.join("other-render"), ..ask.clone() };
        assert!(j.st.lock().unwrap().drawn.as_ref().unwrap().restore(&other).is_none());
        assert!(matches!(watch.crop(&ask), Some(Ok(cropedit::Answer::Park))));
        set(&back, 0, Phase::NeedsCrop, 0.51);
        *back.0.touched.lock().unwrap() = Instant::now().checked_sub(AWAY + Duration::from_secs(1)).unwrap();
        assert!(back.answer_one(&back.jobs()));
        let saved = autocrop::read_drafted(&root).unwrap().0;
        assert_eq!(saved.shots.active, [0, 180, 181]);
        assert_eq!(saved.shots.locked, [180]);
        assert_eq!(saved.key(), plan.key());
        let mut st = j.st.lock().unwrap();
        st.crop = Some(cropedit::Ask { plan: saved, ..ask });
        back.automatic(&mut st).unwrap();
        let reset = autocrop::read_drafted(&root).unwrap().0;
        assert_eq!(reset.shots.active, [0, 90, 180]);
        assert!(!reset.manual);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A crop is put to a person once for every draft, also when it is in the
    /// cache already: not again when the same draft is tried again.
    #[test]
    fn every_draft_asks_about_its_crop_once() {
        let e = queue(true, &[10.0]);
        let id = e.jobs()[0].id;
        let asks = || e.jobs()[0].st.lock().unwrap().unsettled();
        assert!(asks());
        set(&e, 0, Phase::NeedsCrop, 0.51);
        e.cropped(id, cropedit::Answer::Park).unwrap();
        assert!(asks(), "nobody has answered");
        // stopped with the question open, it comes up again
        e.stop(id);
        e.retry(id, false);
        assert!(asks());
        set(&e, 0, Phase::NeedsCrop, 0.51);
        assert!(e.settle(&mut e.jobs()[0].st.lock().unwrap()));
        assert!(!asks());
        // answered, it does not, and it does not jump the line either
        set(&e, 0, Phase::Failed, 0.6);
        e.retry(id, false);
        assert!(!asks() && !e.jobs()[0].st.lock().unwrap().asks());
        // queued anew from the videos it is another draft
        set(&e, 0, Phase::Stopped, 0.6);
        let opts = e.jobs()[0].st.lock().unwrap().opts.clone();
        e.enqueue(vec!["0.mp4".into()], style::Params::default(), |_| opts.clone());
        assert!(asks());
    }

    /// Whatever came to nothing can be drafted through another crop, also where
    /// no crop was wanted; a script is replaced only where there is one.
    #[test]
    fn a_crop_can_be_asked_for() {
        let e = queue(false, &[10.0; 5]);
        let phases = [Phase::Skipped, Phase::Failed, Phase::Stopped, Phase::Ready, Phase::Working];
        for (i, p) in phases.into_iter().enumerate() {
            set(&e, i, p, 0.5);
            let j = &e.jobs()[i];
            (j.st.lock().unwrap().settled, j.st.lock().unwrap().opts.autocrop) = (true, false);
            e.check_crop(j.id);
        }
        let got: Vec<_> = e.jobs().iter().map(|j| { let st = j.st.lock().unwrap(); (st.phase, st.asks(), st.opts.overwrite) }).collect();
        assert_eq!(got, [
            (Phase::Checking, true, true), (Phase::Checking, true, false), (Phase::Checking, true, false),
            (Phase::Ready, false, false), (Phase::Working, false, false),
        ]);
    }

    /// The bar of a video goes one way through all of its stages, and over the
    /// break its crop check makes.
    #[test]
    fn a_draft_never_goes_back() {
        let e = queue(true, &[10.0]);
        let j = e.jobs()[0].clone();
        let w = Watch { job: j.clone(), engine: e.clone() };
        let far = || j.st.lock().unwrap().far();
        let mut last = 0.0;
        // the second time round finds everything but the last stage done
        for keys in [&["normalize", "exposure", "cuts", "autocrop"][..], &["normalize", "exposure", "cuts", "autocrop", "encode"][..]] {
            for key in keys {
                let key = format!("console.stage.{key}");
                w.setup(&key);
                let pb = ProgressBar::hidden();
                pb.set_length(4);
                w.stage(&key, &pb);
                for i in 0..=4 {
                    pb.set_position(i);
                    assert!(far() >= last, "{key} at {i}: {} after {last}", far());
                    last = far();
                }
                w.done(&key, "");
                assert!(far() >= last);
                last = far();
            }
        }
        assert!((last - 1.0).abs() < 1e-3, "{last}");
    }

    #[test]
    fn speed_tracks_only_the_current_pass_then_the_entire_draft() {
        let e = queue(true, &[120.0]);
        let job = e.jobs()[0].clone();
        let watch = Watch { job: job.clone(), engine: e.clone() };
        let pb = ProgressBar::hidden();
        pb.set_length(1000);
        pb.set_position(500);
        watch.stage("console.stage.normalize", &pb);
        let now = Instant::now();
        {
            let mut s = job.st.lock().unwrap();
            s.phase = Phase::Working;
            assert_eq!(s.stage_fraction(), Some(0.5));
            s.rate.sample(now, 0.5);
            assert_eq!(s.speed(), None);
            s.rate.sample(now + Duration::from_secs(2), 0.75);
            assert_eq!(s.speed(), Some(15.0));
            s.rate.sample(now + Duration::from_secs(5), 0.75);
            assert_eq!(s.speed(), Some(0.0));
        }
        watch.done("console.stage.normalize", "");
        watch.stage("console.stage.encode", &ProgressBar::hidden());
        let mut s = job.st.lock().unwrap();
        assert_eq!(s.stage_fraction(), None);
        assert_eq!(s.speed(), None);
        s.took_s = 40.0;
        s.phase = Phase::NeedsCrop;
        assert_eq!(s.speed(), None);
        s.phase = Phase::Ready;
        assert_eq!(s.speed(), Some(3.0));
        s.took_s = 0.0;
        assert_eq!(s.speed(), None);
        s.took_s = 12.0;
        s.dur_ms = 0.0;
        assert_eq!(s.speed(), None);
    }

    /// What is left is the video that is left to read, at the pace of this
    /// computer; a view to be aimed is not counted, a video that cannot be read takes no
    /// time, and one nobody has looked at yet is not guessed at.
    #[test]
    fn the_time_left_is_the_work_left() {
        let e = queue(false, &[100.0, 200.0, 400.0]);
        assert_eq!(e.left_s(), None);
        *e.0.pace.lock().unwrap() = 0.5;
        set(&e, 0, Phase::Working, 0.5);
        set(&e, 2, Phase::NeedsAim, 0.0);
        assert_eq!(e.left_s(), Some(25.0 + 100.0));
        let s = e.summary();
        assert_eq!((s.of, s.through, s.going()), (3, 0, 2));
        set(&e, 0, Phase::Ready, 1.0);
        assert!((e.summary().far - 100.0 / 700.0).abs() < 1e-3);
        e.jobs()[1].st.lock().unwrap().dur_ms = 0.0;
        assert_eq!(e.left_s(), Some(0.0));
        set(&e, 1, Phase::Checking, 0.0);
        assert_eq!(e.left_s(), None);
    }

    /// A new run of the queue starts from nothing, whatever is still on the
    /// list from the last one.
    #[test]
    fn a_new_batch_is_counted_by_itself() {
        let e = queue(false, &[10.0; 2]);
        (0..2).for_each(|i| set(&e, i, Phase::Failed, 0.3));
        e.retry(e.jobs()[1].id, false);
        let s = e.summary();
        assert_eq!((s.of, s.through, s.far), (1, 0, 0.0));
    }

    #[test]
    fn one_answer_does_for_all_of_a_kind() {
        let e = queue(true, &[10.0; 5]);
        for (i, p) in [Phase::Failed, Phase::Failed, Phase::Skipped, Phase::NeedsCrop].into_iter().enumerate() {
            set(&e, i, p, 0.0);
        }
        let failed = e.alike(Phase::Failed);
        assert_eq!(failed.len(), 2);
        e.same_for_all(Phase::Failed, &failed);
        assert_eq!(e.jobs().iter().filter(|j| j.phase() == Phase::Checking).count(), 2);
        assert_eq!(e.jobs()[2].phase(), Phase::Skipped);
        // the crops: the one that was asked for, and those that would be
        assert_eq!(e.crops_ahead(0), 4);
        e.same_for_all(Phase::NeedsCrop, &e.alike(Phase::NeedsCrop));
        assert_eq!((e.jobs()[3].phase(), e.crops_ahead(0)), (Phase::Waiting, 0));
        let skipped = e.alike(Phase::Skipped);
        set(&e, 4, Phase::Skipped, 0.0);
        e.same_for_all(Phase::Skipped, &skipped);
        assert_eq!(e.jobs()[2].phase(), Phase::Checking);
        assert_eq!(e.jobs()[4].phase(), Phase::Skipped);
    }

    /// A queue over a folder of its own, with a video and working files for each
    /// name, all of them made by this queue.
    /// `--vr` asks about a video until somebody has answered, and `--no-vr` keeps
    /// a view that was chosen in this session all the same.
    #[test]
    fn a_chosen_view_is_not_asked_for_again() {
        let (e, root) = with_files("chosen", &["a.mp4"]);
        let video = e.jobs()[0].video.clone();
        let mut view = vr::Config { touched: true, ..Default::default() };
        view.aim.yaw = 30.0;
        vr::save(&vr::sidecar_path(&root, &video).unwrap(), &view).unwrap();
        let ask = |flag: &str, chosen: Option<&vr::Config>| {
            let cli = Cli::parse_from(["goblinscript", flag]);
            let (_, (phase, _, cfg)) = e.view_for(&cli, &video, false, chosen.cloned());
            (phase, cfg.map(|c| c.aim.yaw))
        };
        assert_eq!(ask("--vr", None), (Phase::NeedsAim, None));
        assert_eq!(ask("--vr", Some(&view)), (Phase::Waiting, Some(30.0)));
        assert_eq!(ask("--no-vr", None), (Phase::Waiting, None));
        assert_eq!(ask("--no-vr", Some(&view)), (Phase::Waiting, Some(30.0)));
        // changing the view is such an answer
        let j = e.jobs()[0].clone();
        assert!(!j.st.lock().unwrap().chosen);
        e.reaim(&j, &vr::Clip {
            name: j.name.clone(), src: video.clone(), sidecar: vr::sidecar_path(&root, &video).unwrap(),
            cfg: view, dur_ms: 1000.0, src_w: 0, src_h: 0,
        }).unwrap();
        assert!(j.st.lock().unwrap().chosen);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The files of the old view are no use to the new one, so they do not count
    /// towards the space it needs.
    #[cfg(feature = "ui-lab")]
    #[test]
    fn a_new_view_needs_space_of_its_own() {
        let (e, root) = with_files("space", &["a.mp4"]);
        *e.0.goblin.lock().unwrap() = Goblin::Up(Arc::new(Bundle::lab()));
        let j = e.jobs()[0].clone();
        let print = crate::cache::fingerprint(&j.video).unwrap();
        let old = vr::Config { touched: true, ..Default::default() };
        let mut new = old.clone();
        new.aim.yaw = 30.0;
        let dir = root.join(crate::cache::dir_name(&print, Some(&old), e.fps()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("latents.i8"), vec![0u8; 1 << 20]).unwrap();
        *e.0.census.lock().unwrap() =
            Census::take(files::lots(&root), &files::Whose::default(), Some(100), std::time::SystemTime::now());
        let with = |cfg: &vr::Config| {
            let mut st = j.st.lock().unwrap();
            (st.phase, st.dur_ms, st.print) = (Phase::Waiting, 10.0, Some(print.clone()));
            st.cfg = Some(cfg.clone());
            drop(st);
            e.short_of_space(0.0).is_some()
        };
        assert!(!with(&old));
        assert!(with(&new));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The latents on disk go by the numbers of the crop, so one that cuts out
    /// the same pixels leaves the plan as it is.
    #[cfg(feature = "ui-lab")]
    #[test]
    fn a_subpixel_crop_keeps_the_encoded_plan() {
        let (e, root) = with_files("subpixel", &["a.mp4"]);
        let b = Arc::new(Bundle::lab());
        *e.0.goblin.lock().unwrap() = Goblin::Up(b.clone());
        let j = e.jobs()[0].clone();
        let mut plan = autocrop::Plan {
            shots: Default::default(), auto: vec![(0, (0.1, 0.1, 0.7, 0.7))],
            segs: vec![(0, (0.1, 0.1, 0.7, 0.7))], manual: false,
            grid: b.manifest.grid, escape_share: 0., placed: 0,
        };
        plan.prepare(&[], vec![]);
        autocrop::write_cached(&root, &b.manifest, &plan, 1.).unwrap();
        let ask = cropedit::Ask {
            name: "a".into(), video: j.video.clone(), plan: plan.clone(),
            dur_ms: 10000., fps: 30., dir: root.clone(), gamma: 1.,
        };
        let mut editor = cropedit::Editor::new(&plan);
        editor.set(0, (0.1001, 0.1, 0.7, 0.7));
        let redraft = editor.redraft(Some((640, 360)));
        let cropedit::Answer::Edited(nudged) = editor.finish() else { panic!() };
        assert!(!redraft && nudged.key() != plan.key());
        e.recrop(j.id, &ask, &nudged, redraft).unwrap();
        assert_eq!(autocrop::read_drafted(&root).unwrap().0.key(), plan.key());
        assert_eq!(j.phase(), Phase::Stopped, "and nothing is drafted");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn with_files(name: &str, videos: &[&str]) -> (Engine, PathBuf) {
        let root = std::env::temp_dir().join(format!("goblin_engine_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let e = Engine::idle(Cli::parse_from(["goblinscript"]), root.clone(), style::Params::default());
        let films = videos.iter().map(|v| root.join(v)).collect::<Vec<_>>();
        for f in &films {
            std::fs::write(f, f.file_name().unwrap().to_str().unwrap()).unwrap();
            put_files(&root, f);
        }
        e.enqueue(films, style::Params::default(), |_| Opts {
            overwrite: false, autocrop: false, crop_edit: false, vr: false, model: String::new(),
        });
        for j in e.jobs() {
            let mut st = j.st.lock().unwrap();
            (st.phase, st.made) = (Phase::Stopped, true);
        }
        (e, root)
    }

    fn put_files(root: &Path, video: &Path) -> PathBuf {
        let dir = root.join(crate::cache::fingerprint(video).unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("latents.i8"), [0u8; 1000]).unwrap();
        std::fs::write(dir.join("autocrop.json"), "{}").unwrap();
        dir
    }

    /// A video that was stopped or has failed leaves nothing behind either, for
    /// every view it was aimed at -- once it cannot be put back any more.
    #[test]
    fn a_removed_video_takes_its_files_along_whatever_became_of_it() {
        let (e, root) = with_files("removed", &["a.mp4", "b.mp4", "c.mp4"]);
        let jobs = e.jobs();
        let (a, b, c) = (&jobs[0], &jobs[1], &jobs[2]);
        let dir = |j: &Job| root.join(crate::cache::fingerprint(&j.video).unwrap());
        let view = PathBuf::from(format!("{}-0123456789ab", dir(a).display()));
        std::fs::create_dir_all(&view).unwrap();
        std::fs::write(root.join("board.json"), "[]").unwrap();
        e.know();
        assert_eq!(e.take_off(&[a.id]), 1);
        assert_eq!(e.take_off(&[c.id]), 2);
        e.sweep();
        assert!(dir(a).exists() && dir(c).exists() && e.whose().queued.len() == 3, "both can still be put back");
        e.forget().join().unwrap();
        assert!(!dir(a).exists() && !dir(c).exists() && !view.exists());
        assert!(dir(b).exists() && a.video.exists() && c.video.exists() && root.join("board.json").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Queueing does not wait for what is still being deleted, and a video that
    /// comes back meanwhile starts with a clean folder all the same.
    #[test]
    fn queueing_does_not_wait_for_what_is_deleted() {
        let (e, root) = with_files("again", &["a.mp4", "b.mp4"]);
        let a = e.jobs()[0].clone();
        e.know();
        let dir = root.join(a.st.lock().unwrap().print.clone().unwrap());
        e.take_off(&[a.id]);
        // a deletion that takes as long as this is held
        let slow = e.0.deleting.lock().unwrap();
        let opts = a.st.lock().unwrap().opts.clone();
        e.enqueue(vec![a.video.clone()], style::Params::default(), |_| opts.clone());
        let back = e.jobs()[1].clone();
        assert!(back.video == a.video && back.phase() == Phase::Checking && dir.exists());
        e.know();
        assert!(back.st.lock().unwrap().print.is_none(), "it would keep the old files");
        drop(slow);
        e.catch_up();
        assert!(!dir.exists());
        e.know();
        assert!(back.st.lock().unwrap().print.is_some());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What another run kept on purpose is not this queue's to delete, and
    /// neither is what a copy of the video still needs.
    #[test]
    fn a_removed_video_leaves_what_is_not_its_own() {
        let (e, root) = with_files("others", &["a.mp4", "b.mp4", "c.mp4"]);
        let js = e.jobs();
        std::fs::copy(&js[1].video, &js[2].video).unwrap();
        js[0].st.lock().unwrap().made = false;
        e.know();
        e.take_off(&[js[0].id, js[1].id]);
        e.forget().join().unwrap();
        for j in &js[..2] {
            assert!(root.join(crate::cache::fingerprint(&j.video).unwrap()).exists());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// With a limit they stay, as "finished" or "interrupted", until it is
    /// reached; asked for by name they go at once.
    #[test]
    fn what_is_kept_can_be_deleted_by_kind() {
        let (e, root) = with_files("kept", &["a.mp4", "b.mp4"]);
        let js = e.jobs();
        e.set_keep(Keep::Upto(25));
        e.know();
        let dir = |i: usize| root.join(js[i].st.lock().unwrap().print.clone().unwrap());
        std::fs::write(dir(0).join("meta.json"), "{}").unwrap();
        e.take_off(&[js[0].id, js[1].id]);
        e.forget().join().unwrap();
        assert!(dir(0).exists() && dir(1).exists());
        assert_eq!(e.clear(Kind::Queue, None), 0);
        assert_eq!(e.clear(Kind::Broken, None), 0);
        assert!(dir(0).exists() && !dir(1).exists());
        assert_eq!(e.clear(Kind::Done, Some("0123456789abcdef")), 0);
        assert!(dir(0).exists(), "another video was meant");
        let print = js[0].st.lock().unwrap().print.clone();
        assert_eq!(e.clear(Kind::Done, print.as_deref()), 0);
        assert!(!dir(0).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Space is freed only where nobody works, and the crop stays.
    #[test]
    fn freeing_a_video_waits_for_whoever_has_it() {
        let (e, root) = with_files("free", &["a.mp4"]);
        let j = e.jobs()[0].clone();
        e.know();
        let dir = root.join(j.st.lock().unwrap().print.clone().unwrap());
        j.st.lock().unwrap().phase = Phase::Working;
        assert!(e.free(j.id).is_none());
        j.st.lock().unwrap().phase = Phase::Ready;
        let busy = j.script.held.lock().unwrap();
        assert!(e.free(j.id).is_none());
        drop(busy);
        j.script.reading.store(true, Ordering::Relaxed);
        assert!(e.free(j.id).is_none());
        j.script.reading.store(false, Ordering::Relaxed);
        assert!(e.free(j.id).unwrap().join().unwrap());
        assert!(!dir.join("latents.i8").exists() && dir.join("autocrop.json").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The queue an earlier version wrote down says whose files are whose in its
    /// own way.
    #[test]
    fn an_older_queue_still_owns_its_files() {
        let (e, root) = with_files("older", &["a.mp4"]);
        e.jobs()[0].st.lock().unwrap().phase = Phase::Ready;
        e.record();
        let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(e.ledger()).unwrap()).unwrap();
        let note = v[0].as_object_mut().unwrap();
        note.remove("print");
        note.remove("made");
        note.insert("cache_dir".into(), root.join("0123456789abcdef-0123456789ab").to_str().unwrap().into());
        std::fs::write(e.ledger(), v.to_string()).unwrap();
        let back = Engine::idle(Cli::parse_from(["goblinscript"]), root.clone(), style::Params::default());
        back.recall();
        let j = back.jobs()[0].clone();
        let st = j.st.lock().unwrap();
        assert_eq!((st.print.as_deref(), st.made), (Some("0123456789abcdef"), true));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
