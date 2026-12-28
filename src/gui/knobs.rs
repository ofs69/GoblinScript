//! Every styling knob, as a table: what it is called, what it reads, what
//! turning it does. The rack draws the table and the tests walk it, so a knob
//! cannot be on one and not the other.

use crate::style::{
    DepthUniformity, Dwells, FillerPattern, FillerPreset, Params, Stillness, Style, CUT_EASE,
};

/// What `normal` resolves to is the model's own, not a constant.
#[derive(Clone, Copy)]
pub struct House {
    pub dwell_ramp: f64,
    pub still_eps: f64,
    pub seed: u64,
}

pub enum Kind {
    /// One of a few names.
    Pick {
        opts: &'static [&'static str],
        get: fn(&Params) -> &'static str,
        set: fn(&mut Params, &str),
    },
    /// A number on a bar.
    Num {
        lo: f64,
        hi: f64,
        step: f64,
        decimals: usize,
        get: fn(&Params, &House) -> f64,
        set: fn(&mut Params, f64),
        /// Back to the preset's own, or to the house default.
        clear: fn(&mut Params),
        /// The number differs from what the preset beside it says.
        own: fn(&Params) -> bool,
    },
}

impl Kind {
    /// Put a number on `v`. One that comes back to what it is by itself is
    /// nobody's own again, though the preset may lie off the control's grid.
    pub fn turn(&self, p: &mut Params, v: f64, h: &House) {
        let Kind::Num { lo, hi, step, get, set, clear, .. } = self else { return };
        set(p, v);
        let mut by_itself = *p;
        clear(&mut by_itself);
        let off = (get(&by_itself, h) - get(p, h)).abs();
        if off < 1e-9 || (off < step / 2.0 && v != *lo && v != *hi) {
            *p = by_itself;
        }
    }
}

pub struct Knob {
    /// `bench.knob.<name>`.
    pub name: &'static str,
    /// `bench.help.<help>.body`.
    pub help: &'static str,
    pub kind: Kind,
    /// Whether it does anything at these settings; one that does not is dim.
    pub live: fn(&Params) -> bool,
}

/// One thing about a script, by its first control. The others say it finer and
/// are kept in its drawer.
pub struct Group {
    pub knobs: &'static [Knob],
}

fn always(_: &Params) -> bool {
    true
}
fn composed(p: &Params) -> bool {
    p.style == Style::Composed
}
fn filling(p: &Params) -> bool {
    p.filler_gap_s > 0.0
}

/// Which filler preset these numbers are, or `custom`.
fn filler_name(p: &Params) -> &'static str {
    if p.filler_gap_s <= 0.0 {
        return "off";
    }
    for (name, preset) in
        [("subtle", FillerPreset::Subtle), ("steady", FillerPreset::Steady), ("bursts", FillerPreset::Bursts)]
    {
        if preset.base() == Some((p.filler_gap_s, p.filler_rate, p.filler_amp, p.filler_pattern)) {
            return name;
        }
    }
    "custom"
}

type Filler = (f64, f64, f64, FillerPattern);

/// The filler preset these numbers were made from: the one that has the most of
/// them. A filler that is off has none.
fn filler_base(p: &Params) -> Filler {
    if !filling(p) {
        return (D.filler_gap_s, D.filler_rate, D.filler_amp, D.filler_pattern);
    }
    let strange = |b: &Filler| {
        [b.0 != p.filler_gap_s, b.1 != p.filler_rate, b.2 != p.filler_amp, b.3 != p.filler_pattern].into_iter().filter(|x| *x).count()
    };
    let all = [FillerPreset::Steady, FillerPreset::Subtle, FillerPreset::Bursts];
    all.into_iter().filter_map(FillerPreset::base).min_by_key(strange).unwrap_or((D.filler_gap_s, D.filler_rate, D.filler_amp, D.filler_pattern))
}

/// The filler's pattern is another than its preset's.
pub fn pattern_own(p: &Params) -> bool {
    p.filler_pattern != filler_base(p).3
}

const D: Params = Params::HOUSE;

/// A number that a filler preset sets.
macro_rules! filler {
    ($name:literal, $help:literal, $live:expr, $lo:expr, $hi:expr, $step:expr, $f:ident, $n:tt) => {
        Knob {
            name: $name,
            help: $help,
            live: $live,
            kind: Kind::Num {
                lo: $lo,
                hi: $hi,
                step: $step,
                decimals: 0,
                get: |p, _| p.$f,
                set: |p, v| p.$f = v,
                clear: |p| p.$f = filler_base(p).$n,
                own: |p| p.$f != filler_base(p).$n,
            },
        }
    };
}

macro_rules! num {
    ($name:literal, $help:literal, $live:expr, $lo:expr, $hi:expr, $step:expr, $dec:expr, $f:ident) => {
        Knob {
            name: $name,
            help: $help,
            live: $live,
            kind: Kind::Num {
                lo: $lo,
                hi: $hi,
                step: $step,
                decimals: $dec,
                get: |p, _| p.$f,
                set: |p, v| p.$f = v,
                clear: |p| p.$f = D.$f,
                own: |p| p.$f != D.$f,
            },
        }
    };
}

/// Every control the script has, each under the one it refines.
pub const GROUPS: &[Group] = &[
    Group {
        knobs: &[
            num!("intensity", "intensity", always, 0.5, 2.0, 0.1, 2, intensity),
            num!("maxspeed", "mspeed", always, 0.0, 1000.0, 10.0, 0, max_speed),
            Knob {
                name: "rangelo",
                help: "range",
                live: always,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 95.0,
                    step: 1.0,
                    decimals: 0,
                    get: |p, _| p.range.0,
                    set: |p, v| p.range.0 = v.min(p.range.1 - 5.0).max(0.0),
                    clear: |p| p.range.0 = 0.0,
                    own: |p| p.range.0 != 0.0,
                },
            },
            Knob {
                name: "rangehi",
                help: "range",
                live: always,
                kind: Kind::Num {
                    lo: 5.0,
                    hi: 100.0,
                    step: 1.0,
                    decimals: 0,
                    get: |p, _| p.range.1,
                    set: |p, v| p.range.1 = v.max(p.range.0 + 5.0).min(100.0),
                    clear: |p| p.range.1 = 100.0,
                    own: |p| p.range.1 != 100.0,
                },
            },
            Knob {
                name: "envseed",
                help: "envSeed",
                live: always,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 99.0,
                    step: 1.0,
                    decimals: 0,
                    get: |p, h| if p.env_seed == u64::MAX { h.seed as f64 } else { p.env_seed as f64 },
                    set: |p, v| p.env_seed = v as u64,
                    clear: |p| p.env_seed = u64::MAX,
                    own: |p| p.env_seed != u64::MAX,
                },
            },
        ],
    },
    Group {
        knobs: &[
            Knob {
                name: "depth",
                help: "depth",
                live: always,
                kind: Kind::Pick {
                    opts: &["off", "subtle", "even", "locked"],
                    get: |p| p.depth.label(),
                    set: |p, s| {
                        p.depth = DepthUniformity::from_label(s).unwrap_or_default();
                        (p.depth_dose, p.depth_window) = (None, None);
                    },
                },
            },
            Knob {
                name: "depthdose",
                help: "depthKnob",
                live: |p| p.depth != DepthUniformity::Off,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 1.0,
                    step: 0.05,
                    decimals: 2,
                    get: |p, _| p.depth_params().map_or(0.0, |d| d.dose),
                    set: |p, v| p.depth_dose = Some(v),
                    clear: |p| p.depth_dose = None,
                    own: |p| p.depth_dose.is_some(),
                },
            },
            Knob {
                name: "depthwindow",
                help: "depthKnob",
                live: |p| p.depth != DepthUniformity::Off,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 60.0,
                    step: 1.0,
                    decimals: 0,
                    get: |p, _| p.depth_params().map_or(0.0, |d| d.window_s),
                    set: |p, v| p.depth_window = Some(v),
                    clear: |p| p.depth_window = None,
                    own: |p| p.depth_window.is_some(),
                },
            },
        ],
    },
    Group {
        knobs: &[
            Knob {
                name: "stillness",
                help: "stillness",
                live: composed,
                kind: Kind::Pick {
                    opts: &["low", "normal", "high"],
                    get: |p| p.stillness.label(),
                    set: |p, s| {
                        p.stillness = Stillness::from_label(s).unwrap_or(Stillness::Normal);
                        p.still_eps = None;
                    },
                },
            },
            Knob {
                name: "stillfloor",
                help: "stillNum",
                live: always,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 60.0,
                    step: 1.0,
                    decimals: 1,
                    get: |p, h| p.still_eps.unwrap_or_else(|| p.stillness.still_eps(h.still_eps)),
                    set: |p, v| p.still_eps = Some(v),
                    clear: |p| p.still_eps = None,
                    own: |p| p.still_eps.is_some(),
                },
            },
            Knob {
                name: "dwells",
                help: "dwells",
                live: composed,
                kind: Kind::Pick {
                    opts: &["cautious", "normal", "eager"],
                    get: |p| p.dwells.label(),
                    set: |p, s| {
                        p.dwells = Dwells::from_label(s).unwrap_or(Dwells::Normal);
                        p.dwell_ramp = None;
                    },
                },
            },
            Knob {
                name: "dwellconf",
                help: "dwellsNum",
                live: composed,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 1.0,
                    step: 0.05,
                    decimals: 2,
                    get: |p, h| p.dwell_ramp.unwrap_or_else(|| p.dwells.ramp_start((h.dwell_ramp, 1.0))),
                    set: |p, v| p.dwell_ramp = Some(v),
                    clear: |p| p.dwell_ramp = None,
                    own: |p| p.dwell_ramp.is_some(),
                },
            },
            Knob {
                name: "style",
                help: "style",
                live: always,
                kind: Kind::Pick {
                    opts: &["composed", "level"],
                    get: |p| p.style.label(),
                    set: |p, s| p.style = Style::from_label(s).unwrap_or_default(),
                },
            },
        ],
    },
    Group {
        knobs: &[
            Knob {
                name: "cutsmooth",
                help: "cutSmooth",
                live: always,
                kind: Kind::Pick {
                    opts: &["on", "off"],
                    get: |p| if p.cut_ease > 0.0 { "on" } else { "off" },
                    set: |p, s| p.cut_ease = if s == "on" { CUT_EASE } else { 0.0 },
                },
            },
            // off is the switch above it
            num!("cutease", "cutEase", |p| p.cut_ease > 0.0, 10.0, 600.0, 10.0, 0, cut_ease),
        ],
    },
    Group {
        knobs: &[
            Knob {
                name: "filler",
                help: "fillerSel",
                live: always,
                kind: Kind::Pick {
                    opts: &["off", "subtle", "steady", "bursts"],
                    get: filler_name,
                    set: |p, s| match s {
                        "subtle" => FillerPreset::Subtle.apply(p),
                        "steady" => FillerPreset::Steady.apply(p),
                        "bursts" => FillerPreset::Bursts.apply(p),
                        _ => p.filler_gap_s = 0.0,
                    },
                },
            },
            filler!("gap", "fillGap", always, 0.0, 60.0, 1.0, filler_gap_s, 0),
            filler!("rate", "fillKnob", filling, 1.0, 300.0, 5.0, filler_rate, 1),
            filler!("amp", "fillKnob", filling, 1.0, 50.0, 1.0, filler_amp, 2),
            num!("modelw", "fillModelW", filling, 0.0, 1.0, 0.05, 2, filler_model_w),
            num!("keepfor", "fillReal", filling, 0.0, 10.0, 0.5, 1, filler_min_real_s),
            num!("keepspeed", "fillReal", filling, 0.0, 200.0, 5.0, 0, filler_real_v),
            num!("garbage", "fillBridge", filling, 0.0, 30.0, 0.5, 1, filler_max_bridge_s),
            num!("seamfade", "fillRamp", filling, 0.0, 5.0, 0.1, 1, filler_ramp_s),
            num!("sway", "fillSway", filling, 0.0, 1.0, 0.05, 2, filler_sway),
            num!("swayperiod", "fillSway", filling, 1.0, 60.0, 1.0, 0, filler_sway_s),
            Knob {
                name: "pattern",
                help: "fillPattern",
                live: filling,
                kind: Kind::Pick {
                    opts: &["steady", "burst"],
                    get: |p| p.filler_pattern.label(),
                    set: |p, s| {
                        p.filler_pattern = FillerPattern::from_label(s).unwrap_or(FillerPattern::Steady)
                    },
                },
            },
            Knob {
                name: "burst",
                help: "fillBurst",
                live: |p| filling(p) && p.filler_pattern == FillerPattern::Burst,
                kind: Kind::Num {
                    lo: 1.0,
                    hi: 32.0,
                    step: 1.0,
                    decimals: 0,
                    get: |p, _| p.filler_burst as f64,
                    set: |p, v| p.filler_burst = v.max(1.0) as usize,
                    clear: |p| p.filler_burst = D.filler_burst,
                    own: |p| p.filler_burst != D.filler_burst,
                },
            },
            Knob {
                name: "rest",
                help: "fillBurst",
                live: |p| filling(p) && p.filler_pattern == FillerPattern::Burst,
                kind: Kind::Num {
                    lo: 0.0,
                    hi: 20.0,
                    step: 0.5,
                    decimals: 1,
                    get: |p, _| p.filler_rest_s,
                    set: |p, v| p.filler_rest_s = v,
                    clear: |p| p.filler_rest_s = D.filler_rest_s,
                    own: |p| p.filler_rest_s != D.filler_rest_s,
                },
            },
        ],
    },
];

/// A value on the knob's own grid and inside its ends.
pub fn snap(v: f64, lo: f64, hi: f64, step: f64) -> f64 {
    let v = (v / step).round() * step;
    // off the binary dust a step of 0.1 leaves behind
    ((v * 1e6).round() / 1e6).clamp(lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: House = House { dwell_ramp: 0.65, still_eps: 9.0, seed: 3 };

    /// Turning any knob anywhere has to make a style the command line and the
    /// API would both take: the bench writes with it directly.
    #[test]
    fn no_knob_can_make_a_style_nothing_else_accepts() {
        for g in GROUPS {
            for k in g.knobs {
                let mut tries: Vec<Params> = Vec::new();
                match &k.kind {
                    Kind::Pick { opts, get, set } => {
                        for o in *opts {
                            let mut p = Params::default();
                            set(&mut p, o);
                            assert_eq!(get(&p), *o, "{}", k.name);
                            tries.push(p);
                        }
                    }
                    Kind::Num { lo, hi, step, get, set, clear, own, .. } => {
                        for v in [*lo, *hi, snap((lo + hi) / 2.0, *lo, *hi, *step)] {
                            let mut p = Params::default();
                            FillerPreset::Bursts.apply(&mut p);
                            p.depth = DepthUniformity::Even;
                            set(&mut p, v);
                            assert!((get(&p, &H) - v).abs() < 1e-9, "{} at {v}", k.name);
                            tries.push(p);
                            clear(&mut p);
                            assert!(k.name == "gap" || k.name == "rate" || k.name == "amp" || !own(&p), "{}", k.name);
                        }
                    }
                }
                for p in tries {
                    let j = crate::wire::params_json(&p).to_string();
                    let back = crate::wire::params_from_json(&j, &Params::default());
                    assert_eq!(back.expect(k.name), p, "{}", k.name);
                }
            }
        }
    }

    /// A preset sets several numbers, and none of them is a person's change.
    #[test]
    fn a_preset_changes_nothing_but_itself() {
        let own = |p: &Params| -> Vec<&str> {
            let all = GROUPS.iter().flat_map(|g| g.knobs).filter(|k| (k.live)(p));
            all.filter(|k| match &k.kind {
                Kind::Num { own, .. } => own(p),
                _ => k.name == "pattern" && pattern_own(p),
            }).map(|k| k.name).collect()
        };
        let mut p = Params::default();
        assert!(own(&p).is_empty());
        for f in [FillerPreset::Subtle, FillerPreset::Steady, FillerPreset::Bursts] {
            f.apply(&mut p);
            assert!(own(&p).is_empty(), "{:?}", own(&p));
        }
        // one number of it changed is that one, and it goes back to the preset
        let find = |n: &str| GROUPS.iter().flat_map(|g| g.knobs).find(|k| k.name == n).unwrap();
        find("rate").kind.turn(&mut p, 120.0, &H);
        assert_eq!(own(&p), ["rate"]);
        find("rate").kind.turn(&mut p, 50.0, &H);
        assert!(own(&p).is_empty());
        // and smoothing that is off says so once
        p.cut_ease = 0.0;
        assert!(own(&p).is_empty());
    }

    /// One notch on and one back is where it started.
    #[test]
    fn a_number_that_came_back_is_not_changed() {
        let h = House { dwell_ramp: 0.62, still_eps: 9.4, seed: 3 };
        for k in GROUPS.iter().flat_map(|g| g.knobs) {
            let Kind::Num { lo, hi, step, get, own, .. } = &k.kind else { continue };
            let mut p = Params { depth: DepthUniformity::Even, ..Params::default() };
            FillerPreset::Bursts.apply(&mut p);
            let was = get(&p, &h);
            for d in [*step, -*step] {
                if (*lo..=*hi).contains(&(was + d)) {
                    let mut p = p;
                    let there = snap(was + d, *lo, *hi, *step);
                    k.kind.turn(&mut p, there, &h);
                    assert!(own(&p), "{}", k.name);
                    k.kind.turn(&mut p, snap(there - d, *lo, *hi, *step), &h);
                    assert!(!own(&p) || was + d == *lo || was + d == *hi, "{} {d}", k.name);
                }
            }
        }
    }

    #[test]
    fn every_knob_has_its_words() {
        for g in GROUPS {
            for k in g.knobs {
                for key in [format!("bench.knob.{}", k.name), format!("bench.help.{}.body", k.help)] {
                    assert!(crate::lang::try_t(&key).is_some(), "{key}");
                }
                if let Kind::Pick { opts, .. } = &k.kind {
                    for o in *opts {
                        assert!(crate::lang::try_t(&format!("bench.preset.{o}")).is_some(), "{o}");
                    }
                }
            }
        }
    }
}
