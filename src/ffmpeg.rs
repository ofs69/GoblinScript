//! Everything that touches the video file: probe, transcode, decode.
//!
//! Two rules the rest of the program depends on:
//!
//! * **The transcode is not an optimization.** Every clip the model has ever
//!   seen -- the training corpus and every draft to date -- was first
//!   re-encoded to 480p/30fps/crf-23. A pristine 4K source fed straight to the
//!   encoder is off-distribution in a way nobody has measured, so GoblinScript
//!   normalizes first and reads only from the normalized copy.
//! * **Time is absolute.** Frame `i` of the decode grid sits at
//!   `i / grid_fps` s of the video, always (and latent row `j` at
//!   `Manifest::row_ms(j)`, its tubelet pair's midpoint). Nothing downstream
//!   re-bases either clock.

use anyhow::{bail, Context, Result};

/// How far before a segment's first frame the input seek aims. Small enough
/// to stay far inside the frame it is reaching for, large enough to survive
/// the millisecond formatting `-ss` takes.
const SEEK_GUARD_S: f64 = 0.001;

/// Which frames this decode chain hands the encoder, as a number the latent
/// cache can compare. Everything else in the cache key describes the INPUT
/// (source, crop plan, normalize, exposure gamma); this describes the
/// reader. Bump it whenever a change here would give one of those inputs
/// different pixels, so caches written by the older reader re-encode instead
/// of feeding a fixed decode someone else's frames.
pub const DECODE_REV: u32 = 1;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Stdio};

use crate::bundle::Transcode;

/// Check both executables and keep the version for the startup report.
pub fn have_tools() -> Result<Option<String>> {
    let mut version = None;
    for tool in ["ffmpeg", "ffprobe"] {
        let out = crate::proc::command(tool)
            .arg("-version")
            .stderr(Stdio::null())
            .output()
            .with_context(|| {
                format!(
                    "{tool} is not on PATH -- the goblins need ffmpeg. Install it with:\n  \
                     winget install --id Gyan.FFmpeg\nthen open a new terminal and try again"
                )
            })?;
        if tool == "ffmpeg" {
            version = parse_version(&out.stdout);
        }
    }
    Ok(version)
}

/// The option that reads a video filter from a file. ffmpeg 7.0 brought
/// `-/filter:v`, and later releases dropped `-filter_script:v`: Ubuntu 24.04
/// ships 6.1, which knows only the old one.
fn filter_file_option() -> &'static str {
    static OPTION: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    OPTION.get_or_init(|| {
        let out = crate::proc::command("ffmpeg").arg("-version").stderr(Stdio::null()).output();
        filter_file_option_of(&out.map(|o| o.stdout).unwrap_or_default())
    })
}

/// Read off the library's version, which git builds carry as well. The ones
/// between the two releases take either option.
fn filter_file_option_of(stdout: &[u8]) -> &'static str {
    let old = String::from_utf8_lossy(stdout)
        .lines()
        .find_map(|l| l.strip_prefix("libavfilter")?.trim_start().split('.').next()?.parse::<u32>().ok())
        .is_some_and(|major| major < 10);
    if old { "-filter_script:v" } else { "-/filter:v" }
}

/// ffmpeg's version as a short string ("7.1"), for the startup report. Purely
/// informational: `None` on anything unexpected, and no caller treats that as
/// an error -- `have_tools` is what decides whether ffmpeg is usable.
fn parse_version(stdout: &[u8]) -> Option<String> {
    let first = String::from_utf8_lossy(stdout);
    // "ffmpeg version 7.1-full_build-www.gyan.dev Copyright (c) ..." on a
    // release build, "ffmpeg version 2025-06-11-git-abc123 ..." on a git one
    let v = first.lines().next()?.split_whitespace().nth(2)?;
    // A dated git build carries its whole date, which is the only version
    // information it has; a release build drops the distributor's suffix
    // ("7.1-full_build" -> "7.1", "n6.0" -> "n6.0").
    let is_dated = v.len() >= 10
        && v.as_bytes()[..10]
            .iter()
            .enumerate()
            .all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    Some(if is_dated {
        v[..10].to_string()
    } else {
        v.split('-').next().unwrap_or(v).to_string()
    })
}

/// Coded width/height of the first video stream, via ffprobe. The normalized
/// clip this runs on is square-pixel by construction (the transcode's `scale`
/// writes no SAR), so these dims ARE the displayed aspect.
pub fn dims(path: &Path) -> Result<(usize, usize)> {
    let out = crate::proc::command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .context("ffprobe failed to run")?;
    if !out.status.success() {
        bail!("ffprobe could not read the video's dimensions");
    }
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    picture(&report).map(|(_, dims)| dims).context("ffprobe reported no video dimensions")
}

/// The first stream in an ffprobe report that actually has a picture size.
///
/// One video stream does not mean one entry. An MP4 that carries a timecode
/// track ties it to the video with a track reference, and an ffprobe new
/// enough to read those as a stream group reports the same video TWICE -- so
/// the answer is the first entry with dimensions, not the only one. Streams
/// that carry no picture (a timecode or data member listed alongside) have no
/// width at all and are skipped for the same reason.
fn picture(report: &serde_json::Value) -> Option<(&serde_json::Value, (usize, usize))> {
    report["streams"].as_array()?.iter().find_map(|s| {
        let w = s["width"].as_u64()? as usize;
        let h = s["height"].as_u64()? as usize;
        (w > 0 && h > 0).then_some((s, (w, h)))
    })
}

/// One snapshot per normalize. Keep the untrimmed container duration separate
/// from the progress budget, which may be clipped by VR or --minutes.
#[derive(Debug)]
pub struct Source {
    pub path: std::path::PathBuf,
    pub duration_ms: f64,
    pub dims: Option<(usize, usize)>,
    surface: Option<&'static str>,
}

impl Source {
    pub fn probe(path: &Path) -> Result<Self> {
        let out = crate::proc::command("ffprobe")
            .args([
                "-v", "error", "-select_streams", "v:0", "-show_entries",
                "stream=width,height,pix_fmt:format=duration", "-of", "json",
            ])
            .arg(path)
            .output()
            .context("ffprobe failed to run")?;
        if !out.status.success() {
            bail!("ffprobe could not read the video");
        }
        Self::parse(path, &serde_json::from_slice(&out.stdout)?)
    }

    fn parse(path: &Path, report: &serde_json::Value) -> Result<Self> {
        let duration = report["format"]["duration"].as_str().unwrap_or("");
        let secs: f64 = duration.parse()
            .with_context(|| format!("ffprobe returned no duration ({duration:?})"))?;
        let video = picture(report);
        Ok(Self {
            path: path.into(),
            duration_ms: secs * 1000.0,
            dims: video.map(|(_, dims)| dims),
            surface: video.and_then(|(s, _)| surface_fmt(s["pix_fmt"].as_str()?)),
        })
    }
}

/// The semi-planar format a hardware decode of this source lands in: `p010le`
/// for a source carrying more than 8 bits a component, `nv12` otherwise.
///
/// This is what `hwdownload` has to be TOLD. It takes the first format it is
/// given and fails outright on a frame that is in another one -- it will not
/// choose from a list the way the software chain's pin does -- so the depth
/// has to be known before the chain is built.
///
/// Getting it wrong is not merely slower. `v360` resamples every pixel it
/// touches, so it has to be handed the same frame either way: a chain that
/// takes a 10-bit source down to 8 before the projection projects a shallower
/// picture than the software chain does, and the encoder's own 8-bit step at
/// the tail cannot put that back. Named the source's own depth, the two are
/// the same frame.
///
/// A source whose depth cannot be read gets `None` and decodes in software.
/// Guessing is the one thing not to do here: `hwdownload` would refuse a wrong
/// guess for `p010le`, but a card told to hand back `nv12` for a 10-bit stream
/// converts down to it without complaint, so half of a wrong guess is caught
/// and half is silent. Declining costs that one source some speed and keeps
/// its normalize the file every other route writes.
///
/// The depth comes off `pix_fmt` rather than `bits_per_raw_sample`, which a
/// 10-bit HEVC stream commonly reports as `N/A`.
fn surface_fmt(fmt: &str) -> Option<&'static str> {
    match fmt {
        "" | "unknown" | "N/A" => None,
        _ if deep_pix_fmt(fmt) => Some("p010le"),
        _ => Some("nv12"),
    }
}

/// Does this `pix_fmt` carry more than 8 bits a component?
///
/// The depth is the number that FOLLOWS the component layout, so it is read
/// from behind the last `p` and not merely looked for -- `yuv410p` is 8-bit
/// and contains a `10` that means something else entirely.
fn deep_pix_fmt(fmt: &str) -> bool {
    let tail = match fmt.rfind('p') {
        Some(i) => &fmt[i + 1..],
        None => return false,
    };
    let digits = tail.trim_end_matches("le").trim_end_matches("be");
    digits.parse::<u32>().is_ok_and(|b| b > 8)
}

/// Duration in milliseconds, via ffprobe.
pub fn duration_ms(path: &Path) -> Result<f64> {
    Ok(Source::probe(path)?.duration_ms)
}

/// Who decodes the source during normalize.
///
/// Whichever runs, the normalized file is the same file -- `norm_filter` sees
/// to that at both ends of the dial -- so this is a speed dial and nothing
/// else, and the cache is right to be blind to it.
///
/// The card is asked to KEEP the frame in its own memory, so the rate gate
/// runs there and only the frames the gate keeps ever cross the bus. That
/// ordering is the whole of the speed -- a 60 fps source hands back half as
/// many frames -- and it is why the old ask measured SLOWER than software: a
/// card that hands every full-size frame straight back has done the CPU no
/// favour, it has added a bus trip to the CPU's work.
///
/// Nothing about that is a vendor's to provide, which is why every backend in
/// `HW_BACKENDS` reaches the same file by the same route. On an 8K 60 fps SBS
/// source, one minute of normalize measures 27s through D3D11VA, 29s through
/// Vulkan and 31s through DXVA2, against 44s in software.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum HwAccel {
    /// Use software on short clips. On longer ones, time both paths on the source.
    Auto,
    /// Use the card wherever one will take the source.
    On,
    /// Always decode in software.
    Off,
}

impl HwAccel {
    /// Off never opens a device, even for the timing pass.
    pub fn offered(self) -> bool {
        !matches!(self, HwAccel::Off)
    }

    /// Does the offer still have to be earned? `On` is the override that says
    /// no -- take the card wherever one exists, without stopping to time it.
    pub fn must_pay(self) -> bool {
        matches!(self, HwAccel::Auto)
    }
}

/// The decode backends, and the frame format each hands the filter graph.
/// Tried in this order until one takes the source.
///
/// **Every one of these asks the OPERATING SYSTEM for a decoder, not a
/// vendor.** D3D11VA is Windows' own and reaches an NVIDIA, AMD or Intel card
/// through the same call; VAAPI is that on Linux; Vulkan is that on either,
/// and catches the pairing the first two miss. So one list covers every
/// machine, and no card is a better citizen here than any other.
///
/// A vendor's own backend can be quicker -- CUDA measures 25s against
/// D3D11VA's 27s on the 8K source, about a tenth of the GPU path -- and it is
/// still not worth having. That tenth buys a per-vendor branch in a stage
/// where correctness is the whole point, on hardware this tree cannot test,
/// and the neutral list already carries the other 90% to everyone.
///
/// The second name is not cosmetic: a backend's frame format is its own
/// (`d3d11va` hands back `d3d11`, `dxva2` hands back `dxva2_vld`), and naming
/// the backend where the format belongs fails the filter graph, not the
/// device -- which reads as "this card cannot do it" when the card is fine.
const HW_BACKENDS: &[(&str, &str)] = &[
    #[cfg(windows)]
    ("d3d11va", "d3d11"),
    ("vaapi", "vaapi"),
    ("vulkan", "vulkan"),
    #[cfg(windows)]
    ("dxva2", "dxva2_vld"),
];

type Backend = (&'static str, &'static str);

// For short clips even a correct decision can cost more than it saves.
// Measure a fixed number of *output* frames, after the pipeline has filled.
const AUTO_MIN_MS: f64 = 30_000.0;
const WARMUP: usize = 8;
const SAMPLE: usize = 32;
const RACE_MARGIN: f64 = 0.9;
const RACE_LIMIT: std::time::Duration = std::time::Duration::from_secs(8);

fn hw_input(cmd: &mut std::process::Command, (backend, fmt): Backend) {
    cmd.args(["-hwaccel", backend, "-hwaccel_output_format", fmt]);
}

/// Measure the same graph as the transcode, through the final pixel format.
/// At the very end take a 2x2 view (six bytes) as a cheap frame counter.
/// Flushing each packet gives us two timestamps from ONE process, so device
/// initialization, seeking and startup do not decide the steady-state race.
fn measure(
    src: &Source,
    spec: &Transcode,
    vr: Option<&crate::vr::Config>,
    seek: f64,
    hw: Option<Backend>,
    deadline: std::time::Instant,
) -> Option<std::time::Duration> {
    use std::time::{Duration, Instant};
    if Instant::now() >= deadline || crate::cancel::requested() {
        return None;
    }
    let mut cmd = crate::proc::command("ffmpeg");
    // Only the discarded timing sample can start on the preceding keyframe.
    // Keep its timestamps so FFmpeg doesn't drop the preroll as negative
    // time. The actual transcode and all analysis seeks stay frame-exact.
    cmd.args(["-v", "error", "-nostdin", "-ss", &format!("{seek:.3}")])
        .args(["-noaccurate_seek", "-copyts"]);
    if let Some(backend) = hw {
        hw_input(&mut cmd, backend);
    }
    let vf = norm_filter(spec, vr, hw.and(src.surface));
    let mut child = cmd.arg("-i").arg(&src.path)
        .args(["-map", "0:v:0", "-frames:v", &(WARMUP + SAMPLE).to_string()])
        .args(["-vf", &format!("{vf},format=yuv420p,crop=2:2:0:0")])
        // Leave threading at the production defaults. Even a raw encoder
        // thread limit can constrain the preceding filters in FFmpeg.
        .args(["-f", "rawvideo", "-flush_packets", "1", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn().ok()?;
    let mut pipe = child.stdout.take().expect("piped");
    let reader = std::thread::spawn(move || {
        pipe.read_exact(&mut [0; 6 * WARMUP]).ok()?;
        let t = Instant::now();
        pipe.read_exact(&mut [0; 6 * SAMPLE]).ok()?;
        Some(t.elapsed())
    });
    // A bad driver, a very slow seek or a cancel must not strand a worker.
    while let Ok(None) = child.try_wait() {
        if crate::cancel::requested() || Instant::now() >= deadline {
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    reader.join().ok().flatten().filter(|_| ok)
}

/// Keep failure local to this source. In particular a failed ten-bit or AV1
/// decode says nothing about an eight-bit AVC file later in the same batch.
/// Auto's timing leg is itself the capability test. With forced hardware
/// the actual transcode tests each candidate, avoiding a second device open.
fn candidates(
    dial: HwAccel,
    src: &Source,
    vr: Option<&crate::vr::Config>,
    mut sample: impl FnMut(f64, Option<Backend>) -> Option<std::time::Duration>,
) -> &'static [Backend] {
    if !dial.offered() || src.surface.is_none() {
        return &[];
    }
    if !dial.must_pay() {
        return HW_BACKENDS;
    }
    let dur = src.duration_ms;
    let (a, b) = vr.map_or((0.0, dur), |v| v.range(dur));
    if b - a < AUTO_MIN_MS {
        return &[];
    }
    let seek = (a + (b - a) * 0.1) / 1000.0;
    // No CPU trial is needed if every device declines the source.
    for (i, &backend) in HW_BACKENDS.iter().enumerate() {
        if crate::cancel::requested() {
            break;
        }
        if let Some(card) = sample(seek, Some(backend)) {
            let Some(cpu) = sample(seek, None) else { return &[] };
            if card.as_secs_f64() < cpu.as_secs_f64() * RACE_MARGIN {
                return &HW_BACKENDS[i..=i];
            }
            break;
        }
    }
    &[]
}

fn with_fallback(
    choices: &[Backend],
    mut run: impl FnMut(Option<Backend>, &mut bool) -> Result<()>,
) -> Result<()> {
    for &backend in choices {
        crate::cancel::check()?;
        let mut started = false;
        match run(Some(backend), &mut started) {
            Ok(()) => return Ok(()),
            Err(e) if crate::cancel::is_cancel(&e) => return Err(e),
            // Don't repeat a long failed encode once per device.
            Err(_) if started => break,
            Err(_) => continue,
        }
    }
    crate::cancel::check()?;
    let result = run(None, &mut false);
    if choices.is_empty() {
        result
    } else {
        result.context("the source would not decode, with or without the graphics card")
    }
}

/// Normalize a source video into the encode spec the model was trained on.
///
/// With a `vr` config the same pass ALSO flattens the source: `crop` the eye,
/// `v360` it to a flat viewport at the saved aim, and the scale/fps chain below
/// takes it from there. A change of view updates the projection map on the
/// first frame of the new shot in that same pass. A trimmed range
/// becomes an input seek, which is frame-accurate under re-encode.
///
/// Calls `on_progress` with a 0..1 fraction as ffmpeg reports it; `total_ms`
/// is the output timeline's length -- for a trimmed VR source that is the
/// RANGE, not the whole video.
pub fn transcode(
    src: &Source,
    dst: &Path,
    spec: &Transcode,
    total_ms: f64,
    vr: Option<&crate::vr::Config>,
    hw: HwAccel,
    mut on_progress: impl FnMut(f64),
) -> Result<()> {
    let part = dst.with_extension("part.mp4");
    crate::cancel::check()?;
    let deadline = std::time::Instant::now() + RACE_LIMIT;
    let choices = candidates(hw, src, vr, |seek, backend| {
        measure(src, spec, vr, seek, backend, deadline)
    });
    with_fallback(choices, |backend, started| {
        run_transcode(src, &part, spec, total_ms, vr, backend, &mut |f| {
            *started = true;
            on_progress(f);
        })
    })?;
    // rename last: a half-written file must never look like a finished one to
    // the next run's cache check
    std::fs::rename(&part, dst).context("could not finalize the transcode")?;
    on_progress(1.0);
    Ok(())
}

/// The normalize chain: the fps gate, the planar turn, whatever flattening a
/// VR source needs, then the squash to the spec height.
///
/// **The gate leads**, the way it leads in every other decode chain here. A 60
/// fps source otherwise carries every one of its frames through the format
/// turn, `v360` and the scaler, and drops half of them at the tail. All three
/// are per-frame and leave timestamps alone, so which side of them the gate
/// sits on cannot change WHICH frames come out -- only how many were carried
/// to produce them, which on an 8K source is the difference the whole stage is
/// made of.
///
/// **Then the planar turn**, and it is what makes a hardware decode and a
/// software one the same file. A hardware decoder hands its frames back
/// semi-planar -- `nv12` for an 8-bit source, `p010le` for a 10-bit one --
/// where the software decoder hands back `yuv420p` and `yuv420p10le`, and
/// swscale reaches a scaled frame by a different route from each. So the two
/// sides need the same planar frame in hand before anything downstream reads
/// it, on a cache key that cannot tell them apart.
///
/// Each side reaches that frame where it is already standing. Software names
/// BOTH planar depths and pays nothing: a software decode is already in one of
/// them, so the filter picks that one and passes it through untouched. A
/// hardware decode brings its frame back semi-planar at the source's own depth
/// -- `surface_fmt` is what names it -- and then joins the software chain at
/// the same pin, which turns it planar without touching the depth. Both sides
/// hand the same frame to `v360`.
///
/// The download sits BEHIND the gate, and that is the whole of the speed: the
/// frames the gate drops are dropped on the card, and never cross the bus at
/// all. Nothing here is a vendor's to provide -- there is no vendor filter in
/// this chain -- so every backend writes the same file by the same route.
fn norm_filter(spec: &Transcode, vr: Option<&crate::vr::Config>, hw: Option<&str>) -> String {
    let mut vf = format!("fps={}", spec.fps);
    // View changes are timed from the start of the clip. A video that starts
    // late is filled up from there, so frame N is at N / fps and the picture
    // stays where the source has it.
    if vr.is_some_and(|v| !v.jumps(spec.fps).is_empty()) {
        vf.push_str(":start_time=0");
    }
    if let Some(surface) = hw {
        vf.push_str(&format!(",hwdownload,format={surface}"));
        // Both surfaces have the same 4:2:0 alignment as the planar pin.
        // A top-left eye is a view, so only unpack that half. Software
        // sources may have other subsampling and keep their original order.
        if let Some(crop) = vr.and_then(crate::vr::Config::crop_expr) {
            vf.push(',');
            vf.push_str(crop);
        }
    }
    vf.push_str(",format=yuv420p|yuv420p10le");
    if let Some(v) = vr {
        vf.push(',');
        if hw.is_none() {
            if let Some(crop) = v.crop_expr() {
                vf.push_str(crop);
                vf.push(',');
            }
        }
        vf.push_str(&v.projection_filter(spec.height, spec.fps));
    }
    vf.push_str(&format!(",scale=-2:{}:flags=bicubic", spec.height));
    vf
}

/// One ffmpeg attempt, writing `part`. Split out so a hardware-decode failure
/// can be retried in software without duplicating the command.
fn run_transcode(
    src: &Source,
    part: &Path,
    spec: &Transcode,
    total_ms: f64,
    vr: Option<&crate::vr::Config>,
    hw: Option<Backend>,
    on_progress: &mut impl FnMut(f64),
) -> Result<()> {
    let vf = norm_filter(spec, vr, hw.and(src.surface));
    let gop = (spec.fps * 2.0).round().max(1.0) as i64;

    let mut cmd = crate::proc::command("ffmpeg");
    cmd.args(["-y", "-nostdin", "-loglevel", "error"]);
    // Input options, before -i: a VR range trim seeks the SOURCE (frame-exact
    // under re-encode), and it falls away entirely on the flat path.
    if let Some(v) = vr {
        let dur = src.duration_ms;
        let (t0, t1) = v.range(dur);
        if t0 > 0.0 || t1 < dur {
            cmd.args(["-ss", &format!("{:.3}", t0 / 1000.0)]);
            cmd.args(["-t", &format!("{:.3}", (t1 - t0) / 1000.0)]);
        }
    }
    // The card is asked for before the input it applies to, and it is asked
    // for whatever the source is -- the dial above already decided whether a
    // flat one gets the offer. A backend is NAMED rather than left to `auto`
    // because the output format is the point, and `auto` has no format to
    // name: it picks a decoder and then hands every frame straight back, where
    // pinning the frame to the device is what lets the gate drop frames that
    // then never cross the bus.
    if let Some(backend) = hw {
        hw_input(&mut cmd, backend);
    }
    cmd.arg("-i")
        .arg(&src.path)
        .args(["-map", "0:v:0", "-map", "0:a:0?"]);
    // Long shot lists can exceed the Windows command-line limit.
    struct FilterFile(std::path::PathBuf);
    impl Drop for FilterFile {
        fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
    }
    let script = part.with_extension("filters");
    let long = vf.len() > 16_000;
    let _cleanup = long.then(|| FilterFile(script.clone()));
    if long {
        std::fs::write(&script, &vf)?;
        cmd.arg(filter_file_option()).arg(&script);
    } else {
        cmd.args(["-vf", &vf]);
    }
    cmd.args(["-c:v", "libx264", "-crf", &spec.crf.to_string()])
        .args(["-preset", &spec.preset])
        .args(["-pix_fmt", "yuv420p"])
        .args(["-g", &gop.to_string(), "-keyint_min", &gop.to_string()])
        .args(["-x264-params", "scenecut=0:open-gop=0"]);
    cmd.args(["-c:a", "aac", "-b:a", "128k"]);
    // No timecode track in the normalize. A source that carries one hands its
    // timecode to the muxer as metadata, which writes a tmcd track next to the
    // video the explicit maps above already chose -- paperwork the normalize
    // has no use for, on the one file every later stage reads.
    cmd.args(["-write_tmcd", "0"]);
    let mut child = cmd
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(part)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start ffmpeg")?;
    // ffmpeg's own reason for a failure is on stderr, and it has to reach the
    // error rather than the console: the window has no console, and
    // the log is written from the error. Drained on
    // its own thread because the loop below is blocked on stdout -- a source
    // that complains on every frame fills the pipe and stalls ffmpeg. Read as
    // bytes, not `lines()`: a source path in the console's code page is not
    // UTF-8, and a reader that stopped at it would stall ffmpeg the same way.
    let stderr = child.stderr.take().map(|err| {
        std::thread::spawn(move || {
            let mut tail = std::collections::VecDeque::new();
            let mut r = BufReader::new(err);
            let mut buf = Vec::new();
            while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                if tail.len() == STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(String::from_utf8_lossy(&buf).into_owned());
                buf.clear();
            }
            tail
        })
    });

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            // ffmpeg reports every few hundred ms, which makes this the transcode's
            // stop point. The half-written file is a `.part` nobody reads.
            if crate::cancel::requested() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(part);
                crate::cancel::check()?;
            }
            if let Some(us) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = us.trim().parse::<f64>() {
                    if total_ms > 0.0 {
                        on_progress((us / 1000.0 / total_ms).clamp(0.0, 1.0));
                    }
                }
            }
        }
    }
    let st = child.wait()?;
    let tail = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    if !st.success() {
        let _ = std::fs::remove_file(part);
        return Err(ffmpeg_failure(
            format!("ffmpeg failed to transcode the source ({st})"),
            tail,
        ));
    }
    Ok(())
}

/// How many of ffmpeg's last stderr lines a failed transcode keeps. Its fatal
/// lines come last: the root cause, then what it stopped, then "Conversion
/// failed!" -- three or four lines, behind however many it complained about
/// before it gave up.
const STDERR_TAIL: usize = 4;

/// A failed ffmpeg run as an error chain: `what` outermost, then ffmpeg's last
/// lines LAST FIRST, so the earliest -- usually the root cause -- is the
/// deepest cause. That is the order `errlog` reads a chain in: what failed,
/// then why, then why that.
fn ffmpeg_failure(what: String, tail: impl IntoIterator<Item = String>) -> anyhow::Error {
    let mut lines = tail
        .into_iter()
        .map(|l| strip_addr(l.trim()))
        .filter(|l| !l.is_empty());
    let Some(root) = lines.next() else {
        return anyhow::anyhow!(what);
    };
    lines
        .fold(anyhow::anyhow!(root), |e, l| e.context(l))
        .context(what)
}

/// `[aac @ 0000026c0478f9c0] Unsupported ...` -> `[aac] Unsupported ...`. The
/// address is a pointer in a process that has already exited, and it makes
/// two reports of the same failure read as different ones.
fn strip_addr(line: &str) -> String {
    if let Some(rest) = line.strip_prefix('[') {
        if let Some((tag, after)) = rest.split_once(']') {
            if let Some((name, addr)) = tag.split_once(" @ ") {
                let addr = addr.trim_start_matches("0x");
                if !addr.is_empty() && addr.chars().all(|c| c.is_ascii_hexdigit()) {
                    return format!("[{name}]{after}");
                }
            }
        }
    }
    line.to_string()
}

/// Raw rgb24 frames off an ffmpeg pipe, on the deploy frame grid.
pub struct Decoder {
    child: Child,
    stdout: BufReader<std::process::ChildStdout>,
    frame_bytes: usize,
    index: usize,
}

impl Decoder {
    pub fn open(
        path: &Path,
        width: usize,
        height: usize,
        fps: f64,
        max_s: Option<f64>,
    ) -> Result<Self> {
        Self::open_at(path, width, height, fps, max_s, 0, None)
    }

    /// `Decoder::open` from an absolute FRAME index, with an optional filter
    /// stage between the fps gate and the squash scale -- the auto-crop's
    /// `crop=W:H:X:Y` (source pixels), or the uncropped path's softening
    /// `scale` down to the bundle's spec height when the one normalized file
    /// is taller than it.
    ///
    /// The seek target is `start_frame`'s own time less `SEEK_GUARD_S`, and
    /// both halves of that matter. An input seek rebases timestamps onto the
    /// target, so the `fps` gate downstream resamples from THAT origin: only
    /// a whole number of frames between the seeked origin and an unseeked
    /// pipe's keeps the two on one grid, which is what lets a segment plan
    /// restart mid-clip without moving the clock. The guard is what stops the
    /// seek from overshooting `start_frame` on millisecond formatting, and it
    /// is a millisecond rather than the half frame it used to be because half
    /// a frame IS the gate's rounding boundary -- exact on a source whose
    /// video starts at zero, one frame off on one that declares a start time,
    /// an edit list, or a video track muxed behind its audio.
    pub fn open_at(
        path: &Path,
        width: usize,
        height: usize,
        fps: f64,
        max_s: Option<f64>,
        start_frame: usize,
        filter: Option<&str>,
    ) -> Result<Self> {
        let mut cmd = crate::proc::command("ffmpeg");
        cmd.args(["-v", "error", "-nostdin"]);
        if start_frame > 0 {
            let ss = start_frame as f64 / fps - SEEK_GUARD_S;
            cmd.args(["-ss", &format!("{ss:.3}")]);
        }
        cmd.arg("-i").arg(path);
        if let Some(t) = max_s {
            cmd.args(["-t", &format!("{t:.3}")]);
        }
        let vf = match filter {
            Some(f) => format!("fps={fps},{f},scale={width}:{height}"),
            None => format!("fps={fps},scale={width}:{height}"),
        };
        let mut child = cmd
            .args(["-vf", &vf])
            .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("could not start ffmpeg to decode")?;
        let stdout = child.stdout.take().expect("piped");
        let frame_bytes = width * height * 3;
        Ok(Self {
            child,
            stdout: BufReader::with_capacity(frame_bytes * 4, stdout),
            frame_bytes,
            index: 0,
        })
    }

    /// The next frame, or `None` at end of stream. A short read is the end of
    /// the stream, never a partial frame.
    ///
    /// The pipe closing is how a decode ENDS and also how it DIES: a source
    /// that goes bad halfway through leaves ffmpeg exiting non-zero with frames
    /// still owed, and from this side that reads exactly like the last frame of
    /// a shorter clip. So the child is asked which of the two it was. It
    /// matters far past this call: a half-decoded clip that returns `false`
    /// here becomes a latent cache of half a video, internally consistent and
    /// indistinguishable from a complete one, and every later run of that clip
    /// reads it as the whole film.
    pub fn next_frame(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        buf.resize(self.frame_bytes, 0);
        match self.stdout.read_exact(buf) {
            Ok(()) => {
                self.index += 1;
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                let st = self.child.wait().context("waiting on the decode")?;
                if !st.success() {
                    bail!(
                        "the decode failed {} frames in (ffmpeg exit {st}) -- the video \
                         goes bad partway through, and half of it is not a draft",
                        self.index
                    );
                }
                Ok(false)
            }
            Err(e) => Err(e).context("decode pipe broke"),
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Frames from a plan of `(start_frame, filter)` segments -- one ffmpeg pipe
/// per segment, switched at exact frame indices. This is how a per-shot
/// auto-crop reaches the encoder WITHOUT touching the clock: the crop lives in
/// each pipe's `-vf` chain (no re-encode, no remux -- a re-encode was measured
/// to land every render path on a different clock), every pipe opens on the
/// absolute frame grid via `open_at`, and timestamps are never read back, so
/// frame `i` sits at `i / fps` by construction. A pipe that under-delivers
/// before its segment boundary is a hard error, never a silent shift: every
/// later frame would be mis-indexed, which is exactly the drift this design
/// exists to make impossible.
pub struct SegmentedDecoder {
    path: std::path::PathBuf,
    width: usize,
    height: usize,
    fps: f64,
    max_s: Option<f64>,
    /// (first frame, filter) per segment, sorted, first at frame 0.
    segs: Vec<(usize, Option<String>)>,
    cur: Option<Decoder>,
    seg: usize,
    index: usize, // absolute frame index of the NEXT frame
}

impl SegmentedDecoder {
    pub fn open(
        path: &Path,
        width: usize,
        height: usize,
        fps: f64,
        max_s: Option<f64>,
        segs: Vec<(usize, Option<String>)>,
    ) -> Result<Self> {
        anyhow::ensure!(
            segs.first().map(|s| s.0) == Some(0),
            "a segment plan must start at frame 0"
        );
        anyhow::ensure!(
            segs.windows(2).all(|w| w[0].0 < w[1].0),
            "segment plan is not strictly ordered"
        );
        Ok(Self {
            path: path.to_path_buf(),
            width,
            height,
            fps,
            max_s,
            segs,
            cur: None,
            seg: 0,
            index: 0,
        })
    }

    fn seg_end(&self) -> usize {
        self.segs.get(self.seg + 1).map(|s| s.0).unwrap_or(usize::MAX)
    }

    pub fn next_frame(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        if let Some(t) = self.max_s {
            // the same cutoff a single pipe's `-t` produces on the fps grid
            if self.index as f64 >= t * self.fps {
                return Ok(false);
            }
        }
        if self.index >= self.seg_end() {
            self.seg += 1;
            self.cur = None;
        }
        if self.cur.is_none() {
            let (start, filter) = &self.segs[self.seg];
            // each pipe keeps the run's own -t semantics, measured from 0
            let rem = self.max_s.map(|t| t - *start as f64 / self.fps);
            self.cur = Some(Decoder::open_at(
                &self.path,
                self.width,
                self.height,
                self.fps,
                rem,
                *start,
                filter.as_deref(),
            )?);
        }
        if self.cur.as_mut().expect("opened above").next_frame(buf)? {
            self.index += 1;
            return Ok(true);
        }
        // the pipe ended: at the last segment that IS the end of the clip, but
        // before a boundary it means every later frame would be mis-indexed
        anyhow::ensure!(
            self.seg + 1 >= self.segs.len(),
            "decode under-delivered: the pipe for segment {} ended at frame {} \
             before the next rect boundary at frame {} -- refusing to continue \
             on a shifted clock",
            self.seg,
            self.index,
            self.seg_end(),
        );
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::{deep_pix_fmt, ffmpeg_failure, Source, norm_filter, strip_addr, HW_BACKENDS, Decoder, HwAccel, SegmentedDecoder};
    use crate::bundle::Transcode;
    use std::path::{Path, PathBuf};

    /// The first line is what 6.1.1 prints, and the last one 9.1.
    #[test]
    fn a_filter_file_is_named_the_way_this_ffmpeg_knows() {
        let of = |line: &str| super::filter_file_option_of(format!("ffmpeg version x\nlibavutil 1. 2.3\n{line}\n").as_bytes());
        assert_eq!(of("libavfilter     9. 12.100 /  9. 12.100"), "-filter_script:v");
        assert_eq!(of("libavfilter     7.110.100 /  7.110.100"), "-filter_script:v");
        assert_eq!(of("libavfilter    10.  1.100 / 10.  1.100"), "-/filter:v");
        assert_eq!(of("libavfilter    12.  8.100 / 12.  8.100"), "-/filter:v");
        assert_eq!(of(""), "-/filter:v");
    }

    fn first_dims(report: &str) -> Option<(usize, usize)> {
        super::picture(&serde_json::from_str(report).ok()?).map(|(_, dims)| dims)
    }

    #[test]
    fn dims_read_the_one_video_stream() {
        let r = r#"{"streams":[{"width":1920,"height":1080}]}"#;
        assert_eq!(first_dims(r), Some((1920, 1080)));
    }

    #[test]
    fn source_uses_container_time_and_the_first_picture_for_both_size_and_depth() {
        let report = serde_json::json!({
            "format": {"duration": "14.125"},
            "streams": [
                {"codec_type": "data"},
                {"width": 7680, "height": 3840, "pix_fmt": "yuv420p10le", "duration": "3"},
                {"width": 1280, "height": 720, "pix_fmt": "yuv420p"}
            ]
        });
        let src = Source::parse(Path::new("clip"), &report).unwrap();
        assert_eq!(src.duration_ms, 14125.0);
        assert_eq!(src.dims, Some((7680, 3840)));
        assert_eq!(src.surface, Some("p010le"));
    }

    #[test]
    fn missing_depth_declines_hardware_and_missing_time_still_fails() {
        let mut report = serde_json::json!({
            "format": {"duration": "0.75"},
            "streams": [{"width": 640, "height": 360}]
        });
        let path = Path::new("clip");
        assert_eq!(Source::parse(path, &report).unwrap().surface, None);
        report["streams"][0]["pix_fmt"] = "unknown".into();
        assert_eq!(Source::parse(path, &report).unwrap().surface, None);
        report["format"]["duration"] = "N/A".into();
        assert!(Source::parse(path, &report).is_err());
    }

    fn spec() -> Transcode {
        Transcode { height: 480, fps: 30.0, crf: 23, preset: "medium".to_string() }
    }

    /// The gate comes first so nothing behind it is ever handed a frame that
    /// gets dropped anyway -- the format turn included, which is the one the
    /// card would otherwise pay for twice over on a 60 fps source.
    #[test]
    fn the_normalize_chain_gates_the_rate_then_turns_the_format() {
        let f = norm_filter(&spec(), None, None);
        assert_eq!(f, "fps=30,format=yuv420p|yuv420p10le,scale=-2:480:flags=bicubic");
    }

    /// A failed transcode reads like every other failure in the log: what
    /// failed, then why, then why that -- so ffmpeg's FIRST line, the one that
    /// usually names the cause, is the deepest.
    #[test]
    fn a_failed_transcode_carries_ffmpegs_reason_root_cause_deepest() {
        let tail = [
            "[aac @ 0000026c0478f9c0] Unsupported channel layout \"9 channels\"
",
            "  
",
            "[aost#0:1/aac @ 0x5581e2a0] Error while opening encoder
",
            "Conversion failed!
",
        ]
        .map(String::from);
        let e = ffmpeg_failure("ffmpeg failed to transcode the source (exit code: 1)".into(), tail);
        let chain: Vec<String> = e.chain().map(|c| c.to_string()).collect();
        assert_eq!(
            chain,
            [
                "ffmpeg failed to transcode the source (exit code: 1)",
                "Conversion failed!",
                "[aost#0:1/aac] Error while opening encoder",
                "[aac] Unsupported channel layout \"9 channels\"",
            ]
        );
    }

    /// An ffmpeg that said nothing still fails with the plain message.
    #[test]
    fn a_silent_ffmpeg_fails_with_the_message_alone() {
        let e = ffmpeg_failure("ffmpeg failed".into(), ["
".to_string()]);
        assert_eq!(e.chain().count(), 1);
        assert_eq!(e.to_string(), "ffmpeg failed");
    }

    /// Only a pointer goes: a tag that merely contains " @ " keeps its text.
    #[test]
    fn strip_addr_drops_the_pointer_and_nothing_else() {
        assert_eq!(strip_addr("[null @ 0000026c0478f9c0] dts"), "[null] dts");
        assert_eq!(strip_addr("[h264 @ 0x7f3a] bad"), "[h264] bad");
        assert_eq!(strip_addr("[in @ the end] x"), "[in @ the end] x");
        assert_eq!(strip_addr("Conversion failed!"), "Conversion failed!");
        assert_eq!(strip_addr("[out#0/mp4] Nothing was written"), "[out#0/mp4] Nothing was written");
    }

    /// Naming both planar depths is what keeps the software turn free: a
    /// software decode of either is already in one of them, so nothing is
    /// converted.
    #[test]
    fn the_software_turn_offers_both_planar_depths() {
        let f = norm_filter(&spec(), None, None);
        let turn = f.split(',').nth(1).unwrap();
        assert!(turn.contains("yuv420p|") && turn.contains("yuv420p10le"), "{turn}");
    }

    /// The download sits BEHIND the gate, so the frames the gate drops are
    /// dropped on the card and never cross the bus -- and it joins the SAME
    /// pin the software chain uses, so both sides hand `v360` one frame.
    #[test]
    fn the_card_gates_before_the_bus_then_joins_the_pin() {
        let f = norm_filter(&spec(), None, Some("nv12"));
        assert_eq!(
            f,
            "fps=30,hwdownload,format=nv12,format=yuv420p|yuv420p10le,scale=-2:480:flags=bicubic"
        );
        let gate = f.find("fps=30").expect("gated");
        let bus = f.find("hwdownload").expect("brought back");
        let pin = f.find("format=yuv420p|").expect("pinned");
        assert!(gate < bus && bus < pin, "{f}");
    }

    /// No filter in either chain belongs to a vendor. The one thing a backend
    /// contributes is the format its own frames arrive in, and that is a name
    /// passed IN -- so the same chain serves every card there is.
    #[test]
    fn neither_chain_names_a_vendor() {
        for hw in [None, Some("nv12"), Some("p010le")] {
            let f = norm_filter(&spec(), Some(&crate::vr::Config::default()), hw);
            for vendor in ["cuda", "npp", "qsv", "vaapi", "amf", "vulkan", "opencl"] {
                assert!(!f.contains(vendor), "{vendor} in {f}");
            }
        }
    }

    /// A 10-bit source keeps its depth ACROSS the bus, so `v360` is handed the
    /// same frame the software chain hands it. Taking the depth down early
    /// projects a shallower picture, and the encoder's 8-bit tail cannot put
    /// it back.
    #[test]
    fn a_deep_source_stays_deep_until_the_encoder() {
        let f = norm_filter(&spec(), Some(&crate::vr::Config::default()), Some("p010le"));
        assert!(f.starts_with("fps=30,hwdownload,format=p010le,crop=iw/2:ih:0:0,format=yuv420p|yuv420p10le,"), "{f}");
        let v360 = f.find("v360=").expect("flattened");
        assert!(!f[..v360].contains(",format=yuv420p,"), "depth dropped before the projection: {f}");
    }

    /// A source whose depth cannot be read declines the card entirely. Half a
    /// wrong guess would be caught -- `hwdownload` refuses a frame that is not
    /// in the format it was named -- and the other half would not: a card told
    /// `nv12` for a 10-bit stream converts down to it without complaint.
    #[test]
    fn an_unreadable_source_declines_the_card() {
        let missing = std::env::temp_dir()
            .join(format!("gs_no_such_source_{}.mp4", std::process::id()));
        assert!(Source::probe(&missing).is_err());
    }

    /// Every backend is one the OPERATING SYSTEM offers, reaching whatever
    /// card is behind it, and each carries the frame format that backend
    /// actually hands back -- naming the backend twice fails the filter graph
    /// rather than the device, which reads as a card that cannot do the job.
    #[test]
    fn the_backends_are_os_generic_and_carry_their_own_format() {
        for (backend, fmt) in HW_BACKENDS {
            assert!(
                matches!(*backend, "d3d11va" | "vaapi" | "vulkan" | "dxva2"),
                "{backend} is a vendor's, not the system's"
            );
            assert!(!fmt.is_empty());
        }
        let fmt_of = |b: &str| HW_BACKENDS.iter().find(|(x, _)| *x == b).unwrap().1;
        assert_eq!(fmt_of("vaapi"), "vaapi");
        assert_eq!(fmt_of("vulkan"), "vulkan");
        #[cfg(windows)]
        {
            assert_eq!(fmt_of("d3d11va"), "d3d11");
            assert_eq!(fmt_of("dxva2"), "dxva2_vld");
        }
    }

    /// The depth is the number BEHIND the layout, not a number anywhere in
    /// the name: `yuv410p` is 8-bit and carries a `10` that is a chroma
    /// layout. The semi-planar names the card hands back count too.
    #[test]
    fn the_depth_is_read_from_behind_the_layout() {
        for shallow in ["yuv420p", "yuvj420p", "yuv410p", "nv12", "rgb24"] {
            assert!(!deep_pix_fmt(shallow), "{shallow} read as deep");
        }
        for deep in ["yuv420p10le", "yuv420p10be", "yuv422p10le", "yuv444p12le", "p010le"] {
            assert!(deep_pix_fmt(deep), "{deep} read as shallow");
        }
    }

    /// A VR source flattens BEHIND the gate, whoever decoded it: v360 is the
    /// costliest filter in the graph and must never run on a frame the gate is
    /// about to drop. It also runs on the CPU either way -- there is no CUDA
    /// v360 -- so on the card's path it sits behind the bus as well.
    #[test]
    fn vr_flattening_sits_behind_the_gate() {
        let cfg = crate::vr::Config::default();
        for hw in [None, Some("yuv420p"), Some("yuv420p10le")] {
            let f = norm_filter(&spec(), Some(&cfg), hw);
            let gate = f.find("fps=30").expect("gated");
            let v360 = f.find("v360=").expect("flattened");
            let scale = f.find("scale=-2:480").expect("scaled");
            assert!(gate < v360 && v360 < scale, "{f}");
            assert!(f.starts_with("fps=30,"), "{f}");
            if hw.is_some() {
                assert!(f.find("hwdownload").unwrap() < v360, "{f}");
            }
        }
    }

    #[test]
    fn hardware_unpacks_only_the_selected_eye_at_its_original_depth() {
        let pin = "format=yuv420p|yuv420p10le";
        for layout in ["sbs", "tb", "mono"] {
            let cfg = crate::vr::Config { layout: layout.into(), ..Default::default() };
            let crop = cfg.crop_expr().map(|s| format!("{s},")).unwrap_or_default();
            let project = cfg.projection_filter(480, 30.0);
            for surface in ["nv12", "p010le"] {
                assert_eq!(
                    norm_filter(&spec(), Some(&cfg), Some(surface)),
                    format!("fps=30,hwdownload,format={surface},{crop}{pin},{project},scale=-2:480:flags=bicubic"),
                );
            }
            assert_eq!(
                norm_filter(&spec(), Some(&cfg), None),
                format!("fps=30,{pin},{crop}{project},scale=-2:480:flags=bicubic"),
            );
        }
    }

    /// Compare each frame to an independent fixed projection, including the
    /// return to the original direction. Simulate downloaded hardware surfaces
    /// so the test also runs on a machine without a hardware decoder.
    #[test]
    #[ignore = "uses real FFmpeg, run serially"]
    fn timed_views_match_fixed_projections() {
        let spec = Transcode { height: 90, ..spec() };
        let mut cfg = crate::vr::Config { range_ms: Some([1000., 2000.]), ..Default::default() };
        cfg.split(500.);
        cfg.edit(500., |c| c.aim.yaw = 10.);
        for t in [1100., 1200., 1300., 1400., 1500., 2000.] {
            cfg.split(t);
        }
        cfg.edit(1100., |c| c.roll = -6.);
        cfg.edit(1200., |c| { c.roll = -6.; c.h_fov = 70.; });
        cfg.edit(1300., |c| { c.aim.yaw = -50.; c.aim.pitch = 4.; c.v_fov = Some(49.); });
        cfg.edit(2000., |c| c.roll = 90.);
        assert_eq!(cfg.jumps(spec.fps), [3, 6, 9, 12]);
        for surface in [None, Some("nv12"), Some("p010le")] {
            let render = |c: &crate::vr::Config| {
                let filter = norm_filter(&spec, Some(c), surface).replace("hwdownload,", "");
                let out = crate::proc::command("ffmpeg")
                    .args(["-v", "error", "-f", "lavfi", "-ss", "1", "-t", "1", "-i", "testsrc2=s=512x256:r=60:d=3"])
                    .args(["-vf", &filter, "-pix_fmt", "yuv420p", "-f", "framehash", "-"])
                    .output().unwrap();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                String::from_utf8(out.stdout).unwrap().lines()
                    .filter(|s| !s.starts_with('#')).map(str::to_owned).collect::<Vec<_>>()
            };
            let actual = render(&cfg);
            assert_eq!(actual.len(), 30);
            for (a, z) in [(0, 3), (3, 6), (6, 9), (9, 12), (12, 30)] {
                let reference = render(&cfg.at(1000. + a as f64 / spec.fps * 1000.));
                assert_eq!(actual[a..z], reference[a..z], "{surface:?}, frames {a}..{z}");
            }
        }
    }

    /// Several views must not move a video that starts behind its audio.
    #[test]
    #[ignore = "uses real FFmpeg, run serially"]
    fn timed_views_keep_the_clock_of_a_late_video() {
        let dir = clock_dir();
        let src = dir.join("late.mp4");
        ffmpeg_ok(&["-f", "lavfi", "-i", "sine=d=4", "-itsoffset", "0.5", "-f", "lavfi", "-i", "testsrc2=s=512x256:r=30:d=3",
            "-map", "1:v", "-map", "0:a", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", src.to_str().unwrap()]);
        let one = crate::vr::Config::default();
        let mut two = one.clone();
        two.split(2000.);
        two.edit(2000., |c| c.aim.yaw = 60.);
        let frames = |cfg: &crate::vr::Config, name: &str| {
            let out = dir.join(name);
            let vf = norm_filter(&Transcode { height: 90, ..spec() }, Some(cfg), None);
            ffmpeg_ok(&["-i", src.to_str().unwrap(), "-map", "0:v:0", "-map", "0:a:0", "-vf", &vf,
                "-c:v", "ffv1", "-c:a", "aac", out.to_str().unwrap()]);
            let mut dec = Decoder::open(&out, 64, 64, 30.0, None).unwrap();
            all_frames(&mut |x| dec.next_frame(x))
        };
        let (a, b) = (frames(&one, "late-one.mkv"), frames(&two, "late-two.mkv"));
        assert_eq!(a.len(), b.len());
        assert_eq!((0..a.len()).find(|&i| a[i] != b[i]), Some(60), "the view changes on frame 60 and nothing else does");
    }

    /// Exercise the semi-planar path even on CI without a device. Compare
    /// every frame after the projection with unpacking the full surface.
    #[test]
    #[ignore = "uses real FFmpeg, run serially"]
    fn both_eye_layouts_keep_exact_pixels_when_cropped_before_unpack() {
        let spec = spec();
        for surface in ["nv12", "p010le"] {
            for layout in ["sbs", "tb"] {
                let cfg = crate::vr::Config { layout: layout.into(), ..Default::default() };
                let early = norm_filter(&spec, Some(&cfg), Some(surface))
                    .replace("hwdownload,", "");
                let late = norm_filter(&spec, Some(&cfg), None)
                    .replacen("fps=30,", &format!("fps=30,format={surface},"), 1);
                let render = |vf: &str| {
                    let out = crate::proc::command("ffmpeg")
                        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=1282x722:r=60:d=0.4"])
                        .args(["-vf", vf, "-pix_fmt", "yuv420p", "-f", "framehash", "-"])
                        .output().unwrap();
                    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                    assert!(out.stdout.len() > 1024);
                    out.stdout
                };
                assert_eq!(render(&early), render(&late), "{layout} {surface}");
            }
        }
    }

    /// Only auto runs timing samples. On may try a device even on a short clip.
    #[test]
    fn the_decode_dial_says_who_gets_asked_and_who_must_earn_it() {
        assert!(HwAccel::Auto.offered() && HwAccel::Auto.must_pay());
        assert!(HwAccel::On.offered() && !HwAccel::On.must_pay());
        assert!(!HwAccel::Off.offered());
    }

    fn source(secs: u32) -> Source {
        Source {
            path: "clip".into(),
            duration_ms: f64::from(secs) * 1000.0,
            dims: Some((3840, 2160)),
            surface: Some("nv12"),
        }
    }

    #[test]
    fn no_race_for_short_trims_overrides_or_unknown_depth() {
        let short = source(3);
        let mut long = source(3600);
        let trim = crate::vr::Config { range_ms: Some([1234.0, 5432.0]), ..Default::default() };
        let never = |_, _| panic!("unnecessary decoder benchmark");
        assert!(super::candidates(HwAccel::Auto, &short, None, never).is_empty());
        assert!(super::candidates(HwAccel::Auto, &long, Some(&trim), never).is_empty());
        assert!(super::candidates(HwAccel::Off, &long, None, never).is_empty());
        assert_eq!(super::candidates(HwAccel::On, &short, None, never), HW_BACKENDS);
        long.surface = None;
        assert!(super::candidates(HwAccel::On, &long, None, never).is_empty());
        assert!(super::candidates(HwAccel::Auto, &long, None, never).is_empty());
    }

    #[test]
    fn a_mixed_batch_rechecks_capability_and_times_the_trimmed_range() {
        use std::time::Duration;
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let mut deep = source(600);
        deep.surface = Some("p010le");
        let trim = crate::vr::Config { range_ms: Some([100_000.0, 200_000.0]), ..Default::default() };
        let cpu = Duration::from_millis(330);
        let fast = Duration::from_millis(210);
        let choose = |src: &Source, supported| {
            super::candidates(HwAccel::Auto, src, Some(&trim), |seek, hw| {
                assert_eq!(seek, 110.0);
                if hw.is_none() { Some(cpu) } else { (hw == supported).then_some(fast) }
            })
        };
        assert!(choose(&deep, None).is_empty());
        assert!(super::candidates(HwAccel::Auto, &deep, None, |_, hw| {
            assert!(hw.is_some(), "unneeded software benchmark with no hardware");
            None
        }).is_empty());
        assert_eq!(choose(&source(600), Some(HW_BACKENDS[0])), &HW_BACKENDS[..1]);
        let last = HW_BACKENDS.len() - 1;
        assert_eq!(choose(&deep, Some(HW_BACKENDS[last])), &HW_BACKENDS[last..]);
        assert!(super::candidates(HwAccel::Auto, &deep, None, |_, _| Some(cpu)).is_empty());
        assert!(super::candidates(HwAccel::Auto, &deep, None, |_, hw| hw.map(|_| fast)).is_empty());
    }

    #[test]
    fn try_another_device_only_on_startup_failure_and_never_on_cancel() {
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let mut calls = Vec::new();
        super::with_fallback(HW_BACKENDS, |hw, started| {
            calls.push(hw);
            if hw.is_none() {
                return Ok(());
            }
            *started = calls.len() == 2;
            anyhow::bail!("decoder refused");
        }).unwrap();
        assert_eq!(calls, [Some(HW_BACKENDS[0]), Some(HW_BACKENDS[1]), None]);
        calls.clear();
        let err = super::with_fallback(HW_BACKENDS, |hw, _| {
            calls.push(hw);
            Err(crate::cancel::Cancelled.into())
        }).unwrap_err();
        assert!(crate::cancel::is_cancel(&err));
        assert_eq!(calls, [Some(HW_BACKENDS[0])]);
    }

    #[test]
    fn unsupported_hardware_falls_back_once_and_retains_software_failure() {
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let mut attempts = 0;
        let e = super::with_fallback(HW_BACKENDS, |hw, _| {
            attempts += 1;
            if hw.is_some() {
                anyhow::bail!("no device");
            }
            anyhow::bail!("bad input");
        }).unwrap_err();
        assert_eq!(attempts, HW_BACKENDS.len() + 1);
        assert_eq!(e.root_cause().to_string(), "bad input");
    }

    /// THE timecode case: an MP4 whose video is tied to a tmcd track by a
    /// track reference is reported twice by ffprobe 9, and the answer is
    /// still the video's size rather than an error.
    #[test]
    fn dims_survive_a_video_reported_twice() {
        let r = r#"{"streams":[{"width":854,"height":480},{"width":854,"height":480}]}"#;
        assert_eq!(first_dims(r), Some((854, 480)));
    }

    /// A member with no picture is skipped rather than answered with.
    #[test]
    fn dims_skip_a_stream_without_a_picture() {
        let r = r#"{"streams":[{"codec_type":"data"},{"width":1920,"height":1080}]}"#;
        assert_eq!(first_dims(r), Some((1920, 1080)));
    }

    #[test]
    fn dims_of_a_report_with_no_picture_at_all_are_none() {
        assert_eq!(first_dims(r#"{"streams":[]}"#), None);
        assert_eq!(first_dims("not json"), None);
    }

    /// A short synthetic clip in the normalize encode spec (H.264, fixed
    /// GOP), built once under target/. Motion in every frame, so an
    /// off-by-one seam cannot pass as identical bytes.
    fn seam_clip() -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/seam_test");
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("testsrc.mp4");
        if !clip.exists() {
            let st = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("testsrc2=size=854x480:rate=30:duration=12")
                .args(["-c:v", "libx264", "-crf", "23", "-pix_fmt", "yuv420p"])
                .args(["-g", "60", "-keyint_min", "60"])
                .args(["-x264-params", "scenecut=0:open-gop=0"])
                .arg(&clip)
                .status()
                .expect("ffmpeg runs");
            assert!(st.success(), "test clip encode failed");
        }
        clip
    }

    fn all_frames(dec: &mut impl FnMut(&mut Vec<u8>) -> anyhow::Result<bool>) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        let mut buf = Vec::new();
        while dec(&mut buf).unwrap() {
            frames.push(buf.clone());
        }
        frames
    }

    /// The plan the reported clip produces, from the far side of the check
    /// that refused it. Its cuts quantize to `[0, 89, 598, 715, 1235]` on the
    /// 30 fps grid; carrying the frame-0 cut into the shot starts is what put
    /// two segments on frame 0 and stopped the run at ENCODE.
    #[test]
    fn a_shot_plan_starting_twice_on_frame_zero_is_refused() {
        let src = Path::new("no-such-file.mp4");
        let good = vec![(0, None), (89, None), (598, None), (715, None), (1235, None)];
        assert!(SegmentedDecoder::open(src, 64, 64, 30.0, None, good).is_ok());

        let doubled = vec![(0, None), (0, None), (89, None), (598, None)];
        let e = SegmentedDecoder::open(src, 64, 64, 30.0, None, doubled)
            .err()
            .expect("two segments on one frame must not be a plan");
        assert!(e.to_string().contains("strictly ordered"), "{e}");
    }

    /// THE drift check: a multi-segment identity plan must reproduce the
    /// single-pass decode byte for byte -- every pipe restart lands on its
    /// exact frame, including across a single-frame segment. This is what
    /// makes a per-shot crop unable to move the clock.
    #[test]
    #[ignore = "decodes with the real ffmpeg; run explicitly: cargo test -- --ignored seam"]
    fn seam_segmented_decode_is_byte_identical_to_single_pass() {
        let clip = seam_clip();
        let mut single = Decoder::open(&clip, 384, 384, 30.0, None).unwrap();
        let a = all_frames(&mut |b| single.next_frame(b));

        let segs = vec![(0, None), (100, None), (101, None), (250, None)];
        let mut seg = SegmentedDecoder::open(&clip, 384, 384, 30.0, None, segs).unwrap();
        let b = all_frames(&mut |b| seg.next_frame(b));

        assert_eq!(a.len(), b.len(), "segment plan changed the frame count");
        assert!(a.len() > 300, "test clip too short to stress the seams");
        for (i, (fa, fb)) in a.iter().zip(&b).enumerate() {
            assert_eq!(fa, fb, "frame {i} differs across a segment seam");
        }
    }

    /// A cropped segment keeps the count (the clock) while changing the
    /// pixels -- and only inside its own segment.
    #[test]
    #[ignore = "decodes with the real ffmpeg; run explicitly: cargo test -- --ignored seam"]
    fn seam_cropped_segment_changes_pixels_not_the_clock() {
        let clip = seam_clip();
        let mut single = Decoder::open(&clip, 384, 384, 30.0, None).unwrap();
        let a = all_frames(&mut |b| single.next_frame(b));

        let segs = vec![
            (0, None),
            (120, Some("crop=534:300:160:90".to_string())),
            (240, None),
        ];
        let mut seg = SegmentedDecoder::open(&clip, 384, 384, 30.0, None, segs).unwrap();
        let b = all_frames(&mut |b| seg.next_frame(b));

        assert_eq!(a.len(), b.len(), "a crop must never change the frame count");
        assert_eq!(a[0], b[0]);
        assert_eq!(a[119], b[119], "last frame before the crop segment");
        assert_ne!(a[120], b[120], "the cropped segment shows different pixels");
        assert_eq!(a[240], b[240], "first frame after the crop segment");
        assert_eq!(a[a.len() - 1], b[b.len() - 1]);
    }

    /// The seam invariant on containers that carry their OWN timeline. The
    /// clip above starts at zero with no edit list, which is the easy case;
    /// a real source can declare a start time, mux its video behind its
    /// audio, or hold a copy-seek's edit list, and the normalized copy
    /// adopts that timeline. Each pipe restart seeks into it, so this is
    /// where a segment plan would pick up a constant offset the single pass
    /// never sees -- and a per-shot crop would then move the clock after all.
    #[test]
    #[ignore = "decodes with the real ffmpeg; run explicitly: cargo test -- --ignored seam"]
    fn seam_holds_on_containers_that_declare_their_own_timeline() {
        let dir = clock_dir();
        let b = clock_base().to_str().unwrap().to_string();
        let startts = dir.join("seam_startts.mp4");
        ffmpeg_ok(&["-i", &b, "-c", "copy", "-output_ts_offset", "0.066",
                    startts.to_str().unwrap()]);
        let audio = dir.join("seam_audiolate.mp4");
        ffmpeg_ok(&["-itsoffset", "0.1", "-i", &b,
                    "-f", "lavfi", "-i", "sine=f=440:r=48000:d=8",
                    "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac",
                    audio.to_str().unwrap()]);
        let elst = dir.join("seam_elst.mp4");
        ffmpeg_ok(&["-ss", "0.066", "-i", &b, "-c", "copy", elst.to_str().unwrap()]);

        let mut bad = Vec::new();
        for (name, src) in [
            ("start_time", startts),
            ("audio_ahead", audio),
            ("edit_list", elst),
        ] {
            let mut single = Decoder::open(&src, 64, 64, 30.0, None).unwrap();
            let a = all_frames(&mut |x| single.next_frame(x));
            let segs = vec![(0, None), (37, None), (38, None), (120, None)];
            let mut seg = SegmentedDecoder::open(&src, 64, 64, 30.0, None, segs).unwrap();
            let c = all_frames(&mut |x| seg.next_frame(x));
            assert!(a.len() > 150, "{name}: decoded nothing to compare");
            if a.len() != c.len() {
                bad.push(format!("{name}: segment plan changed the frame count \
                                  ({} -> {})", a.len(), c.len()));
                continue;
            }
            if let Some(i) = (0..a.len()).find(|&i| a[i] != c[i]) {
                bad.push(format!("{name}: first differing frame is {i} \
                                  (segment starts are 0/37/38/120)"));
            }
        }
        assert!(bad.is_empty(), "a segment seam moved the clock:\n  {}", bad.join("\n  "));
    }

    // ---- the normalize clock -------------------------------------------------
    //
    // The funscript plays against the SOURCE, but every row it was written from
    // was decoded from the NORMALIZED copy, so the two have to hold the same
    // picture at the same time. Progressive drift is excluded by construction
    // (the `fps` filter maps by presentation time), but a CONSTANT offset can
    // ride in on container timing -- a video start_time, an mp4 edit list, an
    // audio track muxed ahead of the video. Training would absorb such an
    // offset in the per-clip lag fit; deploy has no lag stage and would ship it.
    // So these engineer the offsets deliberately and measure what comes out.

    fn clock_dir() -> PathBuf {
        // Concurrent test runs (including WSL) can use different FFmpeg
        // builds in one checkout. Keep each run's comparisons independent.
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target/clock_test")
            .join(format!("{}-{}", std::env::consts::OS, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ffmpeg_ok(args: &[&str]) {
        let st = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(args)
            .status()
            .expect("ffmpeg runs");
        assert!(st.success(), "ffmpeg failed: {args:?}");
    }

    /// The base source: every frame a FLAT grey whose value is two
    /// incommensurate sines of the frame index. That makes the mean-luma
    /// series unique across the clip (the sines only realign past its end), so
    /// correlating two decodes of it has exactly one peak -- and it survives
    /// H.264 and a rescale, which a fine pattern would not.
    fn clock_base() -> PathBuf {
        let clip = clock_dir().join("base.mp4");
        if !clip.exists() {
            ffmpeg_ok(&[
                "-f", "lavfi", "-i", "color=c=black:s=320x180:r=30:d=8",
                "-vf", "geq=lum=128+60*sin(N/7)+50*sin(N/13):cb=128:cr=128",
                "-c:v", "libx264", "-crf", "16", "-pix_fmt", "yuv420p",
                "-g", "30", "-keyint_min", "30", "-x264-params", "scenecut=0:open-gop=0",
                clip.to_str().unwrap(),
            ]);
        }
        clip
    }

    /// Per-frame mean luma on the DEPLOY grid -- the same decode path the
    /// encoder is fed from, so what this measures is what the model sees.
    fn luma_series(path: &Path) -> Vec<f64> {
        let mut dec = Decoder::open(path, 32, 32, 30.0, None).unwrap();
        let (mut out, mut buf) = (Vec::new(), Vec::new());
        while dec.next_frame(&mut buf).unwrap() {
            out.push(buf.iter().map(|&b| b as f64).sum::<f64>() / buf.len() as f64);
        }
        out
    }

    /// The whole-frame shift that best aligns `b` onto `a` (positive = `b`'s
    /// content sits LATER), with the correlation it reached.
    fn best_shift(a: &[f64], b: &[f64], max: i64) -> (i64, f64) {
        let mut best = (0i64, f64::NEG_INFINITY);
        for s in -max..=max {
            let (mut xs, mut ys) = (Vec::new(), Vec::new());
            for i in 0..a.len() as i64 {
                let j = i - s; // b[j] should hold what a[i] holds
                if j >= 0 && (j as usize) < b.len() {
                    xs.push(a[i as usize]);
                    ys.push(b[j as usize]);
                }
            }
            if xs.len() < 60 {
                continue;
            }
            let n = xs.len() as f64;
            let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
            let mut num = 0.0;
            let (mut dx, mut dy) = (0.0, 0.0);
            for (x, y) in xs.iter().zip(&ys) {
                num += (x - mx) * (y - my);
                dx += (x - mx).powi(2);
                dy += (y - my).powi(2);
            }
            let r = if dx > 0.0 && dy > 0.0 { num / (dx * dy).sqrt() } else { 0.0 };
            if r > best.1 {
                best = (s, r);
            }
        }
        best
    }

    /// THE cache check: the dial is a speed dial, so both ends of it have to
    /// write the same BYTES. The cache keys the normalize on the source and
    /// the spec and cannot see who decoded, so a card that wrote its own
    /// picture would be served to a later run that asked for software.
    ///
    /// Both depths run, because they fail differently: 8-bit is the case where
    /// a wrong format is quietly converted, 10-bit the case where the whole
    /// projection would run a depth down. A machine with no usable card still
    /// passes -- it decodes both in software, which is the fallback working.
    #[test]
    #[ignore = "transcodes with the real ffmpeg; run explicitly: cargo test -- --ignored card"]
    fn the_card_and_the_processor_write_the_same_bytes() {
        let dir = clock_dir();
        let spec = crate::bundle::Transcode {
            height: 240,
            fps: 30.0,
            crf: 23,
            preset: "veryfast".to_string(),
        };
        for (depth, pix, codec) in
            [("8bit", "yuv420p", "libx264"), ("10bit", "yuv420p10le", "libx265")]
        {
            let src = dir.join(format!("card_{depth}.mp4"));
            ffmpeg_ok(&[
                "-f", "lavfi", "-i", "testsrc2=s=640x360:r=60:d=4",
                "-c:v", codec, "-pix_fmt", pix, "-preset", "veryfast",
                src.to_str().unwrap(),
            ]);
            let mut out = Vec::new();
            for (name, dial) in
                [("card", HwAccel::On), ("cpu", HwAccel::Off), ("auto", HwAccel::Auto)]
            {
                let norm = dir.join(format!("card_{depth}_{name}.mp4"));
                let _ = std::fs::remove_file(&norm);
                super::transcode(&Source::probe(&src).unwrap(), &norm, &spec, 4000.0, None, dial, |_| {}).unwrap();
                out.push(std::fs::read(&norm).unwrap());
            }
            assert_eq!(
                out[0], out[1],
                "{depth}: the card and the processor wrote different normalizes"
            );
            assert_eq!(
                out[1], out[2],
                "{depth}: `auto` wrote a third thing -- whichever way it went, \
                 it has to land on the file the other two agree on"
            );
        }
    }

    #[test]
    #[ignore = "uses real FFprobe, run serially"]
    fn preflight_keeps_the_duration_of_flat_and_hand_marked_sources() {
        let src = clock_base();
        let (duration, flat) = crate::vr_need(&src, &clock_dir(), false, false);
        assert_eq!(duration, 8000.0);
        assert!(flat.is_none());
        let (marked_duration, marked) = crate::vr_need(&src, &clock_dir(), true, false);
        assert_eq!(marked_duration, duration);
        assert_eq!(marked.unwrap().clip.dur_ms, duration);
    }

    #[test]
    #[ignore = "uses real FFmpeg, run serially"]
    fn helping_with_exposure_preserves_the_median_and_checks_cancellation() {
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let src = clock_base();
        let sample = |help| crate::exposure::probe(&src, 96, 30.0, 240, help, || {});
        let one = sample(false).unwrap();
        let two = sample(true).unwrap();
        assert_eq!((one.median, one.gamma), (two.median, two.gamma));
        crate::cancel::request();
        let stopped = crate::exposure::probe(&src, 96, 30.0, 240, true, || {
            panic!("preparation started after cancellation");
        });
        crate::cancel::reset();
        assert!(crate::cancel::is_cancel(&stopped.err().expect("cancelled")));
        let stopped = crate::exposure::probe(&src, 96, 30.0, 240, true, || {
            crate::cancel::request();
        });
        crate::cancel::reset();
        assert!(crate::cancel::is_cancel(&stopped.err().expect("cancelled during setup")));
    }

    #[test]
    #[ignore = "uses FFmpeg and the process cancellation flag, run serially"]
    fn interrupted_normalize_discards_the_part_and_can_restart() {
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let src = Source::probe(&clock_base()).unwrap();
        let norm = clock_dir().join(format!("resume_{}.mp4", std::process::id()));
        let part = norm.with_extension("part.mp4");
        let run = |callback: fn(f64)| {
            super::transcode(&src, &norm, &spec(), src.duration_ms, None, HwAccel::Off, callback)
        };
        let result = run(|_| { crate::cancel::request(); });
        crate::cancel::reset();
        assert!(crate::cancel::is_cancel(&result.unwrap_err()));
        assert!(!norm.exists() && !part.exists());

        // A killed process may leave a part behind. It cannot count as a hit.
        std::fs::write(&part, b"interrupted").unwrap();
        run(|_| {}).unwrap();
        assert!(!part.exists());
        assert_eq!(super::dims(&norm).unwrap().1, spec().height as usize);
        std::fs::remove_file(norm).unwrap();
    }

    #[test]
    #[ignore = "uses real FFmpeg, run serially"]
    fn failed_device_open_recovers_the_software_picture() {
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let src = Source::probe(&clock_base()).unwrap();
        let out = clock_dir().join("fallback.part.mp4");
        let reference = clock_dir().join("reference.mp4");
        let mut calls = Vec::new();
        super::with_fallback(&[("missing_decoder", "missing_format")], |backend, _| {
            calls.push(backend);
            super::run_transcode(&src, &out, &spec(), src.duration_ms, None, backend, &mut |_| {})
        }).unwrap();
        assert_eq!(calls, [Some(("missing_decoder", "missing_format")), None]);
        super::transcode(&src, &reference, &spec(), src.duration_ms, None, HwAccel::Off, |_| {}).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(reference).unwrap());
        std::fs::remove_file(out).unwrap();
    }

    #[test]
    #[ignore = "uses real FFmpeg, run serially"]
    fn a_timing_leg_needs_real_output_frames() {
        let _lock = crate::cancel::TEST_LOCK.lock().unwrap();
        let src = Source::probe(&clock_base()).unwrap();
        let now = std::time::Instant::now();
        let end = now + super::RACE_LIMIT;
        assert!(super::measure(&src, &spec(), None, 1.0, None, now).is_none());
        assert!(super::measure(&src, &spec(), None, 1.0, None, end).is_some());
        // The last keyframe is one second from EOF, fewer than 40 frames.
        assert!(super::measure(&src, &spec(), None, 7.9, None, end).is_none());
        assert!(super::measure(&src, &spec(), None, 1.0, Some(("bogus", "bogus")), end).is_none());
    }

    /// A source ffmpeg cannot read fails with ffmpeg's own words in the error,
    /// not just its exit code -- the part the log used to be missing.
    #[test]
    #[ignore = "transcodes with the real ffmpeg; run explicitly: cargo test -- --ignored reason"]
    fn reason_a_failed_transcode_says_what_ffmpeg_said() {
        let dir = clock_dir();
        let src = dir.join("reason_garbage.mp4");
        std::fs::write(&src, vec![0x5au8; 64 * 1024]).unwrap();
        let norm = dir.join("reason_norm.mp4");
        let spec = crate::bundle::Transcode {
            height: 240,
            fps: 30.0,
            crf: 23,
            preset: "veryfast".to_string(),
        };
        let src = Source { path: src, duration_ms: 1000.0, dims: None, surface: None };
        let e = super::transcode(&src, &norm, &spec, 1000.0, None, HwAccel::Off, |_| {})
            .unwrap_err();
        let chain: Vec<String> = e.chain().map(|c| c.to_string()).collect();
        assert!(chain.len() > 1, "no reason from ffmpeg: {chain:?}");
        assert!(!format!("{e:#}").contains("exit exit"), "{e:#}");
        assert!(!norm.exists() && !norm.with_extension("part.mp4").exists());
    }

    /// THE deploy clock check: normalizing a source must not move its content
    /// by even one frame, whatever the container did with its timestamps. Each
    /// case is a source built to carry the offset named.
    #[test]
    #[ignore = "transcodes with the real ffmpeg; run explicitly: cargo test -- --ignored clock"]
    fn clock_normalize_holds_the_source_timeline() {
        let base = clock_base();
        let dir = clock_dir();
        let b = base.to_str().unwrap().to_string();

        // a container start_time: the whole timeline pushed out by 66 ms, which
        // in mp4 lands as an edit list -- the shape 004866's normalized file has
        let startts = dir.join("startts.mp4");
        ffmpeg_ok(&["-i", &b, "-c", "copy", "-output_ts_offset", "0.066",
                    startts.to_str().unwrap()]);
        // video muxed 100 ms BEHIND its audio: the container starts at the
        // audio, so the video stream's own first frame is not at zero
        let audio = dir.join("audiolate.mp4");
        ffmpeg_ok(&["-itsoffset", "0.1", "-i", &b,
                    "-f", "lavfi", "-i", "sine=f=440:r=48000:d=8",
                    "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac",
                    audio.to_str().unwrap()]);
        // an edit list from a copy-seek: the mp4 says "start playing 66 ms in"
        let elst = dir.join("elst.mp4");
        ffmpeg_ok(&["-ss", "0.066", "-i", &b, "-c", "copy", elst.to_str().unwrap()]);
        // genuine VFR: one frame in ten dropped with its neighbours' timestamps
        // kept, so the timeline has holes the fps filter has to fill in place
        let vfr = dir.join("vfr.mp4");
        ffmpeg_ok(&["-i", &b, "-vf", "select=not(eq(mod(n\\,10)\\,3))",
                    "-fps_mode", "passthrough",
                    "-c:v", "libx264", "-crf", "16", "-pix_fmt", "yuv420p",
                    vfr.to_str().unwrap()]);

        let spec = crate::bundle::Transcode {
            height: 480,
            fps: 30.0,
            crf: 23,
            preset: "veryfast".to_string(),
        };
        let mut bad = Vec::new();
        for (name, src) in [
            ("plain", base.clone()),
            ("start_time", startts),
            ("audio_ahead", audio),
            ("edit_list", elst),
            ("vfr", vfr),
        ] {
            let norm = dir.join(format!("{name}_norm.mp4"));
            let _ = std::fs::remove_file(&norm);
            super::transcode(&Source::probe(&src).unwrap(), &norm, &spec, 8000.0, None, HwAccel::Off, |_| {}).unwrap();
            let (a, n) = (luma_series(&src), luma_series(&norm));
            assert!(a.len() > 120 && n.len() > 120, "{name}: decoded nothing to compare");
            let (shift, r) = best_shift(&a, &n, 10);
            println!("{name}: shift {shift} frames, corr {r:.3} ({} vs {} frames)",
                     a.len(), n.len());
            assert!(r > 0.9, "{name}: no alignment peak at all (corr {r:.3})");
            // Both sides read the container's OWN timeline, so a source that
            // declares a head (video muxed late) or a trim (an edit list) comes
            // out with that many frames on both sides. Equal counts are what
            // says the normalize pass adopted the source's timeline rather than
            // inventing one -- a shift of 0 between two differently-long
            // decodes would only mean they agree where they overlap.
            assert_eq!(
                a.len(), n.len(),
                "{name}: normalize changed the frame count ({} -> {})", a.len(), n.len()
            );
            if shift != 0 {
                bad.push(format!("{name}: normalize moved the content {shift} frames \
                                  ({:.0} ms, corr {r:.3})", shift as f64 / 30.0 * 1000.0));
            }
        }
        assert!(bad.is_empty(), "the normalize pass is not clock-neutral:\n  {}", bad.join("\n  "));
    }
}
