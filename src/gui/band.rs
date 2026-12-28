//! The goblin band: four of them, and whoever has a part in the score that is
//! playing is on. They move with the notes of their own instrument and with
//! nothing else, so what one sees is what one hears.
//!
//! Each is built standing on the floor at the origin with a head of size 1,
//! looking along +z; [`band`] puts them where they play.

use std::f32::consts::{PI, TAU};

use super::demo::{ball, head, inks, lerp, rgb3, turned, Face, Mood, Tri, V3};
use super::skin::paint;
use crate::sound::{self, Part};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Member {
    Drums,
    Strings,
    Horn,
    Keys,
}

impl Member {
    pub const ALL: [Member; 4] = [Member::Strings, Member::Drums, Member::Horn, Member::Keys];

    fn of(part: Part) -> Member {
        match part {
            Part::Kick | Part::Snare | Part::Cymbal => Member::Drums,
            Part::Strings => Member::Strings,
            Part::Horn => Member::Horn,
            Part::Keys => Member::Keys,
        }
    }

    /// Where they stand, around the middle of the band.
    fn spot(self) -> V3 {
        match self {
            Member::Strings => [-1.75, 0.0, 0.1],
            Member::Drums => [-0.45, RISER, -1.1],
            Member::Horn => [0.85, 0.0, 0.45],
            Member::Keys => [2.05, 0.0, -0.3],
        }
    }
}

/// How far they reach from their middle to the left and to the right.
pub const WIDE: (f32, f32) = (2.35, 2.75);
/// How high the drums stand.
const RISER: f32 = 0.35;
/// How large a head is.
const BIG: f32 = 0.33;

/// What every part is doing: how fresh its last note is, 1 to 0, and how high
/// that note was, 0 to 1.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Notes {
    hit: [f32; 6],
    key: [f32; 6],
}

impl Notes {
    pub fn now() -> Notes {
        let mut n = Notes::default();
        for p in Part::ALL {
            if let Some((ago, key)) = sound::last_note(p) {
                // a horn is held for a while, everything else is struck
                let long = if p == Part::Horn { 0.7 } else { 0.32 };
                n.hit[p as usize] = (1.0 - ago.as_secs_f32() / long).max(0.0).powi(2);
                n.key[p as usize] = ((key as f32 - 28.0) / 64.0).clamp(0.0, 1.0);
            }
        }
        n
    }

    fn hit(&self, p: Part) -> f32 {
        self.hit[p as usize]
    }
}

/// Who has something to play.
pub fn wanted() -> [bool; 4] {
    let mut on = [false; 4];
    for m in sound::lineup().map(Member::of) {
        on[Member::ALL.iter().position(|x| *x == m).unwrap_or(0)] = true;
    }
    on
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// A round rod from `a` to `b`, `ra` and `rb` thick at its ends, open at `a`.
pub fn rod(out: &mut Vec<Tri>, a: V3, b: V3, (ra, rb): (f32, f32), sides: usize, ink: V3, cap: V3) {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let l = d.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-5);
    let d = d.map(|v| v / l);
    // two ways across it: any that is not along it will do for a start
    let start: V3 = if d[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let u = cross(start, d);
    let n = u.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-5);
    let u = u.map(|v| v / n);
    let v = cross(d, u);
    let rims = |i: usize| {
        let (s, c) = (i as f32 / sides as f32 * TAU).sin_cos();
        [(a, ra), (b, rb)].map(|(at, r)| [0, 1, 2].map(|k| at[k] + (u[k] * c + v[k] * s) * r))
    };
    let mut last = rims(0);
    for i in 0..sides {
        let next = rims(i + 1);
        let ([p, s], [q, r]) = (last, next);
        last = next;
        out.push(Tri { p: [p, q, r], ink, glow: false, solid: false });
        out.push(Tri { p: [p, r, s], ink, glow: false, solid: false });
        out.push(Tri { p: [b, s, r], ink: cap, glow: false, solid: false });
    }
}

/// A box around `at`, `half` as large each way.
pub fn block(out: &mut Vec<Tri>, at: V3, half: V3, ink: V3, top: V3) {
    let p = |x: f32, y: f32, z: f32| [at[0] + x * half[0], at[1] + y * half[1], at[2] + z * half[2]];
    let mut face = |a: V3, b: V3, c: V3, d: V3, ink: V3| {
        out.push(Tri { p: [a, b, c], ink, glow: false, solid: false });
        out.push(Tri { p: [a, c, d], ink, glow: false, solid: false });
    };
    for s in [-1.0, 1.0] {
        face(p(-1.0, -1.0, s), p(1.0, -1.0, s), p(1.0, 1.0, s), p(-1.0, 1.0, s), ink);
        face(p(s, -1.0, -1.0), p(s, -1.0, 1.0), p(s, 1.0, 1.0), p(s, 1.0, -1.0), ink);
    }
    face(p(-1.0, 1.0, -1.0), p(1.0, 1.0, -1.0), p(1.0, 1.0, 1.0), p(-1.0, 1.0, 1.0), top);
}

/// One of them with what they play, as `n` has them.
fn member(m: Member, n: &Notes) -> Vec<Tri> {
    let [well, gold, pink, ink, cyan, violet] =
        [paint::WELL, paint::WARN, paint::COPPER[1], paint::INK, paint::HI, paint::EDGE].map(rgb3);
    let skin = rgb3(paint::GOBLIN);
    let coal = lerp(well, violet, 0.28);
    let mut out = Vec::new();
    let hand = |out: &mut Vec<Tri>, at: V3| ball(out, at, [0.23; 3], (4, 6), -1.0, skin, false, |v| v);
    let hit = |p: Part| n.hit(p);
    let key = |p: Part| n.key[p as usize];

    // (what the head does, where it is, the coat, the crest)
    let (face, nod, at, coat, crest) = match m {
        Member::Drums => {
            let (kick, snare, metal) = (hit(Part::Kick), hit(Part::Snare), hit(Part::Cymbal));
            // the big one swells when it is struck
            let r = 0.86 + kick * 0.1;
            rod(&mut out, [0.0, 0.86, 0.75], [0.0, 0.86, 1.35], (r, r), 14, pink, lerp(ink, gold, kick * 0.8));
            rod(&mut out, [0.95, 0.95, 0.85], [0.95, 1.3, 0.85], (0.45, 0.45), 10, cyan, lerp(ink, gold, snare * 0.8));
            // the metal rocks on its stand
            let tip = metal * 0.28;
            rod(&mut out, [-1.15, 0.0, 0.7], [-1.15, 1.72, 0.7], (0.05, 0.05), 4, coal, coal);
            rod(&mut out, [-1.15, 1.72, 0.7], [-1.15 + tip * 0.1, 1.82, 0.7 + tip * 0.12], (0.62, 0.1), 12, gold, gold);
            for (side, struck, on) in [(1.0f32, snare, [0.95, 1.34, 0.85]), (-1.0, metal, [-1.0, 1.86, 0.75])] {
                // down on the note, and up again
                let grip = [side * 1.05, 2.0 - struck * 0.35, 1.0];
                let end = [on[0] + side * 0.25, on[1] + (1.0 - struck) * 1.5, on[2] + 0.35];
                rod(&mut out, grip, end, (0.1, 0.08), 4, ink, ink);
                hand(&mut out, grip);
            }
            let face = Face { gape: snare * 0.7, ears: [metal * 0.12, snare * 0.12], ..Face::default() };
            (face, kick * 0.3, [0.0, 2.55 - kick * 0.12, -0.15], pink, cyan)
        }
        Member::Strings => {
            let (h, k) = (hit(Part::Strings), key(Part::Strings));
            // held low, the neck up to the player's left
            let (body, neck) = ([-0.3, 1.2, 0.62], [1.55, 1.95, 0.55]);
            ball(&mut out, body, [0.62, 0.48, 0.16], (6, 10), -1.0, gold, false, |v| v);
            ball(&mut out, add(body, [-0.05, 0.0, 0.12]), [0.2, 0.2, 0.08], (4, 8), -1.0, well, false, |v| v);
            rod(&mut out, body, neck, (0.1, 0.08), 6, lerp(gold, well, 0.55), ink);
            block(&mut out, add(neck, [0.12, 0.05, 0.0]), [0.18, 0.12, 0.08], coal, coal);
            // the lower the note the further out the hand
            hand(&mut out, add(lerp(neck, body, 0.12 + k * 0.5), [0.0, 0.05, 0.12]));
            hand(&mut out, [-0.3, 1.62 - h * 0.7, 0.95]);
            let face = Face { gape: h * 0.35, look: (0.6, -0.3), ..Face::default() };
            (face, h * 0.34, [0.0, 2.55 + h * 0.1, 0.0], cyan, gold)
        }
        Member::Keys => {
            let (h, k) = (hit(Part::Keys), key(Part::Keys));
            block(&mut out, [0.0, 1.35, 0.95], [1.4, 0.12, 0.4], coal, lerp(ink, violet, 0.12));
            for i in 0..7 {
                block(&mut out, [-1.14 + i as f32 * 0.38, 1.5, 0.8], [0.08, 0.05, 0.2], well, well);
            }
            for s in [-1.0, 1.0] {
                block(&mut out, [s * 1.15, 0.62, 0.95], [0.09, 0.62, 0.22], violet, violet);
            }
            // the hand that is nearer plays the note
            let left = k < 0.5;
            let x = (k - 0.5) * 2.2;
            for (mine, rest) in [(left, -0.6), (!left, 0.6)] {
                let (x, y) = if mine { (rest + (x - rest) * h.sqrt(), 1.68 + (1.0 - h) * 0.3) } else { (rest, 1.98) };
                hand(&mut out, [x, y, 1.05]);
            }
            let face = Face { look: ((k - 0.5) * 1.4 * h.sqrt(), -0.7), ears: [h * 0.15; 2], ..Face::default() };
            (face, 0.12 + h * 0.16, [x * 0.12 * h, 2.55, 0.0], violet, pink)
        }
        Member::Horn => {
            let h = hit(Part::Horn);
            // up with the note, and down with the breath; to one side, so that
            // the face stays in sight
            let up = -0.6 + h * 0.95;
            let mouth = [-0.08, 2.18, 0.9];
            let along = |l: f32| add(mouth, [-up.cos() * l * 0.85, up.sin() * l, up.cos() * l * 0.53]);
            rod(&mut out, along(0.0), along(1.0), (0.09, 0.12), 6, gold, gold);
            rod(&mut out, along(1.0), along(1.55), (0.12, 0.46 + h * 0.08), 10, gold, lerp(well, gold, 0.25 + h * 0.5));
            hand(&mut out, add(along(0.4), [0.0, -0.14, 0.1]));
            hand(&mut out, add(along(0.8), [0.0, -0.16, 0.05]));
            let face = Face { shut: (h * 2.0).min(1.0), gape: 0.1, ears: [h * 0.25; 2], ..Face::default() };
            (face, -h * 0.28, [0.0, 2.55 + h * 0.08, 0.0], gold, violet)
        }
    };
    ball(&mut out, [0.0, 1.15, 0.0], [0.6, 0.85, 0.45], (6, 9), -1.0, lerp(coat, well, 0.35), false, |v| v);
    for s in [-1.0f32, 1.0] {
        ball(&mut out, [s * 0.36, 0.16, 0.18], [0.27, 0.18, 0.4], (4, 7), -1.0, coal, false, |v| v);
    }
    let nods = turned(0.0, nod, 0.0);
    out.extend(head(Mood::Idle, &face, &inks().crested(crest)).into_iter().map(|t| Tri { p: t.p.map(|v| add(nods(v), at)), ..t }));
    out
}

/// The band around `mid` on the floor, looking to `yaw`. `up` is how far each
/// of [`Member::ALL`] has come on.
pub fn band(mid: V3, yaw: f32, up: &[f32; 4], n: &Notes) -> Vec<Tri> {
    let mut out = Vec::new();
    let faces = turned(yaw, 0.0, 0.0);
    let place = |p: V3| add(mid, faces(p));
    for (m, up) in Member::ALL.into_iter().zip(*up).filter(|m| m.1 > 0.01) {
        let at = m.spot();
        // they come out of the floor with a turn
        let spin = turned((1.0 - up) * PI, 0.0, 0.0);
        if m == Member::Drums {
            let mut base = Vec::new();
            block(&mut base, [at[0], RISER * 0.5 * up, at[2]], [0.72, RISER * 0.5 * up, 0.62], rgb3(paint::PANEL2), rgb3(paint::EDGE));
            out.extend(base.into_iter().map(|t| Tri { p: t.p.map(place), ..t }));
        }
        out.extend(member(m, n).into_iter().map(|t| Tri {
            p: t.p.map(|v| place(add([at[0], at[1] * up, at[2]], spin(v).map(|c| c * BIG * up)))),
            ..t
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note moves whoever plays it, and nobody else.
    #[test]
    fn only_the_one_who_plays_moves() {
        let shape = |m: Member, n: &Notes| member(m, n).iter().flat_map(|t| t.p).flatten().collect::<Vec<f32>>();
        for p in Part::ALL {
            let mut n = Notes::default();
            (n.hit[p as usize], n.key[p as usize]) = (1.0, 0.8);
            for m in Member::ALL {
                let moved = shape(m, &n) != shape(m, &Notes::default());
                assert_eq!(moved, Member::of(p) == m, "{p:?} and {m:?}");
            }
        }
    }

    /// Nobody is there who has not come on, and nobody stands in the floor.
    #[test]
    fn they_come_on_one_by_one() {
        let n = Notes::default();
        assert!(band([0.0; 3], 0.0, &[0.0; 4], &n).is_empty());
        let some = band([0.0; 3], 0.0, &[1.0, 0.0, 0.0, 0.0], &n).len();
        let all = band([0.0; 3], 0.0, &[1.0; 4], &n);
        assert!(some > 100 && all.len() > some * 3);
        assert!(all.iter().flat_map(|t| t.p).all(|p| p[1] > -0.02 && p.iter().all(|v| v.is_finite())));
    }
}
