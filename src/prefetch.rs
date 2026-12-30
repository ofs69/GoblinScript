//! Normalizing the NEXT video while the goblins work on this one.
//!
//! The pipeline's stages are not all on the same machine. `normalize` is
//! libx264 on the CPU; `shot cuts`, `encode` and `model` are the GPU. Run
//! strictly in sequence -- which is what a batch loop does -- each one idles
//! the other's hardware for its whole duration.
//!
//! That used to be a rounding error and is not any more. The encoder went from
//! ~13 s per minute of video to ~3.4 s (see `export_bundle.fuse_attention`),
//! while the transcode stayed at 3-6 s: the CPU stage is now the *larger* half
//! of a draft. Overlapping the two is free wall clock, and an overnight batch
//! is where it pays.
//!
//! One video ahead, never more. The gain is already collected at one (the next
//! transcode has a whole draft to hide behind) and each one in flight is
//! another normalized copy on disk.
//!
//! A head start is only ever an OPTIMIZATION: every path here degrades to
//! "the main loop transcodes it itself". Failures are swallowed on purpose --
//! a video that cannot be transcoded must produce its error in the draft that
//! the user is watching, with that video's name on it, not from a thread that
//! ran ten minutes earlier.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::bundle::Manifest;
use crate::cache::Cache;

/// Shared by both normalization paths so even a long video advances
/// between samples of the live speed.
pub const SCALE: u64 = 1_000_000;

pub struct Job {
    progress: Arc<AtomicU64>,
    handle: JoinHandle<Result<()>>,
}

impl Job {
    /// Wait for the head start to finish, reporting its progress in units of SCALE.
    ///
    /// Returns the time spent WAITING HERE -- not the transcode's own run time,
    /// which mostly happened while the previous video was on the GPU and is
    /// exactly the part that cost nothing. A head start that landed in time
    /// returns ~0, and that is what the stage line reads.
    pub fn wait(self, mut on_progress: impl FnMut(u64)) -> Result<Duration> {
        let t = std::time::Instant::now();
        while !self.handle.is_finished() {
            on_progress(self.progress.load(Ordering::Relaxed));
            std::thread::sleep(Duration::from_millis(50));
        }
        let waited = t.elapsed();
        on_progress(SCALE);
        // The thread's own Result: a cancel stays a cancel, a failure stays a
        // failure. Both are the caller's to report, under this video's name.
        self.handle
            .join()
            .map_err(|_| anyhow!("the transcoding goblin panicked"))??;
        Ok(waited)
    }
}

pub struct Prefetch {
    /// `None` when prefetching is off (`--no-transcode`: there is no transcode
    /// to run ahead) or when nothing is in flight.
    /// The video, and the file its head start writes: a VR video aimed anew
    /// since then wants another one.
    job: Mutex<Option<(PathBuf, PathBuf, Job)>>,
    enabled: bool,
    /// The run's decode dial, so a head start and the stage it stands in for
    /// are the same pass -- and land on the same cache entry either way.
    hw: crate::ffmpeg::HwAccel,
}

impl Prefetch {
    pub fn new(enabled: bool, hw: crate::ffmpeg::HwAccel) -> Self {
        Self { job: Mutex::new(None), enabled, hw }
    }

    /// Begin normalizing `video` in the background.
    ///
    /// A no-op if prefetching is off, something is already in flight, the
    /// source is unreadable, or the normalized copy is already on disk. None of
    /// those is an error: they all just mean the main loop does the work.
    ///
    /// `vr` is why the whole batch is aimed BEFORE any of it is drafted: this
    /// runs a video's transcode a whole draft early, and it cannot do that for
    /// a video whose aim is still an open question.
    pub fn start(
        &self,
        video: &Path,
        cache_root: &Path,
        man: &Manifest,
        vr: Option<&crate::vr::Config>,
    ) {
        if !self.enabled || crate::cancel::requested() {
            return;
        }
        let mut slot = self.job.lock().unwrap();
        // one that finished and was never claimed, because its video was
        // stopped or aimed anew, does not stand in the way of the next
        if slot.as_ref().is_some_and(|(_, _, job)| !job.handle.is_finished()) {
            return;
        }
        let cache = match Cache::open(cache_root, video, vr, man.grid_fps) {
            Ok(c) => c,
            Err(_) => return,
        };
        let Ok(src) = crate::ffmpeg::Source::probe(video) else { return };
        let mut spec = man.transcode.clone();
        spec.height = crate::norm_height(&src, man);
        let norm = cache.norm_video(&spec);
        if norm.exists() {
            return;
        }
        let target = norm.clone();
        let progress = Arc::new(AtomicU64::new(0));

        let p = progress.clone();
        let vr = vr.cloned();
        let hw = self.hw;
        let handle = std::thread::spawn(move || -> Result<()> {
            let dur = src.duration_ms;
            // the head start must measure the same timeline the main loop will
            // wait on -- for a trimmed VR source that is the range, not the file
            let total = match &vr {
                Some(c) => {
                    let (t0, t1) = c.range(dur);
                    t1 - t0
                }
                None => dur,
            };
            crate::ffmpeg::transcode(&src, &norm, &spec, total, vr.as_ref(), hw, |f| {
                p.store((f * SCALE as f64) as u64, Ordering::Relaxed);
            })
        });
        *slot = Some((
            video.to_path_buf(),
            target,
            Job { progress, handle },
        ));
    }

    /// Take the in-flight head start if it is for `video` and writes `norm`.
    ///
    /// A job for some OTHER video is left alone: it was started for a video
    /// still ahead in the batch, and claiming it here would be a bug, not a
    /// cleanup. So is one for another view of this video, whose file is not
    /// the one the draft is about to read.
    pub fn claim(&self, video: &Path, norm: &Path) -> Option<Job> {
        let mut slot = self.job.lock().unwrap();
        match slot.as_ref() {
            Some((v, n, _)) if v == video && n == norm => slot.take().map(|(_, _, j)| j),
            _ => None,
        }
    }
}

#[cfg(test)]
const NORM: &str = "view/norm.mp4";

#[cfg(test)]
impl Prefetch {
    /// Park a job that just sleeps, so the bookkeeping can be tested without
    /// ffmpeg, a video file, or a GPU.
    fn park_if_free(&self, video: &Path) {
        if self.job.lock().unwrap().is_some() {
            return;
        }
        self.park(video, 0);
    }

    fn park(&self, video: &Path, ms: u64) {
        let mut slot = self.job.lock().unwrap();
        let progress = Arc::new(AtomicU64::new(0));
        let p = progress.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            p.store(SCALE, Ordering::Relaxed);
            Ok(())
        });
        *slot = Some((
            video.to_path_buf(),
            NORM.into(),
            Job { progress, handle },
        ));
    }
}

impl Drop for Prefetch {
    /// Never leave a transcode running behind the process.
    ///
    /// Dropping a `JoinHandle` detaches the thread, which here would mean an
    /// ffmpeg still writing into the cache after GoblinScript has exited. The
    /// only way to reach this with work in flight is a stopped batch -- the
    /// last video never starts a head start, so a batch that runs to the end
    /// has nothing pending -- and a stopped batch means the cancel flag is
    /// already set, which `ffmpeg::transcode` polls between progress lines. So
    /// this join is the few hundred milliseconds it takes that loop to notice,
    /// kill its child and delete the half-written file.
    fn drop(&mut self) {
        if let Some((_, _, job)) = self.job.lock().unwrap().take() {
            let _ = job.handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The whole safety story is that a head start is claimed by the video it
    // was started FOR. Claiming another video's transcode would hand the draft
    // a normalized copy of the wrong film -- silently, since both are just
    // `norm<h>.mp4` in their own cache dir.
    #[test]
    fn a_job_is_only_claimed_by_its_own_video() {
        let pf = Prefetch::new(true, crate::ffmpeg::HwAccel::Off);
        pf.park(Path::new("b.mp4"), 0);
        assert!(pf.claim(Path::new("a.mp4"), Path::new(NORM)).is_none(), "claimed the wrong video");
        assert!(pf.claim(Path::new("b.mp4"), Path::new(NORM)).is_some());
        // and once taken it is gone, so a second video cannot claim it again
        assert!(pf.claim(Path::new("b.mp4"), Path::new(NORM)).is_none());
    }

    // Aimed anew after its head start began, a video reads another file. Handing
    // it the old view's job left the draft without a normalized copy at all.
    #[test]
    fn a_job_for_another_view_is_not_claimed() {
        let pf = Prefetch::new(true, crate::ffmpeg::HwAccel::Off);
        pf.park(Path::new("b.mp4"), 0);
        assert!(pf.claim(Path::new("b.mp4"), Path::new("other/norm.mp4")).is_none());
        assert!(pf.claim(Path::new("b.mp4"), Path::new(NORM)).is_some());
    }

    // One video ahead, never more: a second start while one is in flight must
    // not replace (and so orphan) the first.
    #[test]
    fn only_one_head_start_runs_at_a_time() {
        let pf = Prefetch::new(true, crate::ffmpeg::HwAccel::Off);
        pf.park(Path::new("b.mp4"), 0);
        pf.park_if_free(Path::new("c.mp4"));
        assert!(pf.claim(Path::new("c.mp4"), Path::new(NORM)).is_none(), "c displaced b");
        assert!(pf.claim(Path::new("b.mp4"), Path::new(NORM)).is_some());
    }

    // Waiting reports how long the caller actually waited, which is what the
    // "ready (ran during the last video)" line keys off. A job that finished
    // while the GPU was busy must read as ~0, not as its own run time.
    #[test]
    fn waiting_on_a_finished_job_costs_nothing() {
        let pf = Prefetch::new(true, crate::ffmpeg::HwAccel::Off);
        pf.park(Path::new("b.mp4"), 0);
        std::thread::sleep(Duration::from_millis(120));
        let waited = pf.claim(Path::new("b.mp4"), Path::new(NORM)).unwrap().wait(|_| {}).unwrap();
        assert!(waited < Duration::from_millis(100), "waited {waited:?}");
    }

    // `--no-transcode` has no transcode to run ahead, and `--no-prefetch` is
    // the measurement baseline. Both must leave the batch strictly sequential.
    #[test]
    fn disabled_never_starts_anything() {
        let pf = Prefetch::new(false, crate::ffmpeg::HwAccel::Off);
        let file = crate::bundle::BundleFile::parse(include_bytes!("../tests/fixtures/manifest.json")).unwrap();
        let man = file.resolve(&file.default).unwrap();
        pf.start(Path::new("b.mp4"), Path::new("."), &man, None);
        assert!(pf.claim(Path::new("b.mp4"), Path::new(NORM)).is_none());
    }
}
