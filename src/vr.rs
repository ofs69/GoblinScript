//! The optional VR prep step: aim a flat viewport at the action once, and the
//! rest of the pipeline never learns the source was VR.
//!
//! An equirectangular eye is off-distribution for the frozen encoder -- every
//! clip the model has seen is flat 2D footage -- so a VR source has to become
//! flat before it becomes latents. That reprojection needs one human decision
//! (WHERE to point) which no heuristic here is going to make: it is an aiming
//! task with a picture in it, and the aiming screen (`gui/aim.rs`) is where a
//! person does it. This module is everything under that screen -- detecting a
//! VR source, describing an aim, remembering it, and reading the frames to aim
//! on.
//!
//! Two things keep this cheap rather than a second pipeline:
//!
//! * **The aim folds into the normalize transcode.** `crop` the eye, `v360` it
//!   to flat, and hand that to the scale/fps chain the flat path already runs
//!   -- ONE ffmpeg pass, no intermediate render. A static aim also means v360
//!   builds its projection LUT once, so the pass costs about what a flat
//!   transcode of the same footage costs.
//! * **The preview is the render.** `projector.rs` reproduces v360's mapping
//!   per pixel, so re-aiming is a redraw rather than a round trip -- and V
//!   flips to a frame ffmpeg's own v360 produced, the one check that catches
//!   the two engines disagreeing.
//!
//! A render RANGE is the other half of the step: VR sources run long and the
//! encoder is the expensive stage, so the aim can trim one. The draft then
//! runs on the CLIP clock, and the written funscript is shifted back onto the
//! source clock at the end -- what lands on disk is always for the full video.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// --------------------------------------------------------------------------
// the aim
// --------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aim {
    pub yaw: f64,
    pub pitch: f64,
}

/// The sidecar. Field-for-field the one `vr_project.py` writes, so an aim made
/// in either tool is readable by the other -- there is one projection and one
/// way to describe it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "version_2")]
    pub version: u32,
    /// Which eye to cut out: `sbs` (left half), `tb` (top half), `mono` (all).
    pub layout: String,
    /// v360's input format for that eye: `hequirect`, `fisheye`, `equirect`.
    pub projection: String,
    /// Input lens FOV -- fisheye only (190/200/... lenses).
    pub ih_fov: f64,
    /// Output viewport FOV. FIXED for the whole video: a constant angular
    /// scale is what keeps motion magnitudes comparable for the fixed-grid
    /// perception, which a zooming rect would not.
    pub h_fov: f64,
    /// `None` = derived from `h_fov` and the output aspect.
    pub v_fov: Option<f64>,
    #[serde(default)]
    pub roll: f64,
    /// The viewport's ASPECT. Not a resolution and not cosmetic: the encoder
    /// decodes every clip at a flat `scale=enc_res:enc_res`, so the frame it
    /// sees is the normalized copy SQUASHED into a square, and the squash
    /// factor is exactly this aspect. 16:9 is 94% of the training corpus and
    /// the shape every VR clip in it was reprojected at, so anything else
    /// hands the goblins a stretch they have effectively never seen. (The
    /// height comes from the encode spec -- only the RATIO is ever used.)
    pub out_w: u32,
    pub out_h: u32,
    /// `[t0, t1]` on the SOURCE clock, or `None` for the whole video.
    #[serde(default)]
    pub range_ms: Option<[f64; 2]>,
    /// ONE direction for the whole render. Measured equivalent to an
    /// 11-keyframe human track, which is why there is no keyframe list here.
    pub aim: Aim,
    /// A human saved something. An untouched sidecar has never been aimed.
    #[serde(default)]
    pub touched: bool,
    /// The user said "not VR after all" -- draft it as plain 2D.
    #[serde(default)]
    pub skip: bool,
}

fn version_2() -> u32 {
    2
}

/// The default pitch: aim the viewport at the LOWER half of the frame, centred
/// so its top edge sits on the horizon and it looks down over the bottom half
/// -- where POV VR action sits, so straight-ahead is rarely the right aim.
/// Derived from the default viewport's vertical FOV (the same `auto_v_fov`
/// rule), matching `vr_project.py`'s `_bottom_half_pitch`.
fn default_pitch() -> f64 {
    let h: f64 = (90.0_f64).to_radians();
    let v = 2.0 * ((h / 2.0).tan() * 1080.0 / 1920.0).atan();
    (-v.to_degrees() / 2.0 * 1000.0).round() / 1000.0
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 2,
            layout: "sbs".into(),
            projection: "hequirect".into(),
            ih_fov: 180.0,
            h_fov: 90.0,
            v_fov: None,
            roll: 0.0,
            out_w: 1920,
            out_h: 1080,
            range_ms: None,
            // ONE direction for the whole render; defaults to the bottom half
            // (yaw 0, pitch tilted down) rather than dead centre.
            aim: Aim { yaw: 0.0, pitch: default_pitch() },
            touched: false,
            skip: false,
        }
    }
}

pub fn wrap180(a: f64) -> f64 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

/// `Config::aspect_warning`'s twin for a FLAT source, which has no viewport to
/// choose: its own frame IS the shape the encoder squashes.
///
/// The normalize keeps a source's shape (`scale=-2:<spec>`) and the encode
/// decode then squashes whatever that is into a square, so the further a clip
/// sits from 16:9 the further its motion is stretched from how MOST of the
/// corpus squashed -- 94% of it, which is a strong lean rather than a rule,
/// and why this is a note and not a refusal. A portrait phone clip arrives
/// about three times wider, relative to its height, than a 16:9 one does.
/// Other shapes are in there and draft perfectly well; what the goblins have
/// little of is practice at reading THIS one. Nothing downstream can take the
/// stretch back --
/// the auto-crop cuts a square out of the GRID, which is a square of the
/// already-stretched picture -- so a weak draft on a tall clip has this to
/// explain it, and the note is what puts it in front of the person reading.
///
/// The +-5% band is the viewport rule's: 1920x1080, 1280x720 and 854x480 all
/// read as native, 4:3 and portrait do not.
pub fn flat_aspect_warning(w: u32, h: u32) -> Option<String> {
    if w == 0 || h == 0 {
        return None;
    }
    let a = w as f64 / h as f64;
    if (a / Config::NATIVE_ASPECT - 1.0).abs() <= 0.05 {
        return None;
    }
    Some(crate::t!("console.norm.aspect", a = format!("{a:.2}")))
}

impl Config {
    /// `v_fov` from `h_fov` and the output aspect (rectilinear), unless pinned.
    /// The same rule `projector.rs` applies before it draws, and
    /// `vr_project.py`'s `auto_v_fov` before it calls v360.
    pub fn auto_v_fov(&self) -> f64 {
        let h = self.h_fov.to_radians();
        let v = 2.0 * ((h / 2.0).tan() * self.out_h as f64 / self.out_w as f64).atan();
        (v.to_degrees() * 1000.0).round() / 1000.0
    }

    pub fn v_fov_eff(&self) -> f64 {
        self.v_fov.unwrap_or_else(|| self.auto_v_fov())
    }

    /// The ffmpeg crop that isolates the projected eye; `None` = whole frame.
    pub(crate) fn crop_expr(&self) -> Option<&'static str> {
        match self.layout.as_str() {
            "sbs" => Some("crop=iw/2:ih:0:0"),
            "tb" => Some("crop=iw:ih/2:0:0"),
            _ => None,
        }
    }

    /// The single v360 filter string, used by the A/B reference AND the render.
    /// `yaw`/`pitch` are passed rather than read off `self`, because the A/B
    /// reference has to follow an UNSAVED drag -- that is the whole point of it.
    pub fn v360_expr(&self, yaw: f64, pitch: f64, w: u32, h: u32) -> String {
        let mut parts = vec![
            format!("input={}", self.projection),
            "output=flat".to_string(),
        ];
        if self.projection == "fisheye" {
            parts.push(format!("ih_fov={}", self.ih_fov));
            parts.push(format!("iv_fov={}", self.ih_fov));
        }
        parts.push(format!("h_fov={}", self.h_fov));
        parts.push(format!("v_fov={}", self.v_fov_eff()));
        parts.push(format!("w={w}"));
        parts.push(format!("h={h}"));
        parts.push(format!("yaw={yaw:.4}"));
        parts.push(format!("pitch={pitch:.4}"));
        parts.push(format!("roll={}", self.roll));
        format!("v360={}", parts.join(":"))
    }

    /// The filter chain that turns this VR source into flat 2D at `out_h`, for
    /// the front of the normalize transcode. The aspect is the config's; the
    /// height is the encode spec's, so the projected video lands in exactly the
    /// shape every flat source lands in.
    pub fn filter_prefix(&self, out_h: u32) -> String {
        let project = self.projection_filter(out_h);
        match self.crop_expr() {
            Some(crop) => format!("{crop},{project}"),
            None => project,
        }
    }

    /// Project an already isolated eye, using the same geometry for both
    /// semi-planar hardware surfaces and software frames.
    pub(crate) fn projection_filter(&self, out_h: u32) -> String {
        let out_h = out_h.max(2) & !1;
        let out_w = ((out_h as f64 * self.out_w as f64 / self.out_h as f64).round() as u32).max(2)
            & !1;
        self.v360_expr(self.aim.yaw, self.aim.pitch, out_w, out_h)
    }

    /// The effective `[t0, t1]` on the source clock, clamped into the video.
    pub fn range(&self, dur_ms: f64) -> (f64, f64) {
        match self.range_ms {
            None => (0.0, dur_ms),
            Some([a, b]) => {
                let t0 = a.max(0.0).min((dur_ms - 100.0).max(0.0));
                let t1 = b.max(t0 + 100.0).min(dur_ms);
                (t0, t1)
            }
        }
    }

    /// Where the draft's clock starts on the source clock -- what the written
    /// funscript is shifted by. 0 unless a range was trimmed.
    pub fn t0_ms(&self, dur_ms: f64) -> f64 {
        self.range(dur_ms).0
    }

    /// The viewport aspect the perception stack expects, and what every flat
    /// source effectively arrives as.
    pub const NATIVE_ASPECT: f64 = 16.0 / 9.0;

    /// Complains when the viewport aspect would hand the encoder a stretch the
    /// corpus never contained.
    ///
    /// `scale=enc_res:enc_res` (`encode.rs`, and `jepa_extract` on the training
    /// side) squashes the normalized copy into a square, so the aspect chosen
    /// here IS the anamorphic factor the model sees. A 16:9 viewport squashes
    /// the way 94% of the corpus squashed -- and the way every VR clip in it
    /// was reprojected; a square one does not squash at all, and the goblins
    /// read the motion as narrower than it is. Not refused -- the pixels are
    /// the user's call -- but it must not pass unseen, because the preview
    /// looks perfectly aimed either way.
    pub fn aspect_warning(&self) -> Option<String> {
        let a = self.out_w as f64 / self.out_h.max(1) as f64;
        // +-5%: 1920x1080, 1280x720 and 854x480 all read as native; 4:3 and
        // square do not.
        if (a / Self::NATIVE_ASPECT - 1.0).abs() <= 0.05 {
            return None;
        }
        Some(format!(
            "viewport is {a:.2}:1, not the 16:9 the goblins were trained on -- \
             the picture reaches them squashed into a square either way, so a \
             different shape is a stretch they have never seen"
        ))
    }

    /// A stable identity for everything about this config that changes the
    /// pixels the encoder sees. Folded into the cache key, so re-aiming a video
    /// gets its own working directory instead of silently reusing a transcode
    /// of the old aim.
    pub fn key(&self) -> String {
        // the render-affecting fields only: `touched` is bookkeeping, and a
        // skipped config produces no VR stage at all
        let mut h = blake3::Hasher::new();
        for s in [&self.layout, &self.projection] {
            h.update(s.as_bytes());
        }
        for f in [
            self.ih_fov,
            self.h_fov,
            self.v_fov_eff(),
            self.roll,
            self.out_w as f64,
            self.out_h as f64,
            self.aim.yaw,
            self.aim.pitch,
            self.range_ms.map(|r| r[0]).unwrap_or(-1.0),
            self.range_ms.map(|r| r[1]).unwrap_or(-1.0),
        ] {
            h.update(&f.to_le_bytes());
        }
        h.finalize().to_hex()[..12].to_string()
    }
}

// --------------------------------------------------------------------------
// detection
// --------------------------------------------------------------------------

/// What a probe made of a source, when it looks like VR.
pub struct Detected {
    pub cfg: Config,
    /// Sanitized, for the console: dimensions and the guess, never a path.
    pub why: String,
    pub w: u32,
    pub h: u32,
}

/// Does this look like a VR source, and if so how is it laid out?
///
/// Deliberately recall-biased, and deliberately not the last word: a wrong
/// guess costs one glance at the aiming screen (where the layout and projection are
/// dropdowns and a mistake is instantly visible), while a MISSED VR source
/// costs a full-length draft of nonsense. Stereo/spherical side data decides it
/// when the container carries any; dimensions are the fallback, and the common
/// VR shapes are unmistakable at the sizes VR is shot at.
pub fn detect(path: &Path) -> Option<(f64, Option<Detected>)> {
    let (w, h, dur_ms, stereo, spherical) = probe(path)?;
    Some((dur_ms, classify(w, h, stereo, spherical)))
}

/// How long the source runs, and whether `detect` reads it as VR -- both off
/// ONE probe. The window asks both questions of every video in a folder, and
/// asking them separately would double a listing's ffprobe bill.
pub fn probe_summary(path: &Path) -> Option<(f64, bool)> {
    detect(path).map(|(duration, detected)| (duration, detected.is_some()))
}

/// The verdict on an already-probed source.
fn classify(
    w: u32,
    h: u32,
    stereo: Option<String>,
    spherical: bool,
) -> Option<Detected> {
    if w == 0 || h == 0 {
        return None;
    }
    let ratio = w as f64 / h as f64;
    let mut cfg = Config::default();

    // Side data is definitive where it exists -- most VR files carry neither.
    let (layout, why) = match stereo.as_deref() {
        Some("side by side") | Some("side by side (quincunx subsampling)") => {
            ("sbs", "tagged side-by-side stereo")
        }
        Some("top and bottom") => ("tb", "tagged top-and-bottom stereo"),
        _ if spherical => {
            // spherical but mono (or untagged stereo): the frame shape decides
            if ratio >= 1.9 {
                ("sbs", "tagged spherical, 2:1 frame")
            } else {
                ("tb", "tagged spherical, square frame")
            }
        }
        // No tags: fall back to the shapes VR actually ships in. A full SBS
        // equirect frame is 2:1 (two 1:1 eyes); a full TB frame is 1:1 (two 2:1
        // eyes). Both need to be BIG -- a 2.39:1 scope film is ~1920 wide and a
        // 1:1 crop is somebody's phone video, and neither is VR.
        _ if (1.9..=2.1).contains(&ratio) && w >= 2560 => {
            ("sbs", "2:1 frame at VR resolution")
        }
        _ if (0.95..=1.05).contains(&ratio) && w >= 2160 => {
            ("tb", "square frame at VR resolution")
        }
        _ => return None,
    };
    cfg.layout = layout.into();
    Some(Detected {
        cfg,
        why: format!("{w}x{h}, {why}"),
        w,
        h,
    })
}

/// `(width, height, duration_ms, stereo3d type, has spherical mapping)`.
fn probe(path: &Path) -> Option<(u32, u32, f64, Option<String>, bool)> {
    let out = crate::proc::command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:stream_side_data=side_data_type,type:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    // The first entry WITH a picture, not simply the first: a video tied to a
    // timecode track by a track reference is reported twice by an ffprobe new
    // enough to read stream groups, and a member that carries no picture has
    // no width to read.
    let st = v["streams"].as_array()?.iter().find(|s| {
        s["width"].as_u64().is_some_and(|w| w > 0) && s["height"].as_u64().is_some_and(|h| h > 0)
    })?;
    let w = st["width"].as_u64()? as u32;
    let h = st["height"].as_u64()? as u32;
    let dur_ms = v["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
        * 1000.0;
    let mut stereo = None;
    let mut spherical = false;
    if let Some(sd) = st["side_data_list"].as_array() {
        for d in sd {
            let kind = d["side_data_type"].as_str().unwrap_or("");
            if kind.eq_ignore_ascii_case("Stereo 3D") {
                stereo = d["type"].as_str().map(|s| s.to_ascii_lowercase());
            }
            if kind.to_ascii_lowercase().contains("spherical") {
                spherical = true;
            }
        }
    }
    Some((w, h, dur_ms, stereo, spherical))
}

// --------------------------------------------------------------------------
// sidecars
// --------------------------------------------------------------------------

/// Where a video's aim is remembered: keyed on the SOURCE bytes only, so it
/// survives re-aiming (which changes the draft's cache key, not the video's
/// identity) and is found again on a later run.
pub fn sidecar_path(cache_root: &Path, video: &Path) -> Result<PathBuf> {
    let dir = cache_root.join("vr");
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("could not create {}", dir.display()))?;
    Ok(dir.join(format!("{}.json", crate::cache::fingerprint(video)?)))
}

pub fn load(path: &Path) -> Option<Config> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn save(path: &Path, cfg: &Config) -> Result<()> {
    std::fs::write(path, serde_json::to_vec_pretty(cfg)?)
        .with_context(|| format!("could not write {}", path.display()))?;
    Ok(())
}

/// One video waiting to be aimed.
#[derive(Clone)]
pub struct Clip {
    pub name: String,
    pub src: PathBuf,
    pub sidecar: PathBuf,
    pub cfg: Config,
    pub dur_ms: f64,
    pub src_w: u32,
    pub src_h: u32,
}

// --------------------------------------------------------------------------
// frames to aim on
// --------------------------------------------------------------------------

/// The bounds a hand-set field is held to: `vr_project.py`'s own, so an aim
/// valid in one tool is valid in the other.
pub const LENS: (f64, f64) = (120.0, 360.0);
pub const FOV: (f64, f64) = (10.0, 150.0);
/// A render range shorter than this is a slip of the hand, not a clip.
pub const MIN_RANGE_MS: f64 = 1000.0;

/// Widths an eye frame is fetched at: one to aim on, two seconds of them to
/// watch move, and a row of them to check the whole video by.
pub const EYE_W: u32 = 1600;
pub const BURST_W: u32 = 800;
pub const FILM_W: u32 = 400;
/// Frames a second in a burst, and how many of them: the two seconds that show
/// whether the action stays in the viewport while it moves.
pub const BURST_FPS: f64 = 10.0;
pub const BURST_N: usize = 20;

/// One eye of the source, as pixels.
#[derive(Clone)]
pub struct Eye {
    pub w: usize,
    pub h: usize,
    /// BGRA rows, top first.
    pub px: Vec<u8>,
}

impl Config {
    /// Where the projected eye's frame lands at width `w`, given the source's
    /// own size: the crop's shape, on even numbers.
    fn eye_size(&self, src_w: u32, src_h: u32, w: u32) -> (u32, u32) {
        let (ew, eh) = match self.layout.as_str() {
            "sbs" => (src_w / 2, src_h),
            "tb" => (src_w, src_h / 2),
            _ => (src_w, src_h),
        };
        let h = (w as f64 * eh.max(1) as f64 / ew.max(1) as f64).round() as u32;
        (w & !1, h.max(2) & !1)
    }
}

/// `n` frames of the projected eye from `t_ms` on, `fps` apart and `w` wide.
///
/// Software decode on purpose: one frame does not amortize setting up a
/// hardware decoder, and a preview that fails without a word on a fussy driver
/// is worse than one that is a second slower. The transcode is where hardware
/// decode is worth its risk. It gives up when `wanted` says so.
pub fn eyes(clip: &Clip, t_ms: f64, n: usize, fps: f64, w: u32, wanted: &dyn Fn() -> bool) -> Result<Vec<Eye>> {
    let (sw, sh) = match (clip.src_w, clip.src_h) {
        (0, _) | (_, 0) => {
            crate::ffmpeg::dims(&clip.src).map(|(w, h)| (w as u32, h as u32))?
        }
        wh => wh,
    };
    let (w, h) = clip.cfg.eye_size(sw, sh, w);
    let mut vf: Vec<String> = clip.cfg.crop_expr().map(str::to_string).into_iter().collect();
    if n > 1 {
        vf.push(format!("fps={fps}"));
    }
    vf.push(format!("scale={w}:{h}"));
    let t = t_ms.clamp(0.0, (clip.dur_ms - 50.0).max(0.0));
    let mut c = crate::proc::command("ffmpeg");
    c.args(["-nostdin", "-loglevel", "error"])
        .args(["-ss", &format!("{:.3}", t / 1000.0)])
        .arg("-i")
        .arg(&clip.src)
        .args(["-an", "-frames:v", &n.to_string(), "-vf", &vf.join(",")])
        .args(["-pix_fmt", "bgra", "-f", "rawvideo", "-"]);
    let out = crate::proc::output_while(c, None, wanted).context("ffmpeg could not read a frame")?;
    let size = (w * h * 4) as usize;
    let eyes: Vec<Eye> = out
        .chunks_exact(size)
        .map(|c| Eye { w: w as usize, h: h as usize, px: c.to_vec() })
        .collect();
    anyhow::ensure!(!eyes.is_empty(), "ffmpeg read no frame at {:.1} s", t / 1000.0);
    Ok(eyes)
}

/// The same moment through ffmpeg's own v360, the engine the draft renders
/// with: the one picture that can catch the preview's projector disagreeing
/// with the render.
pub fn reference(eye: &Eye, cfg: &Config, w: usize, h: usize, wanted: &dyn Fn() -> bool) -> Result<Vec<u8>> {
    let mut c = crate::proc::command("ffmpeg");
    c.args(["-nostdin", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra"])
        .args(["-s", &format!("{}x{}", eye.w, eye.h), "-i", "pipe:0"])
        .args(["-frames:v", "1"])
        .args(["-vf", &cfg.v360_expr(cfg.aim.yaw, cfg.aim.pitch, w as u32, h as u32)])
        .args(["-pix_fmt", "bgra", "-f", "rawvideo", "-"]);
    let out = crate::proc::output_while(c, Some(eye.px.clone()), wanted).context("ffmpeg could not project that frame")?;
    anyhow::ensure!(out.len() == w * h * 4, "ffmpeg could not project that frame");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v_fov_follows_the_output_aspect() {
        let c = Config::default(); // 90 deg across 16:9
        let v = c.auto_v_fov();
        assert!((v - 58.72).abs() < 0.1, "got {v}");
        // pinned wins over derived
        let c = Config { v_fov: Some(70.0), ..Config::default() };
        assert_eq!(c.v_fov_eff(), 70.0);
    }

    // The filter that goes in front of the normalize chain has to cut the right
    // eye out and hand v360 the aim that was saved. A wrong crop is a draft of
    // half a face and half a wall.
    #[test]
    fn the_transcode_prefix_crops_the_eye_and_carries_the_aim() {
        let c = Config {
            aim: Aim { yaw: -35.0, pitch: -12.5 },
            ..Config::default()
        };
        let f = c.filter_prefix(480);
        assert!(f.starts_with("crop=iw/2:ih:0:0,v360="), "got {f}");
        assert!(f.contains("input=hequirect"), "got {f}");
        assert!(f.contains("yaw=-35.0000"), "got {f}");
        assert!(f.contains("pitch=-12.5000"), "got {f}");
        // the encode spec's height at the aim's aspect, both even (libx264
        // refuses odd dimensions in yuv420p, so the rounding is not cosmetic)
        assert!(f.contains("w=852:h=480"), "got {f}");
    }

    #[test]
    fn mono_is_not_cropped_and_tb_takes_the_top() {
        let c = Config { layout: "mono".into(), ..Config::default() };
        assert!(c.filter_prefix(480).starts_with("v360="));
        let c = Config { layout: "tb".into(), ..Config::default() };
        assert!(c.filter_prefix(480).starts_with("crop=iw:ih/2:0:0,"));
    }

    // The range is the draft's whole clock: t0 is what the written funscript
    // gets shifted by, so an out-of-bounds or inverted range must clamp rather
    // than produce a negative shift.
    #[test]
    fn ranges_clamp_into_the_video() {
        let c = Config { range_ms: Some([1000.0, 5000.0]), ..Config::default() };
        assert_eq!(c.range(60_000.0), (1000.0, 5000.0));
        assert_eq!(c.t0_ms(60_000.0), 1000.0);
        // past the end
        let c = Config { range_ms: Some([1000.0, 90_000.0]), ..Config::default() };
        assert_eq!(c.range(60_000.0), (1000.0, 60_000.0));
        // inverted
        let c = Config { range_ms: Some([5000.0, 1000.0]), ..Config::default() };
        let (a, b) = c.range(60_000.0);
        assert!(a < b, "got {a}..{b}");
        // absent
        assert_eq!(Config::default().range(60_000.0), (0.0, 60_000.0));
        assert_eq!(Config::default().t0_ms(60_000.0), 0.0);
    }

    // The cache key exists so a re-aim never reuses the old aim's transcode.
    #[test]
    fn the_cache_key_moves_with_every_render_affecting_field() {
        let base = Config::default();
        let k = base.key();
        for c in [
            Config { aim: Aim { yaw: 1.0, pitch: 0.0 }, ..base.clone() },
            Config { aim: Aim { yaw: 0.0, pitch: 1.0 }, ..base.clone() },
            Config { layout: "tb".into(), ..base.clone() },
            Config { projection: "fisheye".into(), ..base.clone() },
            Config { h_fov: 100.0, ..base.clone() },
            Config { range_ms: Some([0.0, 1000.0]), ..base.clone() },
            Config { out_w: 1280, out_h: 720, ..base.clone() },
        ] {
            assert_ne!(k, c.key(), "key did not move");
        }
        // bookkeeping does NOT move it: marking a sidecar touched must not
        // throw away a transcode that is still correct
        assert_eq!(k, Config { touched: true, ..base }.key());
    }

    // The encoder squashes every clip into a square (`scale=enc_res:enc_res`),
    // so the viewport aspect IS the anamorphic factor the model sees. The
    // default has to be the corpus's 16:9, and a departure has to be visible --
    // it is the one setting on the aiming screen that can quietly put a draft
    // off-distribution while the preview still looks perfectly aimed.
    #[test]
    fn the_default_viewport_matches_the_corpus_anamorphic_shape() {
        let c = Config::default();
        let a = c.out_w as f64 / c.out_h as f64;
        assert!((a - Config::NATIVE_ASPECT).abs() < 1e-9, "default is {a}");
        assert!(c.aspect_warning().is_none());
        // the shapes a user might reasonably type, all still 16:9
        for (w, h) in [(1280u32, 720u32), (854, 480), (3840, 2160)] {
            let c = Config { out_w: w, out_h: h, ..Config::default() };
            assert!(c.aspect_warning().is_none(), "{w}x{h} warned");
        }
        // and the ones that change the squash
        for (w, h) in [(1080u32, 1080u32), (1440, 1080), (2560, 1080)] {
            let c = Config { out_w: w, out_h: h, ..Config::default() };
            assert!(c.aspect_warning().is_some(), "{w}x{h} did not warn");
        }
    }

    // The flat path scales a source to the spec height keeping its aspect, then
    // the encoder squares it. A VR viewport has to arrive at that same square
    // by the same route, or the one VR clip the model trained on is not the
    // shape the deploy path produces.
    #[test]
    fn a_default_viewport_reaches_the_encoder_as_a_16_9_source_would() {
        let f = Config::default().filter_prefix(480);
        // 16:9 at the spec height -- exactly what `scale=-2:480` makes of any
        // 16:9 flat source, so the downstream square-scale squashes identically
        assert!(f.contains("w=852:h=480"), "got {f}");
    }

    #[test]
    fn wrap_keeps_yaw_in_half_turns() {
        assert_eq!(wrap180(0.0), 0.0);
        assert_eq!(wrap180(190.0), -170.0);
        assert_eq!(wrap180(-190.0), 170.0);
        assert_eq!(wrap180(540.0), -180.0);
    }
}
