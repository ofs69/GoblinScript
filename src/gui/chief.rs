//! The chief's body and how he moves it. One [`Key`] is one pose; a dance or a
//! gesture is a row of them, a tick of the music apart, and he glides from one
//! to the next so that he arrives with the beat.
//!
//! He stands on the floor at the origin with a head of size 1, looking along
//! +z. The first of two hands or feet is the one on the viewer's left.

use super::band::{add, block, rod};
use super::demo::{ball, head, inks, lerp, rgb3, turned, Face, Mood, Tri, V3};
use super::skin::paint;

/// Where a hand is, for the one on the right.
pub const UP: V3 = [1.38, 3.05, 0.45];
const OUT: V3 = [1.62, 1.55, 0.25];
pub const HIP: V3 = [0.84, 1.2, 0.45];
const DOWN: V3 = [1.0, 0.8, 0.3];
/// Behind an ear, and a little further round it.
pub const EAR: V3 = [1.1, 2.75, -0.1];
pub const EAR2: V3 = [1.3, 2.95, 0.15];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    pub hands: [V3; 2],
    /// Out to the side, up, and forward, from where a foot stands.
    pub feet: [V3; 2],
    /// Off the ground.
    pub up: f32,
    /// How deep he is in his knees.
    pub knees: f32,
    /// His weight, to the viewer's right.
    pub side: f32,
    pub nod: f32,
    /// Around himself, in turns.
    pub spin: f32,
    pub shut: f32,
    pub grin: f32,
    /// How much of a hammer is in the first hand, and how far up it points.
    pub hammer: f32,
    pub raised: f32,
    /// How much of a lantern is in the second hand, or below nothing in the first.
    pub lamp: f32,
    /// How far that has gone out.
    pub dark: f32,
    /// To one side with all of him, in radians.
    pub turn: f32,
}

const PLANTED: [V3; 2] = [[0.0; 3]; 2];
const WIDE: [V3; 2] = [[0.32, 0.0, 0.0]; 2];
pub const TUCKED: [V3; 2] = [[0.12, 0.42, 0.1]; 2];

pub const STAND: Key =
    Key { hands: [DOWN; 2], feet: PLANTED, up: 0.0, knees: 0.0, side: 0.0, nod: 0.0, spin: 0.0, shut: 0.0, grin: 0.0, hammer: 0.0, raised: 0.0, lamp: 0.0, dark: 0.0, turn: 0.0 };
/// Both hands in the air: how a dance starts and how one rides.
pub const HANDS_UP: Key = Key { hands: [UP; 2], grin: 1.0, ..STAND };
const REST: Key = Key { hands: [UP; 2], ..STAND };
const HIPS: Key = Key { hands: [HIP; 2], ..STAND };
const ARMS_OUT: Key = Key { hands: [OUT; 2], ..STAND };

// --- the dances ----------------------------------------------------------

const BOUNCE: [Key; 2] = [Key { knees: 0.5, ..REST }, Key { up: 0.45, feet: TUCKED, ..REST }];

const LEFT: Key = Key { hands: [UP, HIP], side: -0.42, ..STAND };
const RIGHT: Key = Key { hands: [HIP, UP], side: 0.42, ..STAND };
const SWAY: [Key; 4] = [LEFT, Key { knees: 0.35, ..LEFT }, RIGHT, Key { knees: 0.35, ..RIGHT }];

const WINDMILL: [Key; 4] = [
    REST,
    Key { feet: WIDE, knees: 0.3, ..ARMS_OUT },
    STAND,
    Key { feet: WIDE, knees: 0.3, ..ARMS_OUT },
];

const HEADBANG: [Key; 2] = [Key { nod: -0.2, ..REST }, Key { nod: 0.62, shut: 1.0, knees: 0.6, ..STAND }];

const PUMP: [Key; 2] = [Key { grin: 1.0, knees: 0.3, side: -0.2, ..LEFT }, Key { grin: 1.0, knees: 0.3, side: 0.2, ..RIGHT }];

const KICK: [Key; 4] = [
    Key { knees: 0.3, ..ARMS_OUT },
    Key { feet: [[0.0; 3], [0.5, 0.75, 0.6]], side: -0.2, ..ARMS_OUT },
    Key { knees: 0.3, ..ARMS_OUT },
    Key { feet: [[0.5, 0.75, 0.6], [0.0; 3]], side: 0.2, ..ARMS_OUT },
];

const SPIN: [Key; 4] = [
    REST,
    Key { hands: [HIP, DOWN], spin: 0.25, ..STAND },
    Key { spin: 0.5, knees: 0.25, ..HIPS },
    Key { hands: [DOWN, HIP], spin: 0.75, ..STAND },
];

const DANCES: [&[Key]; 7] = [&BOUNCE, &SWAY, &WINDMILL, &HEADBANG, &PUMP, &KICK, &SPIN];

// --- what he does when nothing plays --------------------------------------

pub const SCRATCH: [Key; 4] = {
    let on = Key { hands: [DOWN, EAR], side: 0.12, shut: 0.5, ..STAND };
    [on, Key { hands: [DOWN, EAR2], ..on }, on, Key { hands: [DOWN, EAR2], ..on }]
};
/// Arms down, out, and up on his toes with his eyes shut.
pub const STRETCH: [Key; 5] = {
    let top = Key { up: 0.16, shut: 1.0, nod: -0.25, ..REST };
    [STAND, ARMS_OUT, top, top, ARMS_OUT]
};
pub const SHRUG: [Key; 3] = [Key { hands: [[1.35, 1.75, 0.5]; 2], shut: 0.6, nod: 0.08, knees: 0.15, ..STAND }; 3];
/// At whoever is reading the list.
pub const WAVE: [Key; 4] = {
    let on = Key { hands: [DOWN, UP], grin: 1.0, ..STAND };
    let off = Key { hands: [DOWN, [1.85, 2.6, 0.45]], ..on };
    [on, off, on, off]
};
/// Waiting on a person, with one foot.
pub const TAP: [Key; 6] = {
    let up = Key { feet: [[0.0; 3], [0.1, 0.24, 0.12]], ..HIPS };
    [up, HIPS, up, HIPS, up, HIPS]
};
pub const SHIVER: [Key; 5] = {
    let up = Key { shut: 1.0, ..REST };
    let down = Key { shut: 0.7, knees: 0.3, ..STAND };
    [up, up, Key { feet: WIDE, shut: 1.0, knees: 0.5, ..ARMS_OUT }, down, down]
};
/// Out of his place, to look at the list.
pub const PEEK: [Key; 3] = [Key { hands: [HIP, UP], side: 0.6, nod: -0.15, ..STAND }; 3];

// --- the music --------------------------------------------------------------

/// Ticks a dance is kept for, dances in a set, and how often he sits one out.
const PHRASE: u64 = 8;
const SET: u64 = 4;
const SETS_PER_BREATHER: u64 = 4;

/// Any number for any number, and the same one every time.
pub fn scramble(n: u64) -> u64 {
    let mut z = n.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Whether he sits this one out: not before he has danced a while, and never
/// two in a row.
fn breather(tick: u64) -> bool {
    let set = tick / (PHRASE * SET);
    let picked = |s: u64| s > 2 && scramble(s).is_multiple_of(SETS_PER_BREATHER);
    picked(set) && !picked(set - 1)
}

/// Which dance is the `n`th of a track: each of them once before any comes
/// again, in another order every round.
fn number(n: u64) -> usize {
    let all = DANCES.len() as u64;
    let step = 1 + scramble(n / all) % (all - 1);
    (n % all * step % all) as usize
}

/// He dances at this point of a track, or is on his way into it or out of it.
pub fn dancing(at: f32) -> bool {
    let tick = at.max(0.0) as u64;
    !breather(tick) || !breather(tick + 1)
}

/// How he holds himself at tick `at` of a track.
pub fn dance(at: f32) -> Key {
    let tick = at.max(0.0) as u64;
    let key = |tick: u64| {
        if breather(tick) {
            return STAND;
        }
        let mv = DANCES[number(tick / PHRASE)];
        mv[tick as usize % mv.len()]
    };
    // he holds a pose for a moment, and is in the next one with its tick
    key(tick).to(&key(tick + 1), (at.max(0.0).fract() - 0.2) / 0.8)
}

/// How long a pose of a gesture is.
pub const TICK_MS: u64 = 240;

/// A row of poses `k` of the way through, from standing and back to it.
pub fn gesture(keys: &[Key], k: f32) -> Key {
    let at = k.clamp(0.0, 1.0) * (keys.len() + 1) as f32;
    let key = |i: usize| i.checked_sub(1).and_then(|i| keys.get(i)).copied().unwrap_or(STAND);
    key(at as usize).to(&key(at as usize + 1), at.fract())
}

/// Running, `k` of the way there and back.
pub fn run(k: f32) -> Key {
    let on = ((k.min(1.0 - k) * 25.0).clamp(0.0, 1.0), (k * 190.0).sin_cos());
    let (w, (s, c)) = on;
    let foot = |s: f32, c: f32| [0.0, c.max(0.0) * 0.35, s * 0.6];
    let hand = |s: f32| add(HIP, [0.15, 0.1, s * 0.5]);
    let going = Key { feet: [foot(s, c), foot(-s, -c)], hands: [hand(-s), hand(s)], up: c.abs() * 0.12, grin: 1.0, ..STAND };
    STAND.to(&going, w)
}

impl Key {
    /// On the way to another pose, slow at both ends.
    pub fn to(&self, b: &Key, k: f32) -> Key {
        let k = k.clamp(0.0, 1.0);
        self.mix(b, k * k * (3.0 - 2.0 * k))
    }

    pub fn mix(&self, b: &Key, k: f32) -> Key {
        let m = |a: f32, b: f32| a + (b - a) * k;
        // a turn goes on the way it began
        let round = if self.spin > b.spin && b.spin == 0.0 { 1.0 } else { b.spin };
        Key {
            hands: [0, 1].map(|i| lerp(self.hands[i], b.hands[i], k)),
            feet: [0, 1].map(|i| lerp(self.feet[i], b.feet[i], k)),
            up: m(self.up, b.up),
            knees: m(self.knees, b.knees),
            side: m(self.side, b.side),
            nod: m(self.nod, b.nod),
            spin: m(self.spin, round),
            shut: m(self.shut, b.shut),
            grin: m(self.grin, b.grin),
            hammer: m(self.hammer, b.hammer),
            raised: m(self.raised, b.raised),
            lamp: m(self.lamp, b.lamp),
            dark: m(self.dark, b.dark),
            turn: m(self.turn, b.turn),
        }
    }
}

/// The chief in a pose. `neck` is how his head is held besides: turned,
/// nodded, and to one side.
pub fn chief(mood: Mood, face: &Face, key: &Key, neck: (f32, f32, f32)) -> Vec<Tri> {
    let [well, skin, gold, coat, boot] = [paint::WELL, paint::GOBLIN, paint::WARN, paint::COPPER[5], paint::EDGE].map(rgb3);
    let (low, side) = (key.knees * 0.42, key.side);
    let face = Face { shut: face.shut.max(key.shut), gape: face.gape.max(key.grin * 0.55), ..*face };
    let mood = match mood {
        _ if key.grin > 0.5 => Mood::Cheer,
        // nobody sleeps on their feet with a hand in the air
        Mood::Sleep if key.hands.iter().any(|h| h[1] > OUT[1]) => Mood::Idle,
        m => m,
    };
    // the head first: whoever wants to know where he is asks for that
    let held = turned(neck.0, 0.0, neck.2 - side * 0.35);
    let nods = turned(0.0, neck.1 + key.nod, 0.0);
    let mut m = head(mood, &face, &inks());
    for t in &mut m {
        t.p = t.p.map(|v| add(nods(held(v)), [side, 2.55 - low, key.nod * 0.35]));
    }
    let trunk = [side * 0.6, 1.2 - low * 0.8, 0.0];
    ball(&mut m, trunk, [0.66, 0.78, 0.5], (8, 12), -1.0, lerp(coat, well, 0.12), false, |v| v);
    ball(&mut m, add(trunk, [0.0, -0.22, 0.0]), [0.68, 0.13, 0.53], (4, 12), -1.0, gold, false, |v| v);
    for (i, s) in [-1.0f32, 1.0].into_iter().enumerate() {
        let hand = [key.hands[i][0] * s + side * 0.8, key.hands[i][1] - low, key.hands[i][2]];
        rod(&mut m, add(trunk, [s * 0.5, 0.48, 0.0]), hand, (0.15, 0.12), 6, skin, skin);
        ball(&mut m, hand, [0.25; 3], (5, 8), -1.0, skin, false, |v| v);
        if i == 0 && key.hammer > 0.05 {
            let (up, on) = key.raised.sin_cos();
            let along = |l: f32| add(hand, [0.0, up * l * key.hammer, on * l * key.hammer]);
            let [wood, iron] = [paint::COPPER[4], paint::INK_SOFT].map(rgb3);
            rod(&mut m, along(-0.3), along(0.85), (0.08, 0.08), 5, lerp(wood, well, 0.25), wood);
            // across the handle
            let half = [0.0, on * 0.34 * key.hammer, -up * 0.34 * key.hammer];
            let at = along(0.85);
            rod(&mut m, add(at, half), add(at, half.map(|v| -v)), (0.23 * key.hammer, 0.23 * key.hammer), 6, iron, iron);
            rod(&mut m, add(at, half.map(|v| -v)), add(at, half), (0.23 * key.hammer, 0.23 * key.hammer), 6, iron, iron);
        }
        if key.lamp * s > 0.05 {
            let [iron, light] = [paint::EDGE, paint::COPPER[3]].map(rgb3);
            let big = key.lamp.abs();
            let at = add(hand, [0.0, -0.62 * big, 0.0]);
            rod(&mut m, hand, add(at, [0.0, 0.3 * big, 0.0]), (0.05, 0.05), 3, iron, iron);
            block(&mut m, add(at, [0.0, 0.28 * big, 0.0]), [0.24 * big, 0.07 * big, 0.24 * big], iron, iron);
            block(&mut m, add(at, [0.0, -0.28 * big, 0.0]), [0.24 * big, 0.06 * big, 0.24 * big], iron, iron);
            let from = m.len();
            let light = lerp(light, lerp(iron, well, 0.6), key.dark);
            block(&mut m, at, [0.17 * big, 0.23 * big, 0.17 * big], light, light);
            m[from..].iter_mut().for_each(|t| t.glow = key.dark < 0.5);
        }
        let f = key.feet[i];
        let foot = [s * (0.4 + f[0]), 0.17 + f[1], 0.12 + f[2]];
        rod(&mut m, add(trunk, [s * 0.32, -0.5, 0.0]), foot, (0.2, 0.15), 6, lerp(boot, well, 0.35), boot);
        ball(&mut m, add(foot, [0.0, 0.02, 0.12]), [0.27, 0.19, 0.42], (5, 8), -1.0, boot, false, |v| v);
    }
    let about = turned(key.spin * std::f32::consts::TAU + key.turn, 0.0, 0.0);
    for t in &mut m {
        t.p = t.p.map(|v| add(about(v), [0.0, key.up, 0.0]));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    /// He dances for a while first, sits one out now and then and never two in a
    /// row, and does every dance before one comes again.
    #[test]
    fn he_dances_most_of_the_time() {
        let sets: Vec<bool> = (0..400).map(|s| breather(s * PHRASE * SET)).collect();
        assert!(sets[..3].iter().all(|b| !b));
        assert!(sets.windows(2).all(|w| !(w[0] && w[1])));
        assert!((40..160).contains(&sets.iter().filter(|b| **b).count()));
        for round in 0..50 {
            let all: std::collections::HashSet<usize> = (0..7).map(|n| number(round * 7 + n)).collect();
            assert_eq!(all.len(), DANCES.len());
            assert_ne!(number(round * 7 + 6), number(round * 7 + 7));
        }
    }

    /// No move jumps: from one picture to the next he is about where he was,
    /// and a gesture leaves him standing.
    #[test]
    fn he_glides() {
        let place = |k: Key| [k.hands[0], k.hands[1], k.feet[0], k.feet[1], [k.up, k.side, k.nod]].concat();
        for i in 0..40_000 {
            let (a, b) = (dance(i as f32 / 60.0), dance((i + 1) as f32 / 60.0));
            for (x, y) in place(a).iter().zip(place(b)) {
                assert!((x - y).abs() < 0.12, "at {i}: {x} to {y}");
            }
            let turn = (b.spin - a.spin).rem_euclid(1.0);
            assert!(!(0.05..=0.95).contains(&turn), "at {i}: {} to {}", a.spin, b.spin);
        }
        for g in [&SCRATCH[..], &STRETCH, &SHRUG, &WAVE, &TAP, &SHIVER, &PEEK] {
            assert_eq!((gesture(g, 0.0), gesture(g, 1.0)), (STAND, STAND));
        }
        assert_eq!((run(0.0), run(1.0)), (STAND, STAND));
    }
}
