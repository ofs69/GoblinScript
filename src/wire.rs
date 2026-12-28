//! The style knobs as JSON: what the API says and hears about a style
//! (`serve.rs`), with the same bounds the command line holds.

use anyhow::{Context, Result};
use tiny_http::{Header, Response};

use crate::style;

/// The manifest's "normal" values for the two preset axes: every other preset
/// is a fixed constant, but what `normal` resolves to is the manifest's own.
#[derive(Clone, Copy)]
pub struct Presets {
    /// The manifest's own ramp start -- what `normal` resolves to.
    pub dwell_ramp: f64,
    pub still_eps: f64,
}

/// The style knobs of one draft.
/// `dwell_ramp` and `still_eps` are the raw EXPERT overrides -- `null` when the
/// draft is on a preset (a client then reads the preset's number from
/// `presets`), a number when it has been dialled in by hand. Each stands on the
/// same axis as the preset it replaces, so the box and the dropdown beside it
/// are two ways of setting one thing.
///
/// `env_seed` follows the same `null` rule for the same reason, and one more:
/// its "whatever the bundle says" sentinel is `u64::MAX`, which many
/// JSON readers cannot hold -- their numbers are doubles, so the sentinel would come
/// back rounded UP past `u64::MAX` and every knob the client posts after that
/// would be rejected. `null` is what a client already means by it, and what
/// the inbound `Option<u64>` already reads.
pub(crate) fn params_json(p: &style::Params) -> serde_json::Value {
    serde_json::json!({
        "style": p.style.label(),
        "dwells": p.dwells.label(),
        "stillness": p.stillness.label(),
        "intensity": p.intensity,
        "env_seed": (p.env_seed != u64::MAX).then_some(p.env_seed),
        "range": [p.range.0, p.range.1],
        "max_speed": p.max_speed,
        "cut_ease": p.cut_ease,
        "dwell_ramp": p.dwell_ramp,
        "still_eps": p.still_eps,
        // depth uniformity: the preset label plus its raw EXPERT overrides
        // (`null` on a preset, a number when dialled in)
        "depth": p.depth.label(),
        "depth_dose": p.depth_dose,
        "depth_window": p.depth_window,
        "filler_gap_s": p.filler_gap_s,
        "filler_min_real_s": p.filler_min_real_s,
        "filler_real_v": p.filler_real_v,
        "filler_model_w": p.filler_model_w,
        "filler_rate": p.filler_rate,
        "filler_amp": p.filler_amp,
        "filler_ramp_s": p.filler_ramp_s,
        "filler_max_bridge_s": p.filler_max_bridge_s,
        "filler_sway": p.filler_sway,
        "filler_sway_s": p.filler_sway_s,
        "filler_pattern": p.filler_pattern.label(),
        "filler_burst": p.filler_burst,
        "filler_rest_s": p.filler_rest_s,
    })
}

/// Each preset's resolved number, so a client can label its menus
/// (`normal (0.65)`) and seed the expert inputs. Only "normal" is the
/// manifest's; the rest are the fixed constants the enums carry.
pub(crate) fn presets_json(presets: Presets) -> serde_json::Value {
    use style::{DepthUniformity, Dwells, Stillness};
    let depth = |d: DepthUniformity| {
        let p = d.base().expect("non-off depth preset");
        serde_json::json!({ "depth_dose": p.dose, "depth_window": p.window_s })
    };
    serde_json::json!({
        "dwells": {
            "cautious": Dwells::Cautious.ramp_start((presets.dwell_ramp, 1.0)),
            "normal": Dwells::Normal.ramp_start((presets.dwell_ramp, 1.0)),
            "eager": Dwells::Eager.ramp_start((presets.dwell_ramp, 1.0)),
        },
        "stillness": {
            "low": Stillness::Low.still_eps(presets.still_eps),
            "normal": Stillness::Normal.still_eps(presets.still_eps),
            "high": Stillness::High.still_eps(presets.still_eps),
        },
        // every depth preset is fixed constants (none manifest-tuned), so all
        // three resolve here for a client to seed its expert inputs from
        "depth": {
            "subtle": depth(DepthUniformity::Subtle),
            "even": depth(DepthUniformity::Even),
            "locked": depth(DepthUniformity::Locked),
        },
        // filler preset bundles (style.rs is the one source), so a client
        // seeds gap/rate/amp/pattern when a preset is picked
        "filler": {
            "subtle": filler_preset(style::FillerPreset::Subtle),
            "steady": filler_preset(style::FillerPreset::Steady),
            "bursts": filler_preset(style::FillerPreset::Bursts),
        },
    })
}

fn filler_preset(p: style::FillerPreset) -> serde_json::Value {
    let (gap, rate, amp, pat) = p.base().expect("non-off filler preset");
    serde_json::json!({
        "filler_gap_s": gap, "filler_rate": rate, "filler_amp": amp,
        "filler_pattern": pat.label(),
    })
}

/// A params message -> a validated `Params`, same bounds as the CLI. Every
/// field is optional and falls back to `base`: a client sends the knobs it
/// moved. Unknown fields are
/// ignored, so the message may carry more than params.
pub(crate) fn params_from_json(body: &str, base: &style::Params) -> Result<style::Params> {
    #[derive(serde::Deserialize)]
    struct Msg {
        #[serde(default)]
        style: Option<String>,
        #[serde(default)]
        dwells: Option<String>,
        #[serde(default)]
        stillness: Option<String>,
        #[serde(default)]
        intensity: Option<f64>,
        // absent keeps the base; `null` is the bundle's own seed
        #[serde(default, deserialize_with = "nullable")]
        env_seed: Option<Option<u64>>,
        #[serde(default)]
        range: Option<[f64; 2]>,
        #[serde(default)]
        max_speed: Option<f64>,
        #[serde(default)]
        cut_ease: Option<f64>,
        // absent keeps the base; `null` puts the clip back on its preset; a
        // number is the expert override
        #[serde(default, deserialize_with = "nullable")]
        dwell_ramp: Option<Option<f64>>,
        #[serde(default, deserialize_with = "nullable")]
        still_eps: Option<Option<f64>>,
        // depth uniformity; dose/window are overrides on the preset, with the
        // same absent/null/number reading as the expert knobs above
        #[serde(default)]
        depth: Option<String>,
        #[serde(default, deserialize_with = "nullable")]
        depth_dose: Option<Option<f64>>,
        #[serde(default, deserialize_with = "nullable")]
        depth_window: Option<Option<f64>>,
        // background filler rhythm (absent = off)
        #[serde(default)]
        filler_gap_s: Option<f64>,
        #[serde(default)]
        filler_min_real_s: Option<f64>,
        #[serde(default)]
        filler_real_v: Option<f64>,
        #[serde(default)]
        filler_model_w: Option<f64>,
        #[serde(default)]
        filler_rate: Option<f64>,
        #[serde(default)]
        filler_amp: Option<f64>,
        #[serde(default)]
        filler_ramp_s: Option<f64>,
        #[serde(default)]
        filler_max_bridge_s: Option<f64>,
        #[serde(default)]
        filler_sway: Option<f64>,
        #[serde(default)]
        filler_sway_s: Option<f64>,
        #[serde(default)]
        filler_pattern: Option<String>,
        #[serde(default)]
        filler_burst: Option<usize>,
        #[serde(default)]
        filler_rest_s: Option<f64>,
    }
    let m: Msg = serde_json::from_str(body).context("bad params payload")?;
    let sty = match m.style.as_deref() {
        None => base.style,
        Some(s) => style::Style::from_label(s)
            .with_context(|| format!("bad style {s:?}"))?,
    };
    let dwells = match m.dwells.as_deref() {
        None => base.dwells,
        Some(s) => style::Dwells::from_label(s).with_context(|| format!("bad dwells {s:?}"))?,
    };
    let stillness = match m.stillness.as_deref() {
        None => base.stillness,
        Some(s) => {
            style::Stillness::from_label(s).with_context(|| format!("bad stillness {s:?}"))?
        }
    };
    let intensity = m.intensity.unwrap_or(base.intensity);
    if !(0.5..=2.0).contains(&intensity) {
        anyhow::bail!("intensity {intensity} is out of range (0.5..2.0)");
    }
    let (lo, hi) = m.range.map(|r| (r[0], r[1])).unwrap_or(base.range);
    if !(0.0..=100.0).contains(&lo) || !(0.0..=100.0).contains(&hi) || lo >= hi {
        anyhow::bail!("need 0 <= LO < HI <= 100, got {lo}-{hi}");
    }
    let max_speed = m.max_speed.unwrap_or(base.max_speed);
    if max_speed < 0.0 {
        anyhow::bail!("max_speed must be >= 0");
    }
    let cut_ease = m.cut_ease.unwrap_or(base.cut_ease);
    if cut_ease < 0.0 {
        anyhow::bail!("cut_ease must be >= 0");
    }
    let dwell_ramp = m.dwell_ramp.unwrap_or(base.dwell_ramp);
    if let Some(pk) = dwell_ramp {
        if !(0.0..=1.0).contains(&pk) {
            anyhow::bail!("dwell_ramp {pk} is out of range (0.0..1.0)");
        }
    }
    let still_eps = m.still_eps.unwrap_or(base.still_eps);
    if let Some(se) = still_eps {
        if !(0.0..=60.0).contains(&se) {
            anyhow::bail!("still_eps {se} is out of range (0.0..60.0)");
        }
    }
    let depth = match m.depth.as_deref() {
        None => base.depth,
        Some(s) => style::DepthUniformity::from_label(s)
            .with_context(|| format!("bad depth {s:?}"))?,
    };
    let depth_dose = m.depth_dose.unwrap_or(base.depth_dose);
    if let Some(v) = depth_dose {
        if !(0.0..=1.0).contains(&v) {
            anyhow::bail!("depth_dose {v} is out of range (0.0..1.0)");
        }
    }
    let depth_window = m.depth_window.unwrap_or(base.depth_window);
    if let Some(v) = depth_window {
        if !(0.0..=60.0).contains(&v) {
            anyhow::bail!("depth_window {v} is out of range (0.0..60.0 s)");
        }
    }
    let filler_gap_s = m.filler_gap_s.unwrap_or(base.filler_gap_s);
    if filler_gap_s < 0.0 {
        anyhow::bail!("filler_gap_s must be >= 0 (seconds; 0 = off)");
    }
    let filler_min_real_s = m.filler_min_real_s.unwrap_or(base.filler_min_real_s);
    let filler_real_v = m.filler_real_v.unwrap_or(base.filler_real_v);
    let filler_model_w = m.filler_model_w.unwrap_or(base.filler_model_w);
    let filler_rate = m.filler_rate.unwrap_or(base.filler_rate);
    let filler_amp = m.filler_amp.unwrap_or(base.filler_amp);
    let filler_ramp_s = m.filler_ramp_s.unwrap_or(base.filler_ramp_s);
    let filler_max_bridge_s = m.filler_max_bridge_s.unwrap_or(base.filler_max_bridge_s);
    let filler_sway = m.filler_sway.unwrap_or(base.filler_sway);
    let filler_sway_s = m.filler_sway_s.unwrap_or(base.filler_sway_s);
    let filler_pattern = match m.filler_pattern.as_deref() {
        None => base.filler_pattern,
        Some(s) => style::FillerPattern::from_label(s)
            .with_context(|| format!("bad filler_pattern {s:?}"))?,
    };
    let filler_burst = m.filler_burst.unwrap_or(base.filler_burst).max(1);
    let filler_rest_s = m.filler_rest_s.unwrap_or(base.filler_rest_s);
    if filler_gap_s > 0.0 && !(1.0..=300.0).contains(&filler_rate) {
        anyhow::bail!("filler_rate {filler_rate} is out of range (1..300)");
    }
    if filler_gap_s > 0.0 && !(1.0..=50.0).contains(&filler_amp) {
        anyhow::bail!("filler_amp {filler_amp} is out of range (1..50)");
    }
    if filler_min_real_s < 0.0
        || filler_real_v < 0.0
        || filler_ramp_s < 0.0
        || filler_max_bridge_s < 0.0
        || filler_rest_s < 0.0
    {
        anyhow::bail!("filler durations and the confidence bar must be >= 0");
    }
    if !(0.0..=1.0).contains(&filler_sway) || filler_sway_s <= 0.0 {
        anyhow::bail!("filler_sway must be 0..1 and filler_sway_s > 0");
    }
    if !(0.0..=1.0).contains(&filler_model_w) {
        anyhow::bail!("filler_model_w must be 0..1 (1 = full model influence)");
    }
    Ok(style::Params {
            style: sty,
            dwells,
            stillness,
            intensity,
            env_seed: m.env_seed.map(|s| s.unwrap_or(u64::MAX)).unwrap_or(base.env_seed),
            range: (lo, hi),
            max_speed,
            cut_ease,
            dwell_ramp,
            still_eps,
            depth,
            depth_dose,
            depth_window,
            filler_gap_s,
            filler_min_real_s,
            filler_real_v,
            filler_model_w,
            filler_rate,
            filler_amp,
            filler_ramp_s,
            filler_max_bridge_s,
            filler_sway,
            filler_sway_s,
            filler_pattern,
            filler_burst,
            filler_rest_s,
    })
}

/// Absent and `null` are two different answers -- absent keeps the base,
/// `null` clears an override -- and serde folds both into `None` unless the
/// field is nested one level deeper. This is that level.
fn nullable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(d).map(Some)
}

pub(crate) fn header(field: &str, value: &str) -> Header {
    Header::from_bytes(field.as_bytes(), value.as_bytes()).expect("static header")
}

pub(crate) fn json_response(v: &serde_json::Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_data(v.to_string().into_bytes())
        .with_header(header("Content-Type", "application/json"))
}
