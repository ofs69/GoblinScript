//! What the chief does while the app works: each step of a draft that takes a
//! while has a job of its own, with what he needs for it.
//!
//! He hammers at an anvil unless there is more to show. While a video is prepared
//! he cranks a projector, as fast as that goes, and the reel on it is as full as
//! there is left to do. While the motion is read he runs over the hills with a lantern,
//! to wherever the model looks most (`stage.rs` knows where that is). For the
//! cuts he snips a film to pieces, for the crop he has a torch and closes in on
//! what moves, and a download he hauls in on a rope, crate by crate.
//!
//! What a draft ends in is a job as well: he cheers, waves at whoever has a
//! question to answer and points at the button, or stands there with a lantern
//! that went out.

use super::band::{add, block, rod};
use super::chief::{self, scramble, Key, STAND};
use super::demo::{ball, cone, lerp, rgb3, turned, Mood, Tri, V3};
use super::skin::paint;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Toil {
    Forge,
    Crank,
    Lantern,
    Snip,
    Search,
    Haul,
    Cheer,
    Ask,
    Puzzle,
}

/// What a download is at, where a draft has its stages.
pub const FETCH: &str = "fetch";

impl Toil {
    /// What there is to do in a stage of a draft, by its catalog key.
    pub fn of(stage: &str) -> Toil {
        match stage {
            "console.stage.normalize" => Toil::Crank,
            "console.stage.encode" => Toil::Lantern,
            "console.stage.cuts" => Toil::Snip,
            "console.stage.autocrop" => Toil::Search,
            FETCH => Toil::Haul,
            _ => Toil::Forge,
        }
    }

    /// He has something before him, which one sees from the side.
    pub fn aside(self) -> bool {
        !matches!(self, Toil::Lantern | Toil::Cheer | Toil::Ask | Toil::Puzzle)
    }

    pub fn mood(self) -> Mood {
        match self {
            Toil::Cheer => Mood::Cheer,
            Toil::Ask => Mood::Idle,
            Toil::Puzzle => Mood::Worry,
            _ => Mood::Work,
        }
    }
}

/// Where he is with it.
#[derive(Clone, Copy)]
pub struct Work {
    pub toil: Toil,
    /// How far he is into it, or out of it.
    pub k: f32,
    /// The ticks he hammers to.
    pub tick: f32,
    /// How often he has turned the crank, and how much is left on the reel.
    pub turns: f32,
    pub left: f32,
    /// How many seconds he has been at it.
    pub secs: f32,
    /// Which way the button is he points at, to the right and up.
    pub to: (f32, f32),
    pub run: Runner,
}

impl Work {
    pub const NONE: Work = Work { toil: Toil::Forge, k: 0.0, tick: 0.0, turns: 0.0, left: 1.0, secs: 0.0, to: (0.6, 0.8), run: Runner::HOME };

    /// How he holds himself.
    pub fn key(&self) -> Key {
        match self.toil {
            Toil::Forge => forge(self.tick),
            Toil::Crank => crank(self.turns),
            Toil::Lantern => self.run.key(),
            Toil::Snip => snip(self.tick),
            Toil::Search => search(self.secs, self.left),
            Toil::Haul => haul(self.tick),
            Toil::Cheer => cheer(self.tick),
            Toil::Ask => ask(self.secs, self.to),
            Toil::Puzzle => puzzle(self.secs),
        }
    }

    /// Where he turns his head to, besides.
    pub fn gaze(&self) -> (f32, f32) {
        match self.toil {
            Toil::Ask => {
                let k = points(self.secs);
                (self.to.0 * 0.6 * k, -self.to.1 * 0.25 * k)
            }
            _ => (0.0, 0.0),
        }
    }

    /// What stands on the ground before him, `big` as it grows out of there.
    pub fn things(&self, big: f32) -> Vec<Tri> {
        let mut m = match self.toil {
            Toil::Forge => anvil(self.tick),
            Toil::Crank => projector(self.turns, self.left),
            Toil::Snip => scissors(self.tick, self.left),
            Toil::Search => torch(self.secs, self.left),
            Toil::Haul => crates(self.tick, self.left),
            Toil::Puzzle => smoke(self.secs),
            Toil::Lantern | Toil::Cheer | Toil::Ask => return Vec::new(),
        };
        for t in &mut m {
            t.p = t.p.map(|p| p.map(|v| v * big));
        }
        m
    }
}

// --- the anvil --------------------------------------------------------------

/// The top of the anvil he has before him, and where on it he strikes.
const IRON: V3 = [-0.4, 0.88, 1.42];
/// The hammer is on it, and over his head.
const STRUCK: Key = Key { hands: [[0.32, 1.42, 0.62], [0.95, 1.2, 0.75]], knees: 0.35, nod: 0.22, side: -0.1, shut: 0.55, hammer: 1.0, raised: -0.12, ..STAND };
const RAISED: Key = Key { hands: [[1.25, 2.75, 0.35], [1.05, 1.1, 0.6]], knees: 0.0, nod: -0.04, side: 0.1, shut: 0.0, raised: 2.0, ..STRUCK };
/// An arm across his brow.
const WIPES: [Key; 3] = {
    let on = Key { hands: [STRUCK.hands[0], [0.75, 2.85, 1.0]], knees: 0.1, nod: -0.12, shut: 1.0, ..STRUCK };
    [on, Key { hands: [STRUCK.hands[0], [0.05, 2.95, 1.12]], ..on }, on]
};
/// Two ticks to a stroke, and in eight strokes' time he wipes his brow once.
const STROKES: u64 = 8;
const WIPING: u64 = 5;
/// How long the sparks of a stroke fly, in ticks.
const FLY: f32 = 1.1;

/// How he holds himself at tick `at` of his work: every stroke lands on a tick.
fn forge(at: f32) -> Key {
    let at = at.max(0.0) / 2.0;
    let (n, k) = (at as u64 % STROKES, at.fract());
    if (WIPING..WIPING + 2).contains(&n) {
        let k = ((n - WIPING) as f32 + k) / 2.0 * (WIPES.len() + 1) as f32;
        let key = |i: usize| i.checked_sub(1).and_then(|i| WIPES.get(i)).copied().unwrap_or(STRUCK);
        return key(k as usize).to(&key(k as usize + 1), k.fract());
    }
    if k < 0.76 {
        return STRUCK.to(&RAISED, (k - 0.12) / 0.5);
    }
    // it falls faster and faster
    RAISED.mix(&STRUCK, ((k - 0.76) / 0.24).powi(2))
}

/// The stroke that landed last and how far its sparks have flown, 0 to 1.
fn struck(at: f32) -> Option<(u64, f32)> {
    let at = at.max(0.0) / 2.0;
    let k = at.fract() * 2.0 / FLY;
    (at as u64 % STROKES <= WIPING && k < 1.0).then_some((at as u64, k))
}

/// What he works on, with the sparks at tick `at`.
fn anvil(at: f32) -> Vec<Tri> {
    let [well, steel, pale, hot, white] = [paint::WELL, paint::EDGE, paint::INK_SOFT, paint::WARN, paint::COPPER[3]].map(rgb3);
    let (dark, mut m) = (lerp(steel, well, 0.5), Vec::new());
    let [x, top, z] = IRON;
    let hit = struck(at);
    block(&mut m, [x, 0.11, z], [0.44, 0.11, 0.32], dark, steel);
    block(&mut m, [x, 0.4, z], [0.22, 0.2, 0.18], dark, dark);
    block(&mut m, [x, top - 0.16, z], [0.55, 0.16, 0.26], steel, pale);
    let tip = x + 1.15;
    cone(&mut m, [[x + 0.55, top, z - 0.24], [x + 0.55, top, z + 0.24], [x + 0.55, top - 0.28, z + 0.2], [x + 0.55, top - 0.28, z - 0.2]], [tip, top - 0.06, z], steel);
    // what he forges glows, most of all when it is struck
    let from = m.len();
    let ink = lerp(hot, white, hit.map_or(0.0, |h| 1.0 - h.1));
    block(&mut m, [x, top + 0.05, z], [0.4, 0.06, 0.1], ink, lerp(ink, white, 0.4));
    if let Some((n, k)) = hit {
        for i in 0..14 {
            let r = |j: u64| (scramble(n * 64 + i * 4 + j) % 1000) as f32 / 1000.0;
            let (a, out) = (r(0) * std::f32::consts::TAU, (0.5 + 1.3 * r(1)) * k);
            let y = top + 0.1 + (1.2 + 1.6 * r(2)) * k - 2.2 * k * k;
            let (p, half) = ([x + a.sin() * out, y.max(0.03), z + a.cos() * out * 0.8], 0.075 * (1.0 - k) + 0.015);
            block(&mut m, p, [half; 3], if i % 3 == 0 { white } else { hot }, white);
        }
    }
    m[from..].iter_mut().for_each(|t| t.glow = true);
    m
}

// --- the projector ----------------------------------------------------------

/// The axle of its crank, on the side of it he stands at, and how long that is.
const AXLE: V3 = [-0.62, 1.32, 1.62];
const ARM: f32 = 0.34;
/// How far apart two pictures on the film are, how many of them there are on the
/// floor, and how many go through with a turn.
const STEP: f32 = 0.42;
const FILM: usize = 24;
const PER_TURN: f32 = 2.0;
/// Distance along the strip where it meets the floor.
const LANDING: f32 = 0.9;

/// Where the end of the crank is.
fn grip(turns: f32) -> V3 {
    let (s, c) = (turns * std::f32::consts::TAU).sin_cos();
    add(AXLE, [-0.22, c * ARM, s * ARM])
}

fn crank(turns: f32) -> Key {
    let [x, y, z] = grip(turns);
    // he puts his back into it on the way down
    let knees = 0.2 + 0.16 * ((AXLE[1] - y) / ARM);
    Key { hands: [[-x, y + knees * 0.42, z], [0.55, 1.66, 1.45]], knees, nod: 0.1 + 0.08 * (z - AXLE[2]) / ARM, ..STAND }
}

/// Where the film is after `u` of its length: out of the gate, down, and in a
/// bend along the floor.
fn film(u: f32) -> (V3, f32) {
    let mut p = [-0.2, 0.0, 3.05];
    if u < LANDING {
        let k = u / LANDING;
        return ([p[0], 0.95 * (1.0 - k * k), 2.5 + 0.55 * k], 0.0);
    }
    let heading = |d: f32| 0.8 * (1.0 - (-d * 0.9).exp()) + 0.28 * (d * 0.9).sin();
    let distance = u - LANDING;
    let mut gone = 0.0;
    while gone < distance {
        let step = (distance - gone).min(0.2);
        let (s, c) = heading(gone + step * 0.5).sin_cos();
        p[0] += s * step;
        p[2] += c * step;
        gone += step;
    }
    (p, heading(distance))
}

fn projector(turns: f32, left: f32) -> Vec<Tri> {
    let [well, steel, pale, wood, lens, white] =
        [paint::WELL, paint::EDGE, paint::INK_SOFT, paint::COPPER[4], paint::HI_BRIGHT, paint::INK].map(rgb3);
    let (dark, mut m) = (lerp(steel, well, 0.5), Vec::new());
    for foot in [[-0.75, 0.0, 1.5], [0.4, 0.0, 1.5], [-0.2, 0.0, 2.65]] {
        rod(&mut m, [-0.2, 0.95, 1.95], foot, (0.07, 0.07), 4, lerp(wood, well, 0.35), wood);
    }
    block(&mut m, [-0.2, 1.3, 1.95], [0.3, 0.42, 0.5], steel, pale);
    rod(&mut m, [-0.2, 1.4, 2.4], [-0.2, 1.4, 2.8], (0.17, 0.2), 8, dark, lens);
    // the crank
    let end = grip(turns);
    rod(&mut m, [-0.45, AXLE[1], AXLE[2]], AXLE, (0.08, 0.08), 5, dark, pale);
    rod(&mut m, AXLE, [AXLE[0], end[1], end[2]], (0.06, 0.06), 4, pale, pale);
    rod(&mut m, [AXLE[0], end[1], end[2]], add(end, [-0.1, 0.0, 0.0]), (0.06, 0.06), 4, wood, wood);
    // the reel gives what goes through, faster the less there is on it
    let hub = [-0.2, 2.26, 2.2];
    let full = 0.14 + 0.4 * left.clamp(0.0, 1.0).sqrt();
    rod(&mut m, add(hub, [0.09, 0.0, 0.0]), add(hub, [-0.09, 0.0, 0.0]), (full, full), 12, lerp(wood, well, 0.55), lerp(wood, well, 0.3));
    rod(&mut m, [-0.2, 1.7, 2.2], hub, (0.06, 0.06), 4, dark, dark);
    let round = |i: f32, r: f32| {
        let (s, c) = (i / 12.0 * std::f32::consts::TAU + turns * 2.4).sin_cos();
        add(hub, [-0.12, c * r, s * r])
    };
    for i in 0..12 {
        rod(&mut m, round(i as f32, 0.6), round(i as f32 + 1.0, 0.6), (0.05, 0.05), 3, pale, pale);
    }
    for i in [0.0, 4.0, 8.0] {
        rod(&mut m, round(i, 0.05), round(i, 0.6), (0.06, 0.05), 3, pale, pale);
    }
    // the film, a picture after the other
    let gone = turns.max(0.0) * PER_TURN;
    let inks = [paint::HI, paint::RIVAL, paint::WARN, paint::HEAT[0]].map(rgb3);
    let mut quad = |a: V3, b: V3, c: V3, d: V3, ink: V3| {
        m.push(Tri { p: [a, b, c], ink, glow: true, solid: false });
        m.push(Tri { p: [a, c, d], ink, glow: true, solid: false });
    };
    // A picture, its perforations and the dark border share one surface.
    // Split every band at the landing so none can bridge the bend.
    let stock = lerp(well, steel, 0.16);
    let across = |u| {
        let (p, way) = film(u);
        let (s, c) = way.sin_cos();
        move |x| add(p, [c * x, 0.03, -s * x])
    };
    let mut start = 0.0;
    let mut row = across(start);
    let mut band = |end: f32, spans: &[(f32, V3)]| {
        let end = end.min(FILM as f32 * STEP);
        for to in [end.min(LANDING), end] {
            if to <= start {
                continue;
            }
            let next = across(to);
            let mut x = -0.34;
            for &(right, ink) in spans {
                quad(row(x), row(right), next(right), next(x), ink);
                x = right;
            }
            (start, row) = (to, next);
        }
    };
    for i in 0..=FILM {
        let u = (i as f32 - 1.0 + gone.fract()) * STEP;
        let n = (gone as i64 - i as i64).rem_euclid(1 << 20) as u64;
        let ink = lerp(inks[(scramble(n) % 4) as usize], well, 0.4 * (scramble(n + 7) % 100) as f32 / 100.0);
        let picture = [(-0.2, stock), (0.2, ink), (0.34, stock)];
        band(u + STEP * 0.14, &[(0.34, stock)]);
        band(u + STEP * 0.30, &picture);
        band(u + STEP * 0.62, &[
            (-0.30, stock), (-0.24, white), (-0.20, stock), (0.20, ink),
            (0.24, stock), (0.30, white), (0.34, stock),
        ]);
        band(u + STEP * 0.86, &picture);
        band(u + STEP, &[(0.34, stock)]);
    }
    m
}

// --- the scissors -----------------------------------------------------------

/// Where the blades meet, and where between them the film is.
const JOINT: V3 = [0.0, 1.35, 1.3];
const CUT_Z: f32 = 2.15;
/// Half of it across: it hangs, so that one sees what is on it.
const ACROSS: V3 = [0.0, -0.3, 0.24];
/// How long a piece is, and how many lie around at most.
const PIECE: f32 = 0.7;
const PIECES: usize = 14;
/// He has cut it at this part of a snip, which takes two ticks.
const SNAP: f32 = 0.74;

/// How far open they are, `k` of the way through a snip.
fn open(k: f32) -> f32 {
    let ease = |k: f32| k.clamp(0.0, 1.0).powi(2) * (3.0 - 2.0 * k.clamp(0.0, 1.0));
    0.06 + 0.5 * (ease((k - 0.05) / 0.45) - ease((k - 0.58) / (SNAP - 0.58)))
}

/// The end of a handle: the upper one is his first hand's.
fn handle(k: f32, side: f32) -> V3 {
    let (s, c) = open(k).sin_cos();
    add(JOINT, [0.0, side * s * 0.75, -c * 0.68])
}

fn snip(at: f32) -> Key {
    let k = (at.max(0.0) / 2.0).fract();
    let knees = 0.35 - open(k) * 0.4;
    let hand = |side: f32| {
        let p = handle(k, side);
        [0.1, p[1] + knees * 0.42, p[2]]
    };
    Key { hands: [hand(1.0), hand(-1.0)], knees, nod: 0.24 - open(k) * 0.3, shut: 0.3 * (1.0 - open(k)), ..STAND }
}

/// A picture of the film: from `a` to `b` along it, `n` says which.
fn frame(m: &mut Vec<Tri>, a: V3, b: V3, wide: V3, n: u64) {
    let [well, steel, white] = [paint::WELL, paint::EDGE, paint::INK].map(rgb3);
    let inks = [paint::HI, paint::RIVAL, paint::WARN, paint::HEAT[0]].map(rgb3);
    let at = |u: f32, v: f32, up: f32| add(lerp(a, b, u), [wide[0] * v, wide[1] * v + up, wide[2] * v]);
    let mut flat = |u: (f32, f32), v: (f32, f32), up: f32, ink: V3| {
        let p = [at(u.0, v.0, up), at(u.0, v.1, up), at(u.1, v.1, up), at(u.1, v.0, up)];
        m.push(Tri { p: [p[0], p[1], p[2]], ink, glow: true, solid: false });
        m.push(Tri { p: [p[0], p[2], p[3]], ink, glow: true, solid: false });
    };
    flat((0.0, 1.0), (-1.0, 1.0), 0.0, lerp(well, steel, 0.16));
    flat((0.12, 0.88), (-0.62, 0.62), 0.014, lerp(inks[(scramble(n) % 4) as usize], well, 0.4 * (scramble(n + 7) % 100) as f32 / 100.0));
    for v in [-0.92, 0.74] {
        flat((0.35, 0.65), (v, v + 0.18), 0.014, white);
    }
}

fn scissors(at: f32, left: f32) -> Vec<Tri> {
    let [well, steel, pale, pink, wood] = [paint::WELL, paint::EDGE, paint::INK_SOFT, paint::RIVAL, paint::COPPER[4]].map(rgb3);
    let mut m = Vec::new();
    let at = at.max(0.0) / 2.0;
    let (n, k) = (at as u64, at.fract());
    // the blades, each on with the handle on the other side
    for (side, x) in [(1.0f32, 0.05), (-1.0, -0.05)] {
        let (s, c) = open(k).sin_cos();
        let j = add(JOINT, [x, 0.0, 0.0]);
        let end = add(handle(k, side), [x, 0.0, 0.0]);
        rod(&mut m, j, add(j, [0.0, -side * s * 1.7, c * 1.7]), (0.2, 0.04), 4, pale, pale);
        rod(&mut m, end, j, (0.12, 0.15), 5, lerp(pink, well, 0.2), pink);
    }
    ball(&mut m, JOINT, [0.2; 3], (4, 6), -1.0, steel, false, |v| v);
    // the reel it comes from, which gets empty
    let full = 0.2 + 0.42 * left.clamp(0.0, 1.0).sqrt();
    let hub = [3.0, 0.66, CUT_Z];
    rod(&mut m, add(hub, [0.0, 0.0, -0.3]), add(hub, [0.0, 0.0, 0.3]), (full, full), 12, lerp(wood, well, 0.55), lerp(wood, well, 0.3));
    for z in [-0.36, 0.36] {
        for i in 0..10 {
            let p = |i: usize| {
                let (s, c) = (i as f32 / 10.0 * std::f32::consts::TAU - at * 1.2).sin_cos();
                add(hub, [s * 0.62, c * 0.62, z])
            };
            rod(&mut m, p(i), p(i + 1), (0.045, 0.045), 3, pale, pale);
        }
    }
    // it moves on while they are open
    let on = ((k - 0.05) / 0.5).clamp(0.0, 1.0);
    let end = if k < SNAP { -PIECE * on } else { 0.0 };
    let top = hub[1] + full;
    let film = |x: f32| [x, JOINT[1] + (top - JOINT[1]) * (x.max(0.0) / hub[0]).powi(2), CUT_Z];
    let mut x = end;
    // the first one is only the rest of a picture until it is all through
    let mut i = n + u64::from(k >= SNAP);
    while x < hub[0] {
        frame(&mut m, film(x), film((x + PIECE).min(hub[0])), ACROSS, i);
        (x, i) = (x + PIECE, i + 1);
    }
    // the pieces: the last one falls, and the others lie where they fell
    let lie = |n: u64| {
        let r = |j: u64| (scramble(n * 8 + j) % 1000) as f32 / 1000.0;
        ([-0.3 - 1.3 * r(0), 0.03 + 0.03 * (n % 5) as f32, 1.7 + 1.5 * r(1)], (r(2) - 0.5) * 2.6)
    };
    let many = 2 + ((1.0 - left.clamp(0.0, 1.0)) * (PIECES - 2) as f32) as usize;
    let cut = n + u64::from(k >= SNAP);
    for j in 0..(many as u64).min(cut) {
        let which = cut - 1 - j;
        let fell = (at - which as f32 - SNAP) / 0.45;
        let (to, way) = lie(which);
        let f = fell.clamp(0.0, 1.0);
        let from = [-PIECE / 2.0, JOINT[1], CUT_Z];
        let mut p = lerp(from, to, f);
        p[1] = from[1] + (to[1] - from[1]) * f * f;
        let (s, c) = (way * f).sin_cos();
        // the oldest one goes as the next one comes
        let big = if j + 1 == many as u64 { 1.0 - f.max((k / SNAP).min(1.0)) } else { 1.0 };
        let half = PIECE / 2.0 * big;
        let flutter = (fell * 9.0).sin() * 0.12 * (1.0 - f);
        frame(&mut m, add(p, [-c * half, flutter, s * half]), add(p, [c * half, -flutter, -s * half]), lerp(ACROSS, [s * 0.36, 0.0, c * 0.36], f).map(|v| v * big), which);
    }
    m
}

// --- the torch --------------------------------------------------------------

/// What there is to be found.
const FOUND: V3 = [-0.1, 0.0, 3.3];
const TORCH: V3 = [0.72, 1.5, 0.95];

/// Where the light is on the floor: all over the place at first, and in the end
/// on what moves there.
fn light(secs: f32, left: f32) -> V3 {
    let wide = left.clamp(0.0, 1.0);
    add(FOUND, [wide * (secs * 0.9).sin() * 1.7, 0.0, wide * ((secs * 1.43).cos() * 0.8 - 0.2)])
}

fn search(secs: f32, left: f32) -> Key {
    let p = light(secs, left);
    let step = (secs * 2.6).sin();
    // a hand over his eyes, and on his toes to see it better
    Key { hands: [TORCH, [0.62, 3.0, 1.0]], knees: 0.22 + 0.08 * step, nod: 0.16, turn: p[0].atan2(p[2]) * 0.8, ..STAND }
}

fn torch(secs: f32, left: f32) -> Vec<Tri> {
    let [well, steel, pale, bright, gold, frame] =
        [paint::WELL, paint::EDGE, paint::INK_SOFT, paint::COPPER[3], paint::WARN, paint::HI_BRIGHT].map(rgb3);
    let mut m = Vec::new();
    let (p, key) = (light(secs, left), search(secs, left));
    let faces = turned(key.turn, 0.0, 0.0);
    let hand = faces([-TORCH[0], TORCH[1] - key.knees * 0.42, TORCH[2]]);
    let d = [p[0] - hand[0], p[1] - hand[1], p[2] - hand[2]];
    let l = d.iter().map(|v| v * v).sum::<f32>().sqrt();
    let along = |k: f32| add(hand, d.map(|v| v / l * k));
    rod(&mut m, along(-0.35), along(0.35), (0.12, 0.12), 6, lerp(steel, well, 0.4), steel);
    rod(&mut m, along(0.35), along(0.62), (0.13, 0.26), 8, steel, pale);
    let from = m.len();
    rod(&mut m, along(0.6), along(0.64), (0.22, 0.22), 8, bright, bright);
    let lens = m.len();
    // the light on the floor, brightest in the middle
    let round = |m: &mut Vec<Tri>, r: f32, up: f32, ink: V3| {
        for i in 0..18 {
            let q = |i: usize| {
                let (s, c) = (i as f32 / 18.0 * std::f32::consts::TAU).sin_cos();
                add(p, [s * r, up, c * r])
            };
            m.push(Tri { p: [add(p, [0.0, up, 0.0]), q(i), q(i + 1)], ink, glow: true, solid: false });
        }
    };
    let floor = rgb3(paint::FLOOR[1]);
    for (i, (r, k)) in [(1.12, 0.22), (0.98, 0.5), (0.8, 0.8)].into_iter().enumerate() {
        round(&mut m, r, 0.012 + i as f32 * 0.008, lerp(floor, lerp(bright, gold, 0.25), k));
    }
    // what moves there is dark until the light is on it
    let seen = (1.5 - (p[0] - FOUND[0]).hypot(p[2] - FOUND[2])).clamp(0.0, 1.0);
    let up = (secs * 4.2).sin().abs();
    let squash = 1.0 - 0.3 * (1.0 - up * 4.0).max(0.0);
    let ink = lerp(lerp(well, steel, 0.35), rgb3(paint::RIVAL), seen);
    ball(&mut m, add(FOUND, [0.0, 0.27 * squash + up * 0.85, 0.0]), [0.27, 0.27 * squash, 0.27], (6, 10), -1.0, ink, false, |v| v);
    // the crop closes in on it as the search does
    let half = 0.72 + 1.1 * left.clamp(0.0, 1.0);
    let begins = m.len();
    for (x, z) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let c = add(FOUND, [x * half, 0.05, z * half]);
        block(&mut m, add(c, [-x * 0.18, 0.0, 0.0]), [0.23, 0.03, 0.05], frame, frame);
        block(&mut m, add(c, [0.0, 0.0, -z * 0.18]), [0.05, 0.03, 0.23], frame, frame);
    }
    m[from..lens].iter_mut().for_each(|t| t.glow = true);
    m[begins..].iter_mut().for_each(|t| t.glow = true);
    m
}

// --- the crates -------------------------------------------------------------

/// How many a download comes in, how large they are, and from how far away.
const CRATES: usize = 6;
const BOX: f32 = 0.42;
const AFAR: f32 = 7.6;
const NEAR: f32 = 2.05;

/// Where the hands are on the rope: one pulls while the other reaches out.
fn pull(at: f32, i: usize) -> V3 {
    let (s, c) = ((at.max(0.0) + i as f32) * std::f32::consts::PI).sin_cos();
    [0.1, 1.3 + 0.28 * (-s).max(0.0), 1.02 + 0.42 * c]
}

fn haul(at: f32) -> Key {
    // his weight is on it in the middle of a pull
    let hard = (at.max(0.0) * std::f32::consts::PI).sin().abs();
    let knees = 0.2 + 0.32 * hard;
    let hand = |i: usize| add(pull(at, i), [0.0, knees * 0.42, 0.0]);
    let feet = [[0.12, 0.0, 0.35], [0.12, 0.0, -0.15]];
    Key { hands: [hand(0), hand(1)], feet, knees, nod: -0.05 - 0.14 * hard, shut: 0.5 * hard, ..STAND }
}

/// Where a crate stands that is there: in a pile beside him, along the picture.
fn piled(i: usize) -> V3 {
    let (x, row) = [(-1.0, 0), (0.0, 0), (1.0, 0), (-0.5, 1), (0.5, 1), (0.0, 2)][i.min(CRATES - 1)];
    // he stands turned away from it
    let p = turned(-super::stage::TURNED, 0.0, 0.0)([-2.55 + x * 0.96, 0.0, 0.55]);
    [p[0], BOX + row as f32 * (BOX * 2.0 + 0.02), p[2]]
}

fn crates(at: f32, left: f32) -> Vec<Tri> {
    let [well, wood, light, rope, mark] = [paint::WELL, paint::COPPER[4], paint::COPPER[3], paint::INK_SOFT, paint::HI].map(rgb3);
    let mut m = Vec::new();
    let one = |m: &mut Vec<Tri>, p: V3, big: f32, way: f32| {
        let from = m.len();
        let h = BOX * big;
        let ink = lerp(wood, well, 0.3);
        block(m, p, [h * 0.93; 3], lerp(wood, well, 0.5), lerp(wood, well, 0.2));
        // its boards, and what way is up
        for s in [-1.0f32, 1.0] {
            block(m, add(p, [0.0, s * h * 0.8, 0.0]), [h, h * 0.2, h], ink, lerp(wood, light, 0.35));
            for z in [-1.0f32, 1.0] {
                block(m, add(p, [s * h * 0.82, 0.0, z * h * 0.82]), [h * 0.18, h * 0.62, h * 0.18], ink, ink);
            }
        }
        for (x, z) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            block(m, add(p, [x * h * 0.93, 0.0, z * h * 0.93]), [h * 0.2, h * 0.24, h * 0.2], mark, mark);
        }
        let faces = turned(way, 0.0, 0.0);
        for t in &mut m[from..] {
            t.p = t.p.map(|v| add(faces([v[0] - p[0], v[1] - p[1], v[2] - p[2]]), p));
        }
    };
    let got = (1.0 - left.clamp(0.0, 1.0)) * CRATES as f32;
    let (n, k) = ((got as usize).min(CRATES), got.fract());
    let square = -super::stage::TURNED;
    for i in 0..n {
        one(&mut m, piled(i), 1.0, square);
    }
    let hands = [0, 1].map(|i| pull(at, i));
    let (front, back) = if hands[0][2] > hands[1][2] { (hands[0], hands[1]) } else { (hands[1], hands[0]) };
    let ink = lerp(rope, wood, 0.35);
    let line = |m: &mut Vec<Tri>, a: V3, b: V3| rod(m, a, b, (0.045, 0.045), 4, ink, ink);
    let mid = |p: V3| [0.0, p[1], p[2]];
    // what he has pulled in lies behind him
    line(&mut m, mid(front), mid(back));
    line(&mut m, mid(back), [0.35, 0.75, 0.62]);
    line(&mut m, [0.35, 0.75, 0.62], [0.95, 0.06, 0.5]);
    for i in 0..10 {
        let p = |i: usize| {
            let (s, c) = (i as f32 / 10.0 * std::f32::consts::TAU).sin_cos();
            [1.3 + s * 0.38, 0.06, 0.5 + c * 0.38]
        };
        line(&mut m, p(i), p(i + 1));
    }
    if n < CRATES {
        // it slips back a little between two pulls
        let slip = 0.09 * (at.max(0.0) * std::f32::consts::TAU).cos();
        let near = (k / 0.8).min(1.0);
        let z = AFAR + (NEAR - AFAR) * near + slip * (1.0 - near * 0.5);
        let up = ((k - 0.8) / 0.2).clamp(0.0, 1.0);
        let up = up * up * (3.0 - 2.0 * up);
        let mut p = lerp([0.0, BOX, z], piled(n), up);
        p[1] += (up * std::f32::consts::PI).sin() * 0.45;
        one(&mut m, p, 1.0, square * up);
        if up == 0.0 {
            line(&mut m, mid(front), [0.0, BOX * 1.4, z - BOX]);
        }
    }
    m
}

// --- how it ends ------------------------------------------------------------

/// In the air with every other tick.
fn cheer(at: f32) -> Key {
    let low = Key { hands: [[1.2, 2.2, 0.6]; 2], knees: 0.5, grin: 1.0, ..STAND };
    let high = Key { up: 0.42, feet: chief::TUCKED, knees: 0.0, ..chief::HANDS_UP };
    let k = (at.max(0.0) * std::f32::consts::PI).cos() * 0.5 + 0.5;
    low.mix(&high, k)
}

/// He waves, and then points, in turns, and how long that is.
const TURN: f32 = 4.8;

/// How far he is into pointing.
fn points(secs: f32) -> f32 {
    let at = secs.max(0.0).rem_euclid(TURN);
    let k = ((at - 1.9) / 0.35).min((TURN - at) / 0.35).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

fn ask(secs: f32, (x, y): (f32, f32)) -> Key {
    // with the hand on that side; the other one waves
    let i = usize::from(x >= 0.0);
    let side = if i == 1 { 1.0 } else { -1.0 };
    let far = 1.2 + 0.16 * (secs * 8.0).sin();
    let to = [0.45 + x * side * far, (1.75 + y * far).max(0.7), 0.75];
    let wave = [1.6 + 0.26 * (secs * 11.0).sin(), 2.85, 0.45];
    let (mut on, mut off) = ([chief::HIP; 2], [chief::HIP; 2]);
    on[i] = to;
    off[1 - i] = wave;
    let key = |hands: [V3; 2], side: f32| Key { hands, side, grin: 0.45, ..STAND };
    key(off, 0.0).mix(&key(on, side * 0.14), points(secs))
}

/// The lantern goes out so many seconds in, and once more after he has shaken
/// it.
const OUT: f32 = 1.1;
const SHAKES: f32 = 4.0;
const AGAIN: f32 = 5.3;
const HELD: V3 = [1.0, 1.95, 1.0];

fn puzzle(secs: f32) -> Key {
    let secs = secs.max(0.0);
    let flicker = 0.5 + 0.5 * (secs * 31.0).sin() * (secs * 17.0).cos();
    let dark = match secs {
        s if s < 0.4 => 0.0,
        s if s < OUT => flicker * 0.9,
        s if s < AGAIN - 0.45 => 1.0,
        s if s < AGAIN => flicker * 0.7,
        _ => 1.0,
    };
    let ramp = |from: f32, to: f32| (((secs - from) / 0.35).min((to - secs) / 0.35)).clamp(0.0, 1.0);
    let ease = |k: f32| k * k * (3.0 - 2.0 * k);
    let (itch, shake) = (ease(ramp(OUT + 0.4, SHAKES).max(ramp(AGAIN + 0.4, 1e9))), ease(ramp(SHAKES, AGAIN)));
    let held = add(HELD, [0.0, 0.18 * shake * (secs * 24.0).sin(), 0.0]);
    let ear = lerp(chief::EAR, chief::EAR2, 0.5 + 0.5 * (secs * 13.0).sin());
    let hands = [held, lerp([0.95, 0.95, 0.4], ear, itch)];
    Key { hands, nod: 0.06 + 0.06 * itch, side: -0.08 + 0.16 * itch, lamp: -1.0, dark, ..STAND }
}

/// What is left of the light each time.
fn smoke(secs: f32) -> Vec<Tri> {
    let mut m = Vec::new();
    let [well, pale] = [paint::WELL, paint::INK_SOFT].map(rgb3);
    for (n, out) in [OUT, AGAIN].into_iter().enumerate() {
        for i in 0..6 {
            let t = secs - out - i as f32 * 0.19;
            if !(0.0..1.3).contains(&t) {
                continue;
            }
            let sway = (t * 4.0 + i as f32 * 1.9 + n as f32).sin() * 0.3 * t;
            let at = [-HELD[0] - 0.05 + sway, HELD[1] - 0.25 + t * 1.35, HELD[2] + 0.1];
            let half = 0.03 + 0.07 * (t / 1.3 * std::f32::consts::PI).sin();
            let ink = lerp(pale, well, 0.15 + 0.5 * t / 1.3);
            block(&mut m, at, [half; 3], ink, lerp(ink, pale, 0.4));
        }
    }
    m
}

// --- the lantern ------------------------------------------------------------

/// Him on the way over the ground, `at` to the right and towards the viewer.
#[derive(Clone, Copy)]
pub struct Runner {
    pub at: (f32, f32),
    pub face: f32,
    /// How far he has run, and how much of him is running.
    way: f32,
    runs: f32,
    /// Which hand has the lantern: the one that whoever watches sees, the second
    /// one at 1 and the first at -1.
    hand: f32,
}

/// How far he goes in a second, and in a stride.
const FAST: f32 = 2.7;
const STRIDE: f32 = 0.75;

impl Runner {
    /// Beside the hills.
    pub const HOME: Runner = Runner { at: (-3.9, -5.6), face: 0.35, way: 0.0, runs: 0.0, hand: -1.0 };

    /// `gone` seconds on, on his way to `to` and to look at `there` when he is
    /// there. All the way at once if nothing is to move.
    pub fn go(&mut self, to: (f32, f32), there: (f32, f32), gone: f32, still: bool) {
        let (dx, dz) = (to.0 - self.at.0, to.1 - self.at.1);
        let far = dx.hypot(dz);
        // slower on the last bit, and he does not set off for a step
        let step = (far * 5.0).min(FAST) * gone;
        let going = far > if self.runs > 0.5 { 0.06 } else { 0.3 };
        let see = |x: f32, z: f32| (x - self.at.0).atan2(z - self.at.1);
        let face = if going && !still { see(to.0, to.1) } else { see(there.0, there.1) };
        let turn = (face - self.face + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let hand = |face: f32, was: f32| if face.abs() < 0.3 { was.signum() } else { -face.signum() };
        if still {
            (self.at, self.runs) = (to, 0.0);
            self.face = (there.0 - to.0).atan2(there.1 - to.1);
            self.hand = hand(self.face, self.hand);
            return;
        }
        self.hand += (hand(face, self.hand) - self.hand).clamp(-gone / 0.2, gone / 0.2);
        self.face += turn * (1.0 - (-gone * 9.0).exp());
        if self.face.abs() > std::f32::consts::PI {
            self.face -= std::f32::consts::TAU * self.face.signum();
        }
        self.runs += ((if going { 1.0f32 } else { 0.0 }) - self.runs).clamp(-gone / 0.25, gone / 0.25);
        if going && far > 1e-4 {
            self.at = (self.at.0 + dx / far * step, self.at.1 + dz / far * step);
            self.way += step;
        }
    }

    fn key(&self) -> Key {
        // up over his head to see by, and before him on the way
        let second = self.hand.max(0.0);
        let first = (-self.hand).max(0.0);
        let hold = |rest: V3, up: V3| [lerp(rest, up, first), lerp(rest, up, second)];
        let high = Key { hands: hold([0.95, 1.25, 0.5], [1.15, 2.95, 0.95]), nod: -0.05, lamp: self.hand, ..STAND };
        let (s, c) = (self.way / STRIDE * std::f32::consts::PI).sin_cos();
        let foot = |s: f32, c: f32| [0.0, c.max(0.0) * 0.35, s * 0.6];
        let on = Key {
            hands: hold([1.0, 1.3, 0.45 + s * 0.5 * (second - first)], [1.05, 2.0, 1.15]),
            feet: [foot(s, c), foot(-s, -c)],
            up: c.abs() * 0.12,
            nod: 0.08,
            ..high
        };
        high.to(&on, self.runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long he stands in the dark at a time.
    const SPELL_S: f32 = 8.5;

    fn place(k: &Key) -> Vec<f32> {
        [k.hands[0], k.hands[1], k.feet[0], k.feet[1], [k.up, k.side, k.nod], [k.knees, k.turn, k.lamp]].concat()
    }

    /// Whatever he does, from one picture to the next he is about where he was.
    #[test]
    fn he_glides_at_work() {
        let mut run = Runner::HOME;
        let mut last: Option<[Key; 9]> = None;
        for i in 0..6_000 {
            // somewhere else every other second
            let to = [(1.5, -4.0), (-1.0, -3.0), (0.2, -5.0)][i / 130 % 3];
            let was = run;
            run.go(to, (0.0, -4.4), 1.0 / 60.0, false);
            assert!((run.at.0 - was.at.0).hypot(run.at.1 - was.at.1) < 0.06, "at {i}");
            let turn = (run.face - was.face).rem_euclid(std::f32::consts::TAU);
            assert!(!(0.6..=5.6).contains(&turn), "at {i}: {turn}");
            // the work a second takes at the most, and the ticks of a fast track
            let (secs, tick, left) = (i as f32 / 60.0, i as f32 / 20.0, 1.0 - (i % 600) as f32 / 600.0);
            let now = [
                forge(secs), crank(i as f32 * 1.8 / 60.0), run.key(), snip(tick), search(secs, if i % 600 == 0 { 0.0 } else { left }),
                haul(tick), cheer(tick), ask(secs, (0.7, 0.7)), puzzle(secs % SPELL_S),
            ];
            let same = |n: usize| !(n == 4 && i % 600 < 2 || n == 8 && secs % SPELL_S < 0.02);
            for (n, (a, b)) in last.iter().flat_map(|l| l.iter().zip(&now)).enumerate().filter(|(n, _)| same(*n)) {
                for (x, y) in place(a).iter().zip(place(b)) {
                    assert!((x - y).abs() < 0.2, "job {n} at {i}: {x} to {y}");
                }
            }
            last = Some(now);
        }
    }

    /// Everything he works with is where his hands are, stays above the floor
    /// and is as much as there is to do.
    #[test]
    fn what_he_works_with_fits() {
        let all = [Toil::Forge, Toil::Crank, Toil::Snip, Toil::Search, Toil::Haul, Toil::Puzzle];
        for toil in all {
            for i in 0..300 {
                let work = Work { toil, tick: i as f32 * 0.13, turns: i as f32 * 0.2, secs: i as f32 * 0.03, left: 1.0 - i as f32 / 299.0, ..Work::NONE };
                let things = work.things(1.0);
                assert!(things.iter().flat_map(|t| t.p).flatten().all(f32::is_finite) && things.len() < 1200, "{toil:?} {}", things.len());
                assert!(things.iter().flat_map(|t| t.p).all(|p| p[1] > -0.1), "{toil:?} at {i}");
            }
        }
        let hand = |k: &Key, i: usize| [k.hands[i][0] * [-1.0, 1.0][i], k.hands[i][1] - k.knees * 0.42, k.hands[i][2]];
        for i in 0..80 {
            let at = i as f32 / 10.0;
            for (n, (key, there)) in [(snip(at), [1.0, -1.0].map(|s| handle((at / 2.0).fract(), s))), (haul(at), [0, 1].map(|i| pull(at, i)))].into_iter().enumerate() {
                for side in 0..2 {
                    let h = hand(&key, side);
                    assert!((h[1] - there[side][1]).abs() < 1e-4 && (h[2] - there[side][2]).abs() < 1e-4, "{n} at {at}: {h:?} {there:?}");
                }
            }
        }
        // more crates the further it is, and more pieces
        for toil in [Toil::Haul, Toil::Snip] {
            let n = [1.0, 0.6, 0.0].map(|left| Work { toil, tick: 60.0, left, ..Work::NONE }.things(1.0).len());
            assert!(n[0] < n[1] && n[1] < n[2], "{toil:?} {n:?}");
        }
        // the light ends on what moves
        let there = |left: f32| (0..200).map(|i| light(i as f32 * 0.1, left)).map(|p| (p[0] - FOUND[0]).hypot(p[2] - FOUND[2])).fold(0.0, f32::max);
        assert!(there(1.0) > 1.5 && there(0.5) < there(1.0) && there(0.0) < 1e-4);
    }

    /// He points where the button is, with the hand on that side, and waves in
    /// between. The lantern goes out.
    #[test]
    fn he_points_at_it() {
        for (x, y) in [(0.8f32, 0.6f32), (-0.6, 0.8), (1.0, 0.0)] {
            let k = ask(3.2, (x, y));
            let i = usize::from(x >= 0.0);
            let hand = [k.hands[i][0] * [-1.0, 1.0][i], k.hands[i][1] - 1.75];
            assert!(hand[0] * x > 0.0 && (hand[1] - y * 1.2).abs() < 0.25, "{hand:?} for {x} {y}");
            assert!(ask(1.0, (x, y)).hands[1 - i][1] > 2.5, "he waves");
        }
        assert!(puzzle(0.0).dark == 0.0 && puzzle(2.0).dark == 1.0 && puzzle(8.0).dark == 1.0);
        assert!(smoke(0.5).is_empty() && !smoke(1.6).is_empty() && smoke(8.4).is_empty());
    }

    /// He gets where he is to go, stands still there and looks at it.
    #[test]
    fn he_gets_there() {
        let (to, there) = ((1.5, -3.6), (2.2, -4.4));
        for still in [false, true] {
            let mut run = Runner::HOME;
            (0..if still { 1 } else { 240 }).for_each(|_| run.go(to, there, 1.0 / 60.0, still));
            assert!((run.at.0 - to.0).hypot(run.at.1 - to.1) < 0.07 && run.runs == 0.0, "{:?} {}", run.at, run.runs);
            assert!((run.face - (0.7f32).atan2(-0.8)).abs() < 0.15, "{}", run.face);
        }
    }

    /// The film goes on without a jump, a picture on is the same picture, and
    /// his hand is on the crank.
    #[test]
    fn the_film_runs() {
        for i in 0..200 {
            let (a, b) = (film(i as f32 * 0.05).0, film((i + 1) as f32 * 0.05).0);
            let far = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
            assert!((0.02..0.13).contains(&far), "at {i}: {far}");
        }
        for i in 0..50 {
            let turns = i as f32 / 17.0;
            let (key, end) = (crank(turns), grip(turns));
            let hand = [-key.hands[0][0], key.hands[0][1] - key.knees * 0.42, key.hands[0][2]];
            assert!((0..3).all(|k| (hand[k] - end[k]).abs() < 1e-4), "{hand:?} {end:?}");
        }
        for (turns, left) in [(0.0, 1.0), (3.3, 0.5), (900.0, 0.0)] {
            assert!(projector(turns, left).iter().flat_map(|t| t.p).flatten().all(f32::is_finite));
        }
    }

    /// The sparks fly when the hammer is on the iron, and not while he wipes his
    /// brow.
    #[test]
    fn he_strikes_the_iron() {
        let mut last = None;
        let mut hits = 0;
        for i in 0..STROKES * 2 * 60 {
            let at = i as f32 / 60.0;
            let now = struck(at).map(|s| s.0);
            if now.is_some() && now != last {
                assert!(forge(at).raised < 0.1, "at {at}: {:?}", forge(at));
                hits += 1;
            }
            last = now.or(last);
        }
        assert_eq!(hits, WIPING + 1);
    }
}
