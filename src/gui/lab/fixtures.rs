//! Test-owned clocks, clipboard, workers and synthetic content. No model or media dependency.
use super::*;
use crate::style::Action;
use std::cell::{Cell, RefCell};
use std::ops::{Add, Sub};
use std::sync::atomic::AtomicU64;

static TICK: AtomicU64 = AtomicU64::new(86400000);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Instant(Duration);
impl Instant {
    #[cfg(test)]
    pub fn checked_sub(self, d: Duration) -> Option<Self> {
        self.0.checked_sub(d).map(Self)
    }
    pub fn now() -> Self {
        Self(Duration::from_millis(TICK.load(Ordering::Relaxed)))
    }
    pub fn elapsed(self) -> Duration {
        Self::now() - self
    }
    pub fn saturating_duration_since(self, other: Self) -> Duration {
        self - other
    }
}
impl Add<Duration> for Instant {
    type Output = Self;
    fn add(self, d: Duration) -> Self {
        Self(self.0 + d)
    }
}
impl Sub<Duration> for Instant {
    type Output = Self;
    fn sub(self, d: Duration) -> Self {
        Self(self.0.saturating_sub(d))
    }
}
impl Sub for Instant {
    type Output = Duration;
    fn sub(self, o: Self) -> Duration {
        self.0.saturating_sub(o.0)
    }
}

thread_local! {
    static FOCUS:RefCell<Vec<gpui::WeakFocusHandle>> = const { RefCell::new(Vec::new()) };
    static CLIP:RefCell<Option<String>> = const { RefCell::new(None) };
    static CALLS:RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static FIXTURE:RefCell<String> = const { RefCell::new(String::new()) };
    static TIMER:Cell<u64> = const { Cell::new(0) };
}
pub fn focus(w: &Window, cx: &App) -> Option<usize> {
    let f = w.focused(cx)?.downgrade();
    Some(FOCUS.with_borrow_mut(|fs| {
        if let Some(i) = fs.iter().position(|v| *v == f) {
            i
        } else {
            fs.push(f);
            fs.len() - 1
        }
    }))
}
pub fn advance(ms: u64) {
    TIMER.set(TIMER.get() + ms);
    TICK.fetch_add(ms, Ordering::Relaxed);
}
pub fn ms() -> u64 {
    TIMER.get()
}
pub fn clipboard() -> Option<String> {
    CLIP.with_borrow(Clone::clone)
}
pub fn paste(_: &App) -> Option<gpui::ClipboardItem> {
    clipboard().map(gpui::ClipboardItem::new_string)
}
pub fn copy(_: &mut App, item: gpui::ClipboardItem) {
    CLIP.replace(item.text());
    stub("copy");
}
pub fn calls() -> Vec<String> {
    CALLS.with_borrow(Clone::clone)
}
pub fn stub(name: &str) {
    CALLS.with_borrow_mut(|c| c.push(name.to_string()));
}
pub fn external(_: &App, _: &Path, reveal: bool) {
    stub(if reveal { "reveal" } else { "open" });
}
pub fn has(s: &str) -> bool {
    FIXTURE.with_borrow(|f| f.split('.').any(|v| v == s))
}
pub async fn picker(script: bool) -> Result<Result<Option<Vec<PathBuf>>>> {
    stub("picker");
    Ok(Ok((!has("cancel")).then(|| {
        vec![if script {
            work().join("compare.funscript")
        } else {
            library().join("sample-01.mp4")
        }]
    })))
}
pub fn library() -> PathBuf {
    PathBuf::from("Demo").join("Shelf")
}
pub fn gather(paths: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    stub("gather");
    paths
        .iter()
        .flat_map(|p| {
            if p == &library() {
                return (0..5)
                    .map(|i| (p.join(format!("sample-{i:02}.mp4")), i == 2))
                    .collect();
            }
            if p.parent() == Some(&library()) && crate::is_video(p) {
                vec![(p.clone(), false)]
            } else {
                Vec::new()
            }
        })
        .collect()
}
pub fn actions(variant: bool) -> Vec<Action> {
    (0..=48)
        .map(|k| Action {
            at: k * 250,
            pos: if k % 2 == 0 {
                25
            } else if variant && (k / 8) % 2 == 0 {
                50
            } else {
                75
            },
        })
        .collect()
}
pub fn pixels(w: usize, h: usize, i: usize) -> Vec<u8> {
    // Moving target, rulers and a contrasting border expose trims and stale video.
    let mut px = vec![0; 4 * w * h];
    let x0 = (i * 3 + w / 3) % w;
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) * 4;
            let col = if x.abs_diff(x0).pow(2) + y.abs_diff(h / 2).pow(2) < (h / 7).pow(2) {
                [42, 182, 251, 255]
            } else if x % (w / 8).max(1) == 0 || y % (h / 6).max(1) == 0 || x + 1 == w || y + 1 == h
            {
                [165, 156, 85, 255]
            } else {
                [
                    90 + (x * 80 / w) as u8,
                    49 + (y * 118 / h) as u8,
                    20 + (x * 35 / w) as u8,
                    255,
                ]
            };
            px[at..at + 4].copy_from_slice(&col);
        }
    }
    px
}
// The D3D11 renderer allocates a separate texture for images wider than 512.
// This keeps the test ruler independent of neighboring tiles in a shared atlas.
pub const REEL_SIZE: (usize, usize) = (640, 360);
pub fn dims(p: &Path) -> Result<(usize, usize)> {
    ensure!(
        p.file_stem() != Some("missing".as_ref()),
        "Synthetic source unavailable"
    );
    Ok(REEL_SIZE)
}
// Model a 512 × 256 stereo calibration source at 25 fps. A layout change
// exposes the left half, top half or whole image, just like the decoder crop.
pub fn eye(layout: &str, ms: f64) -> vr::Eye {
    let i = (ms / 40.) as usize;
    let left = pixels(256, 256, i);
    if layout == "sbs" {
        return vr::Eye {
            w: 256,
            h: 256,
            px: left,
        };
    }
    let right = pixels(256, 256, i + 8);
    let h = if layout == "tb" { 128 } else { 256 };
    let mut px = Vec::with_capacity(512 * h * 4);
    for (a, b) in left
        .chunks_exact(1024)
        .zip(right.chunks_exact(1024))
        .take(h)
    {
        px.extend_from_slice(a);
        px.extend_from_slice(b);
    }
    vr::Eye { w: 512, h, px }
}
pub fn clip(i: usize) -> vr::Clip {
    vr::Clip {
        name: format!("Panorama {i}"),
        src: work().join("eye.mp4"),
        sidecar: work().join(format!("aim-{i}.json")),
        cfg: vr::Config::default(),
        dur_ms: 12000.,
        src_w: 512,
        src_h: 256,
    }
}
pub fn crop(i: usize) -> cropedit::Ask {
    let dir = work().join(format!("crop-{i}"));
    fs::create_dir_all(&dir).unwrap();
    let mut segs = vec![
        (0, (0.2, 0.2, 0.72, 0.72)),
        (120, (0.1, 0.15, 0.8, 0.7)),
        (240, (0.3, 0.1, 0.7, 0.7)),
    ];
    if has("full") {
        segs[0].1 = crate::autocrop::IDENTITY;
    }
    if has("single") {
        segs.truncate(1);
    }
    let mut shots = crate::autocrop::Shots::default();
    if has("locked") {
        shots.active = vec![0,120,240];
        shots.automatic = shots.active.clone();
        shots.locked = vec![120];
    }
    if has("hundreds") {
        shots.active = (0..360).collect();
        shots.automatic = shots.active.clone();
    }
    cropedit::Ask {
        name: format!("Calibration {i}"),
        video: dir.join(if has("missing") {
            "missing.mp4"
        } else {
            "grid.mp4"
        }),
        plan: crate::autocrop::Plan {
            shots,
            auto: segs.clone(),
            segs,
            manual: false,
            grid: 24,
            escape_share: 0.,
            placed: 3,
        },
        dur_ms: 12000.,
        fps: 30.,
        dir,
        gamma: 1.,
    }
}
pub fn reset(fixture: &str, lang: &str, zoom: Option<f32>) -> Result<()> {
    FOCUS.with_borrow_mut(Vec::clear);
    TIMER.set(0);
    TICK.store(86400000, Ordering::Relaxed);
    FIXTURE.replace(fixture.to_string());
    CLIP.replace(if has("multi") {
        Some("  red\r\nblue  ".into())
    } else if has("several") {
        Some("https://example.invalid/1\r\nhttps://example.invalid/2\n\n https://example.invalid/3\n".into())
    } else if has("url") {
        Some("https://example.invalid/lab".into())
    } else if has("text") {
        Some("sample-02".into())
    } else {
        None
    });
    CALLS.with_borrow_mut(|c| c.clear());
    stage::lab_reset();
    demo::lab_reset();
    crate::viz::clear();
    if has("reading") {
        // two places the model looks at, one more than the other
        let near = |i: usize, x: f32, y: f32| (-((i % 24) as f32 - x).hypot((i / 24) as f32 - y).powi(2) / 12.0).exp();
        let row: Vec<i8> = (0..576).map(|i| ((near(i, 9.0, 12.0) + 0.6 * near(i, 17.0, 8.0)) * 110.0) as i8).collect();
        crate::viz::publish_heat(&row, 1, 24);
    }
    cancel::reset();
    ensure!(crate::lang::set(lang), "Missing catalog {lang}");
    player::cover(has("covered"));
    sound::set_music(false);
    sound::set_muted(false);
    sound::set_volume(sound::Volume::Normal);
    let s = Settings {
        lang: Some(lang.into()),
        zoom,
        covered: has("covered"),
        music: has("musical"),
        opening: has("splash"),
        points: has("points"),
        last_dir: Some(library().display().to_string()),
        drawers: if has("fine") {
            knobs::GROUPS
                .iter()
                .map(|g| g.knobs[0].name.into())
                .collect()
        } else {
            vec![]
        },
        ..Default::default()
    };
    s.save();
    ensure!(
        Settings::load().lang == s.lang,
        "Isolated preferences did not round-trip"
    );
    fs::write(work().join("synthetic.log"), "Simulated failure")?;
    fs::write(work().join("invalid.funscript"), "{bad")?;
    fs::write(
        work().join("compare.funscript"),
        serde_json::to_vec(&serde_json::json!({"actions":actions(true)}))?,
    )?;
    Ok(())
}
