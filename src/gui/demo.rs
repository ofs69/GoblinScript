//! What the 3D in the window is drawn with: triangles into a small picture whose
//! pixels are then blown up whole, on the processor, in few and dithered shades
//! -- and the goblin, who is made of them.
//!
//! A picture is drawn when what it shows has changed, and at no other time.
//! [`wait`] runs for as long as it is on the screen.

use std::cell::RefCell;
use std::collections::HashMap;
use super::Instant;
use std::time::Duration;

use gpui::{canvas, div, fill, point, prelude::*, rgb, size, App, Bounds, Div, Pixels, Point, Task, Window};

use super::player::{self, Slot};
use super::skin::{paint, px, raw, zoom, Skin, GAP};
use super::Measured;

pub type V3 = [f32; 3];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mood {
    Idle,
    Work,
    Sleep,
    Cheer,
    Worry,
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-6);
    a.map(|v| v / l)
}
pub fn rgb3(c: u32) -> V3 {
    [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}
pub fn lerp(a: V3, b: V3, k: f32) -> V3 {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)
}

/// The order a 4×4 block of pixels lights up in, 0..1.
fn bayer(x: usize, y: usize) -> f32 {
    const M: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    (M[(y & 3) * 4 + (x & 3)] as f32 + 0.5) / 16.0
}

/// Grain: the same at the same place, and no pattern in it.
pub fn grain(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ h >> 12).wrapping_mul(0x297a_2d39);
    ((h ^ h >> 15) & 0xffff) as f32 / 65535.0
}

/// A light level in few steps, the step in between dithered.
pub fn steps(v: f32, n: f32, x: usize, y: usize) -> f32 {
    (v * n + bayer(x, y)).floor() / n
}

/// A colour as the window wants it: blue, green, red and nothing let through.
pub fn pack(c: V3) -> u32 {
    debug_assert!(c.iter().all(|v| v.is_finite()));
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as i32 as u32);
    u32::from_le_bytes([b as u8, g as u8, r as u8, 255])
}

/// A picture, or a part of one: `at` is where the part lies in the `whole`, so
/// that a pixel comes out the same in either.
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub at: (usize, usize),
    pub whole: (usize, usize),
    pub px: Vec<u32>,
    pub z: Vec<f32>,
    /// The first row something stands in, and the one after the last.
    used: (usize, usize),
}

#[derive(Clone, Copy)]
pub struct Tri {
    pub p: [V3; 3],
    pub ink: V3,
    /// Shines by itself, whatever the light does.
    pub glow: bool,
    /// Of a closed body, wound so that its far side can be told: that is never
    /// seen, and not drawn.
    pub solid: bool,
}

impl Frame {
    pub fn new(w: usize, h: usize, bg: V3) -> Frame {
        Frame::part((0, 0, w, h), (w, h), bg)
    }

    /// The part `(x, y, w, h)` of a picture as large as `whole`.
    pub fn part((x, y, w, h): (usize, usize, usize, usize), whole: (usize, usize), bg: V3) -> Frame {
        Frame { w, h, at: (x, y), whole, px: vec![pack(bg); w * h], z: vec![f32::MAX; w * h], used: (h, 0) }
    }

    /// A copy of a part of it.
    pub fn cut(&self, (x, y, w, h): (usize, usize, usize, usize)) -> Frame {
        let rows = (0..h).map(|r| (y - self.at.1 + r) * self.w + x - self.at.0);
        let (mut px, mut z) = (Vec::with_capacity(w * h), Vec::with_capacity(w * h));
        for i in rows {
            px.extend_from_slice(&self.px[i..i + w]);
            z.extend_from_slice(&self.z[i..i + w]);
        }
        let row = |r: usize| (r + self.at.1).saturating_sub(y).min(h);
        let used = if self.used.0 < self.used.1 { (row(self.used.0), row(self.used.1)) } else { (h, 0) };
        Frame { w, h, at: (x, y), whole: self.whole, px, z, used }
    }

    /// Fill it row by row, on several cores where there is enough of it. `f`
    /// gets the place of a row in the whole picture, and the row.
    pub fn rows(&mut self, f: impl Fn(usize, &mut [u32]) + Sync) {
        let (w, y0) = (self.w, self.at.1);
        let share = if w * self.h < 40_000 { self.h } else { self.h.div_ceil(4) }.max(1);
        std::thread::scope(|s| {
            for (n, part) in self.px.chunks_mut(share * w).enumerate() {
                let f = &f;
                let mut work = move || part.chunks_exact_mut(w).enumerate().for_each(|(y, row)| f(y0 + n * share + y, row));
                // the last one is done here
                if (n + 1) * share >= self.h { work() } else { drop(s.spawn(work)) }
            }
        });
    }

    /// One triangle, already turned to face the viewer at `z = -eye`.
    pub fn tri(&mut self, t: &Tri, eye: f32, scale: f32, mid: (f32, f32)) {
        let at = t.p.map(|p| {
            let d = (eye - p[2]).max(0.05);
            (mid.0 + p[0] / d * scale - self.at.0 as f32, mid.1 - p[1] / d * scale - self.at.1 as f32, d)
        });
        let area = (at[1].0 - at[0].0) * (at[2].1 - at[0].1) - (at[2].0 - at[0].0) * (at[1].1 - at[0].1);
        if area.abs() < 1e-3 || t.solid && area > 0.0 {
            return;
        }
        // the pixels whose middle may be inside, with a little to spare for what
        // the edges are out by
        let from = |a: f32, b: f32, c: f32| (a.min(b).min(c) + 0.49).max(0.0) as usize;
        let to = |a: f32, b: f32, c: f32, m: usize| ((a.max(b).max(c) + 0.51).max(0.0) as usize).min(m);
        let (x0, x1) = (from(at[0].0, at[1].0, at[2].0), to(at[0].0, at[1].0, at[2].0, self.w));
        let (y0, y1) = (from(at[0].1, at[1].1, at[2].1), to(at[0].1, at[1].1, at[2].1, self.h));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // most of them are smaller than a pixel or two, and many are hidden:
        // light falls on those that are seen
        let mut light = None;
        let mut inks = [None; 16];
        let turn = area.signum();
        let edge = [(1, 2), (2, 0), (0, 1)].map(|(a, b)| (at[a].0, at[a].1, at[b].0 - at[a].0, at[b].1 - at[a].1));
        for y in y0..y1 {
            let fy = y as f32 + 0.5;
            let rise = edge.map(|(_, ay, dx, _)| dx * (fy - ay));
            let row = y * self.w;
            let mut inside = false;
            for x in x0..x1 {
                let fx = x as f32 + 0.5;
                let side = |i: usize| rise[i] - (fx - edge[i].0) * edge[i].3;
                let (u, v, w) = (side(0), side(1), side(2));
                if u * turn < 0.0 || v * turn < 0.0 || w * turn < 0.0 {
                    if inside {
                        break;
                    }
                    continue;
                }
                inside = true;
                let d = u / area * at[0].2 + v / area * at[1].2 + w / area * at[2].2;
                let i = row + x;
                if d < self.z[i] {
                    self.z[i] = d;
                    let (x, y) = (x + self.at.0, y + self.at.1);
                    // the dither knows sixteen places, and so does its ink
                    self.px[i] = *inks[(y & 3) * 4 + (x & 3)].get_or_insert_with(|| light.get_or_insert_with(|| Light::on(t)).ink(t.ink, x, y));
                    self.used = (self.used.0.min(row / self.w), self.used.1.max(row / self.w + 1));
                }
            }
        }
    }

    /// A dark line around everything that stands in front of the backdrop.
    pub fn outline(&mut self, ink: V3) {
        let (w, ink) = (self.w, pack(ink));
        let solid = |z: f32| z != f32::MAX;
        for y in self.used.0.saturating_sub(1)..(self.used.1 + 1).min(self.h) {
            let i = y * w;
            let row = &self.z[i..i + w];
            let over = y.checked_sub(1).map(|_| &self.z[i - w..i]);
            let under = self.z.get(i + w..i + 2 * w);
            for x in 0..w {
                let by = |r: Option<&[f32]>| r.is_some_and(|r| solid(r[x]));
                if !solid(row[x]) && (x > 0 && solid(row[x - 1]) || x + 1 < w && solid(row[x + 1]) || by(over) || by(under)) {
                    self.px[i + x] = ink;
                }
            }
        }
    }

    /// Stars in the upper `rows`, `t` along their way past the viewer, over what
    /// is `under` them. None is where that is nothing: something is before it.
    pub fn stars(&mut self, ink: V3, t: f32, rows: usize, under: impl Fn(usize, usize) -> Option<V3>) {
        // two may meet in one place
        let mut lit: Vec<(usize, V3)> = Vec::with_capacity(90);
        for (x, y, k) in sky(self.whole, t).filter(|s| s.1 < rows) {
            if let (Some(c), Some(r)) = (x.checked_sub(self.at.0).filter(|x| *x < self.w), y.checked_sub(self.at.1).filter(|y| *y < self.h)) {
                let i = r * self.w + c;
                let Some(old) = lit.iter().rev().find(|l| l.0 == i).map_or_else(|| under(x, y), |l| Some(l.1)) else { continue };
                let new = lerp(old, ink, k);
                self.px[i] = pack(new);
                lit.push((i, new));
            }
        }
    }

    /// Blown up `k` times, as the window wants it.
    pub fn blown(&self, k: usize) -> (Vec<u8>, usize, usize) {
        let (w, h) = (self.w * k, self.h * k);
        // written once, in order, and never filled with anything else before
        let mut out = Vec::with_capacity(w * h * 4);
        let mut line = vec![0u8; w * 4];
        for row in self.px.chunks_exact(self.w) {
            for (c, to) in row.iter().zip(line.chunks_exact_mut(k * 4)) {
                let c = c.to_ne_bytes();
                to.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&c));
            }
            (0..k).for_each(|_| out.extend_from_slice(&line));
        }
        (out, w, h)
    }
}

/// How the lamps light a triangle: from the front, along its edge, and as a
/// highlight.
struct Light {
    lit: f32,
    rim: f32,
    shine: f32,
}

impl Light {
    fn on(t: &Tri) -> Light {
        if t.glow {
            return Light { lit: 1.0, rim: 0.0, shine: 0.0 };
        }
        let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
        // both sides of a triangle are lit: ears are thin
        let towards = if n[2] < 0.0 { n.map(|v| -v) } else { n };
        Light {
            lit: 0.2 + 1.0 * dot(towards, unit([-0.45, 0.75, 0.75])).max(0.0),
            // a second lamp, behind it, draws the outline of what turns away
            rim: (1.0 - towards[2]).powi(3) * 0.5,
            shine: dot(towards, unit([-0.25, 0.45, 1.0])).max(0.0).powi(18) * 0.55,
        }
    }

    fn ink(&self, ink: V3, x: usize, y: usize) -> u32 {
        let c = lerp(ink.map(|c| c * steps(self.lit, 8.0, x, y)), rgb3(paint::HI), steps(self.rim, 6.0, x, y).min(1.0));
        pack(lerp(c, [1.0; 3], steps(self.shine, 4.0, x, y)))
    }
}

/// The stars that are in a picture this large, `t` along their way past the
/// viewer: where, and how bright.
fn sky(whole: (usize, usize), t: f32) -> impl Iterator<Item = (usize, usize, f32)> {
    let mut seed = 0x2545_f491u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    (0..90).filter_map(move |_| {
        let (x, y, z0) = (next() * 2.0 - 1.0, next() * 2.0 - 1.0, next());
        let z = 1.0 - (z0 + t * 0.12).fract();
        let (sx, sy) = (x / (z + 0.08) * 0.35 + 0.5, y / (z + 0.08) * 0.35 + 0.5);
        let seen = (0.0..1.0).contains(&sx) && (0.0..1.0).contains(&sy);
        seen.then(|| ((sx * whole.0 as f32) as usize, (sy * whole.1 as f32) as usize, ((1.0 - z) * 0.9 * 4.0).ceil() / 4.0))
    })
}

/// The night sky along row `y`, which is `up` of the way from the horizon to
/// where it is dark. It comes again every four pixels.
pub fn night(up: f32, y: usize) -> [V3; 4] {
    [0, 1, 2, 3].map(|x| {
        let k = steps(up.clamp(0.0, 1.0), 14.0, x, y).min(1.0);
        let i = paint::NIGHT.iter().rposition(|n| n.0 <= k).unwrap_or(0).min(paint::NIGHT.len() - 2);
        let ((a, from), (b, to)) = (paint::NIGHT[i], paint::NIGHT[i + 1]);
        lerp(rgb3(from), rgb3(to), (k - a) / (b - a))
    })
}

/// The moon in a picture: where its middle is, how large it is, and how much of
/// it is lit, from new to full.
#[derive(Clone, Copy)]
pub struct Moon {
    pub at: (f32, f32),
    pub r: f32,
    pub lit: f32,
}

/// Its seas: where they are on it, and how large.
const SEAS: [(f32, f32, f32); 6] = [(-0.4, -0.32, 0.34), (-0.12, -0.5, 0.2), (-0.52, 0.12, 0.26), (0.42, -0.28, 0.13), (0.22, 0.5, 0.2), (0.4, 0.42, 0.13)];

impl Moon {
    /// How far its light reaches around it, in radii.
    const HALO: f32 = 1.7;

    fn from(&self, x: usize, y: usize) -> (f32, f32) {
        ((x as f32 + 0.5 - self.at.0) / self.r, (y as f32 + 0.5 - self.at.1) / self.r)
    }

    pub fn hides(&self, x: usize, y: usize) -> bool {
        let (mx, my) = self.from(x, y);
        mx * mx + my * my < 1.0
    }

    /// The pixels of row `y` it changes.
    pub fn reach(&self, y: usize) -> (usize, usize) {
        let my = self.from(0, y).1;
        let half = ((1.0 + Self::HALO).powi(2) - my * my).max(0.0).sqrt() * self.r;
        ((self.at.0 - half).max(0.0) as usize, (self.at.0 + half).max(0.0) as usize)
    }

    /// What is seen of it, or of its light, over the sky `under` it.
    pub fn over(&self, under: V3, x: usize, y: usize) -> V3 {
        let [bright, shade, dark, halo, _] = paint::MOON.map(rgb3);
        let (mx, my) = self.from(x, y);
        let d = (mx * mx + my * my).sqrt();
        if d >= 1.0 {
            let k = (1.0 - (d - 1.0) / Self::HALO).max(0.0);
            return lerp(under, halo, steps(k * k * 0.45 * (0.25 + 0.75 * self.lit), 14.0, x, y).min(1.0));
        }
        let sea = SEAS.iter().any(|(sx, sy, r)| (mx - sx).powi(2) + (my - sy).powi(2) < r * r);
        let face = lerp(shade, bright, (0.75 + mx * 0.35 - my * 0.2 - if sea { 0.55 } else { 0.0 }).clamp(0.0, 1.0));
        // it fills from the right, and is never quite new
        let edge = (0.82 - 1.94 * self.lit) * (1.0 - my * my).max(0.0).sqrt();
        lerp(dark, face, steps(((mx - edge) / 0.12 + 0.5).clamp(0.0, 1.0), 4.0, x, y).min(1.0))
    }
}

// --------------------------------------------------------------------------
// the goblin
// --------------------------------------------------------------------------

pub fn ball(out: &mut Vec<Tri>, at: V3, r: V3, (rings, sides): (usize, usize), from: f32, ink: V3, glow: bool, bend: fn(V3) -> V3) {
    let around: Vec<(f32, f32)> = (0..=sides).map(|j| (j as f32 / sides as f32 * std::f32::consts::TAU).sin_cos()).collect();
    let ring = |i: usize| {
        // from the top down to `from`, which is -1 for a whole ball
        let y = 1.0 - (1.0 - from) * i as f32 / rings as f32;
        let a = y.clamp(-1.0, 1.0).acos();
        (a.sin(), a.cos())
    };
    let row = |(wide, y): (f32, f32)| -> Vec<V3> {
        let at = |(s, c): &(f32, f32)| {
            let v = bend([wide * s, y, wide * c]);
            [at[0] + v[0] * r[0], at[1] + v[1] * r[1], at[2] + v[2] * r[2]]
        };
        around.iter().map(at).collect()
    };
    let solid = from <= -1.0;
    let mut above = row(ring(0));
    for i in 1..=rings {
        let below = row(ring(i));
        for j in 0..sides {
            let (a, b, c, d) = (above[j], below[j], below[j + 1], above[j + 1]);
            out.push(Tri { p: [a, b, c], ink, glow, solid });
            out.push(Tri { p: [a, c, d], ink, glow, solid });
        }
        above = below;
    }
}

pub fn cone(out: &mut Vec<Tri>, base: [V3; 4], tip: V3, ink: V3) {
    for i in 0..4 {
        out.push(Tri { p: [base[i], base[(i + 1) % 4], tip], ink, glow: false, solid: false });
    }
}

pub struct Inks {
    skin: V3,
    dark: V3,
    white: V3,
    black: V3,
    crest: V3,
    mouth: V3,
}

/// What his face does on top of his mood.
#[derive(Clone, Copy, Default, Debug)]
pub struct Face {
    /// Where he looks, -1 to 1 to his viewer's right and up.
    pub look: (f32, f32),
    /// How far his eyes are shut.
    pub shut: f32,
    /// How far each ear is raised, the left one first.
    pub ears: [f32; 2],
    /// How far his mouth is open beyond what is usual.
    pub gape: f32,
}

impl Inks {
    /// Somebody else, by the colour of the hair.
    pub fn crested(self, crest: V3) -> Inks {
        Inks { crest, ..self }
    }
}

pub fn head(mood: Mood, face: &Face, c: &Inks) -> Vec<Tri> {
    let mut m = Vec::new();
    let same = |v: V3| v;
    // a skull that narrows to a chin
    ball(&mut m, [0.0; 3], [1.0, 0.9, 0.88], (8, 12), -1.0, c.skin, false, |v| {
        let k = if v[1] < 0.0 { 1.0 - 0.32 * v[1] * v[1] } else { 1.0 };
        [v[0] * k, v[1], v[2] * k]
    });
    let flap = match mood {
        Mood::Cheer => 0.18,
        Mood::Worry | Mood::Sleep => -0.45,
        _ => 0.04,
    };
    for (s, ear) in [(-1.0f32, face.ears[0]), (1.0, face.ears[1])] {
        let flap = flap + ear;
        let tip = [s * 2.15, 0.5 + flap, -0.35];
        let base = [[s * 0.8, 0.5, -0.1], [s * 0.86, 0.12, 0.3], [s * 0.84, -0.28, -0.05], [s * 0.8, 0.1, -0.35]];
        cone(&mut m, base, tip, c.skin);
        m.push(Tri { p: [[s * 1.0, 0.34, 0.16], [s * 1.0, -0.06, 0.18], [s * 1.75, 0.38 + flap * 0.8, -0.1]], ink: c.dark, glow: false, solid: false });
        let shut = mood == Mood::Sleep || face.shut > 0.7;
        let wide = if mood == Mood::Worry { 0.32 } else { 0.27 };
        let tall = if shut { 0.05 } else { wide * (1.0 - face.shut) };
        ball(&mut m, [s * 0.38, 0.08, 0.78], [0.28, tall, 0.22], (5, 8), -1.0, if shut { c.dark } else { c.white }, false, same);
        if !shut {
            let (x, y) = (face.look.0 * 0.12, face.look.1 * 0.1);
            ball(&mut m, [s * 0.38 + x, 0.07 + y, 0.98 - x.abs() * 0.3], [0.1, 0.13f32.min(tall), 0.07], (4, 6), -1.0, c.black, true, same);
        }
        // brows say most of it
        let (inner, outer) = match mood {
            Mood::Worry => (0.52, 0.36),
            Mood::Work => (0.3, 0.46),
            _ => (0.42, 0.44),
        };
        let brow = [[s * 0.14, inner, 1.02], [s * 0.66, outer, 0.86], [s * 0.66, outer + 0.1, 0.84], [s * 0.14, inner + 0.1, 1.0]];
        m.push(Tri { p: [brow[0], brow[1], brow[2]], ink: c.dark, glow: false, solid: false });
        m.push(Tri { p: [brow[0], brow[2], brow[3]], ink: c.dark, glow: false, solid: false });
        // a fang on either side
        m.push(Tri { p: [[s * 0.2, -0.4, 0.86], [s * 0.34, -0.4, 0.8], [s * 0.27, -0.22, 0.9]], ink: c.white, glow: false, solid: false });
    }
    cone(&mut m, [[-0.17, 0.0, 0.78], [0.0, 0.2, 0.8], [0.17, 0.0, 0.78], [0.0, -0.16, 0.8]], [0.0, -0.12, 1.42], c.skin);
    let gape = match mood {
        Mood::Cheer => 0.17,
        _ => 0.05,
    } + face.gape * 0.14;
    ball(&mut m, [0.0, -0.42, 0.7], [0.4, gape, 0.14], (4, 10), -1.0, c.mouth, false, same);
    // a crest from the brow to the neck, which hangs when he sleeps, each lock
    // leaning further back than the one before it
    let limp = if mood == Mood::Sleep { 0.35 } else { 0.0 };
    for i in 0..5 {
        let at = |a: f32, out: f32| [0.0, 0.9 * out * a.cos(), -0.88 * out * a.sin()];
        let a = -0.55 + i as f32 * 0.48;
        let (front, back) = (at(a - 0.3, 0.94), at(a + 0.3, 0.94));
        let mid = at(a, 0.94);
        let mut tip = at(a + 0.3 + limp, [1.66, 1.86, 1.9, 1.76, 1.5][i] - limp);
        tip[0] += limp * 0.9;
        cone(&mut m, [front, [0.21, mid[1], mid[2]], back, [-0.21, mid[1], mid[2]]], tip, c.crest);
    }
    m
}

pub fn turn(p: V3, yaw: f32, pitch: f32, roll: f32) -> V3 {
    turned(yaw, pitch, roll)(p)
}

/// The same for many points.
pub fn turned(yaw: f32, pitch: f32, roll: f32) -> impl Fn(V3) -> V3 {
    let [(rs, rc), (ys, yc), (ps, pc)] = [roll, yaw, pitch].map(f32::sin_cos);
    move |[x, y, z]| {
        let (x, y) = (x * rc - y * rs, x * rs + y * rc);
        let (x, z) = (x * yc + z * ys, z * yc - x * ys);
        [x, y * pc - z * ps, y * ps + z * pc]
    }
}

pub fn inks() -> Inks {
    let [bg, skin, pink, ink] =
        [paint::WELL, paint::GOBLIN, paint::COPPER[1], paint::INK].map(rgb3);
    Inks {
        skin,
        dark: lerp(skin, bg, 0.62),
        white: lerp(ink, [1.0; 3], 0.6),
        black: lerp(bg, [0.0; 3], 0.6),
        crest: pink,
        mouth: lerp(pink, bg, 0.55),
    }
}

fn portrait(f: &mut Frame, mood: Mood, close: bool) {
    let (w, h) = (f.w as f32, f.h as f32);
    let moon = Moon { at: (w * 0.86, h * 0.22), r: h * 0.12, lit: 1.0 };
    let up = |y: usize| 1.0 - y as f32 / h;
    f.rows(|y, row| {
        let sky = night(up(y), y);
        for (x, px) in row.iter_mut().enumerate() {
            *px = pack(moon.over(sky[x & 3], x, y));
        }
    });
    f.stars(rgb3(paint::INK), 0.0, f.h, |x, y| (!moon.hides(x, y)).then(|| moon.over(night(up(y), y)[x & 3], x, y)));
    let (yaw, pitch, roll) = match mood {
        _ if close => (-0.24, 0.26, -0.18),
        Mood::Worry => (0.16, 0.12, 0.0),
        Mood::Sleep => (0.35, 0.38, 0.14),
        _ => (0.4, 0.1, 0.0),
    };
    let tilt = turned(yaw, pitch, roll);
    let (face, eye, scale, mid) = if close {
        // Lean into a wide lens, looking up at whoever turned the scene off.
        let face = Face { look: (0.12, 0.94), ..Face::default() };
        (face, 3.5, (h * 1.82).min(w * 0.88), (w * 0.53, h * 0.53))
    } else {
        (Face::default(), 5.0, (h * 1.62).min(w * 0.98), (w / 2.0, h * 0.53))
    };
    for tri in head(mood, &face, &inks()) {
        f.tri(&Tri { p: tri.p.map(&tilt), ..tri }, eye, scale, mid);
    }
    if close {
        f.outline([0.0; 3]);
    }
}

// --------------------------------------------------------------------------
// on the window
// --------------------------------------------------------------------------

#[derive(Default)]
struct Reel {
    slot: Slot,
    drawn: Option<((usize, usize), Mood)>,
}

thread_local! {
    /// One picture per place it is shown in.
    static REELS: RefCell<HashMap<&'static str, Reel>> = RefCell::default();
}

/// The goblin in a frame of his own, as large as he is given room for.
pub fn show(id: &'static str, mood: Mood) -> Div {
    picture(id, mood, false)
}

/// One still under the list, with the caption in the window's language.
pub(super) fn poster(sk: &Skin) -> impl IntoElement {
    let caption = |x: f32, y: f32, ink| {
        sk.bold(sk.text(crate::t!("root.no3d"))).absolute().left(px(x)).top(px(4.0 + y)).w_full()
            .text_center().text_size(px(40.0)).line_height(px(46.0)).text_color(ink)
    };
    picture("no-3d", Mood::Worry, true).measured("no-3d").relative().mt(px(GAP)).flex_1().min_h_0()
        .children([(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)].map(|(x, y)| caption(x, y, sk.shade)))
        .child(caption(0.0, 0.0, rgb(0xffffff)))
}

fn picture(id: &'static str, mood: Mood, close: bool) -> Div {
    let paint = move |b: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let s = window.scale_factor();
        // pixels one can see, and a whole number of the display's
        let k = ((2.0 * zoom() * s).round() as usize).max(2);
        let dims = ((f32::from(b.size.width) * s) as usize / k, (f32::from(b.size.height) * s) as usize / k);
        if dims.0 < 8 || dims.1 < 8 {
            return;
        }
        let img = REELS.with_borrow_mut(|reels| {
            let r = reels.entry(id).or_default();
            if r.drawn != Some((dims, mood)) {
                let mut f = Frame::new(dims.0, dims.1, rgb3(paint::WELL));
                portrait(&mut f, mood, close);
                let (px, w, h) = f.blown(k);
                r.slot.put(player::picture(px, w, h), window);
                r.drawn = Some((dims, mood));
            }
            r.slot.0.clone()
        });
        if let Some(img) = img {
            let want = size(raw((dims.0 * k) as f32 / s), raw((dims.1 * k) as f32 / s));
            let snap = |v: Pixels| raw((f32::from(v) * s).round() / s);
            player::paint(window, Bounds::new(point(snap(b.origin.x), snap(b.origin.y)), want), img);
        }
    };
    div().overflow_hidden().child(canvas(|_, _, _| {}, paint).size_full())
}

// --------------------------------------------------------------------------
// the name, and how far something is
// --------------------------------------------------------------------------

/// The name in pixels, a letter to a row and `#` for ink. It is lettered that way
/// in the bar and, a block to a pixel, where it stands in the scene.
pub const NAME: [[&str; 7]; 12] = [
    [".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".####"],
    [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    ["####.", "#...#", "#...#", "####.", "#...#", "#...#", "####."],
    ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
    ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "#####"],
    ["#...#", "##..#", "##..#", "#.#.#", "#..##", "#..##", "#...#"],
    [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
    [".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."],
    ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
    ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "#####"],
    ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."],
    ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
];

/// How many dots of it there are each way.
const COLS: usize = NAME.len() * 6 - 1;
const ROWS: usize = NAME[0].len();

thread_local! {
    /// The name as it was drawn last, and for where: it is hundreds of dots, and
    /// the window is drawn again with every move of the scene.
    static LOGO: RefCell<(Option<(Point<Pixels>, Pixels, f32)>, Slot)> = RefCell::default();
}

/// Where the window puts an edge: on which of the display's pixels.
fn edge(v: f32, s: f32) -> f32 {
    (v * s - 0.5).ceil()
}

/// The name from `at` on, in dots of `dot`: its pixels, and how many there are
/// each way. That goes by where the last dot of its shadow ends and not by the
/// place the layout gave it, which is rounded and may be a pixel short.
fn lettering(at: (f32, f32), dot: f32, s: f32) -> (Vec<u32>, usize, usize) {
    let col = |k: f32| (edge(at.0 + dot * k, s) - edge(at.0, s)) as usize;
    let row = |k: f32| (edge(at.1 + dot * k, s) - edge(at.1, s)) as usize;
    let (w, h) = (col(COLS as f32 + 0.5), row(ROWS as f32 + 0.5));
    let mut all = vec![0; w * h];
    for (pass, off) in [(0, 0.5), (1, 0.0)] {
        for (i, rows) in NAME.iter().enumerate() {
            for (y, dots) in rows.iter().enumerate() {
                let ink = 0xff00_0000 | if pass == 0 { paint::COPPER[0] } else { paint::CHROME[y] };
                let y = y as f32 + off;
                for (x, _) in dots.bytes().enumerate().filter(|c| c.1 == b'#') {
                    let x = (i * 6 + x) as f32 + off;
                    (row(y)..row(y + 1.0)).for_each(|r| all[r * w + col(x)..r * w + col(x + 1.0)].fill(ink));
                }
            }
        }
    }
    (all, w, h)
}

/// The name in chrome: a sky, a horizon and the ground under it on the face of
/// every letter.
pub fn logo() -> impl IntoElement {
    // two to the grid: letters 14 high, on whole pixels at every size
    let dot = px(2.0);
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, _| {
            let s = window.scale_factor();
            let of = (b.origin, dot, s);
            let from = (f32::from(b.origin.x), f32::from(b.origin.y));
            let img = LOGO.with_borrow_mut(|(was, slot)| {
                if *was != Some(of) {
                    let (all, w, h) = lettering(from, f32::from(dot), s);
                    let all = all.into_iter().flat_map(u32::to_le_bytes).collect();
                    slot.put(super::player::picture(all, w, h), window);
                    *was = Some(of);
                }
                slot.0.clone()
            });
            if let Some(img) = img {
                let (at, dims) = (point(raw(edge(from.0, s) / s), raw(edge(from.1, s) / s)), img.size(0));
                let len = |v: gpui::DevicePixels| raw(i32::from(v) as f32 / s);
                super::player::paint(window, Bounds::new(at, size(len(dims.width), len(dims.height))), img);
            }
        },
    )
    .flex_none()
    .w(dot * (COLS as f32))
    .h(dot * (ROWS as f32))
}

/// How far something has got, as one copper bar.
pub fn bar(sk: &Skin, frac: f32) -> impl IntoElement {
    let (ground, edge, frac) = (sk.shade, sk.edge, frac.clamp(0.0, 1.0));
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, _| {
            window.paint_quad(gpui::quad(b, px(super::skin::ROUND), ground, raw(1.0), edge, Default::default()));
            let b = b.inset(raw(1.0));
            let h = b.size.height / paint::COPPER.len() as f32;
            for (i, c) in paint::COPPER.iter().enumerate() {
                let at = point(b.origin.x, b.origin.y + h * i as f32);
                window.paint_quad(fill(Bounds::new(at, size(b.size.width * frac, h)), rgb(*c)));
            }
        },
    )
    .w_full()
    .h(px(12.0))
}

/// How often a wait moves on: in steps, like a row of lamps.
const TICK: Duration = Duration::from_millis(60);

thread_local! {
    /// When each wait came on the screen and was last seen there.
    static WAITS: RefCell<HashMap<&'static str, (Instant, Instant)>> = RefCell::default();
    /// The one alarm of the window, and what it is set to.
    static ALARM: RefCell<Option<(Instant, Task<()>)>> = const { RefCell::new(None) };
}

#[cfg(feature = "ui-lab")]
pub(super) fn lab_reset() {
    WAITS.with_borrow_mut(|w| w.clear());
    ALARM.with_borrow_mut(|a| *a = None);
    REELS.with_borrow_mut(|r| r.clear());
    LOGO.with_borrow_mut(|l| *l = Default::default());
}

/// Draw the window again after `t`. Of several who ask the earliest is heard:
/// the others are on the screen as well, and ask again when it is drawn.
pub fn again(t: Duration, window: &mut Window, cx: &mut App) {
    let due = Instant::now() + t;
    ALARM.with_borrow_mut(|a| {
        if a.as_ref().is_some_and(|a| a.0 <= due) {
            return;
        }
        let rings = window.spawn(cx, async move |cx| {
            cx.background_executor().timer(t).await;
            // it is over before anybody who is drawn next asks for another
            ALARM.with_borrow_mut(|a| {
                if let Some(a) = a {
                    a.0 = Instant::now() + Duration::from_secs(3600);
                }
            });
            let _ = cx.update(|window, _| window.refresh());
        });
        *a = Some((due, rings));
    });
}

/// How brightly lamp `i` of `n` burns at `step`: a light that runs to the end
/// and back, with its tail behind it.
fn lamp(i: usize, n: usize, step: usize) -> f32 {
    const TAIL: usize = 6;
    let round = 2 * n.max(2) - 2;
    let at = |step: usize| {
        let k = step % round;
        if k < n { k } else { round - k }
    };
    (0..TAIL).find(|back| at(step + round * TAIL - back) == i).map_or(0.0, |back| 1.0 - back as f32 / TAIL as f32)
}

/// Something is being waited for that cannot say how far it is: copper lamps
/// in the groove a [`bar`] fills, with a light running along them. It shows
/// after `patience`, so what is quick does not flash. It stands still for whoever wants
/// no motion, and in a window nobody is in.
pub fn wait(id: &'static str, patience: Duration, sk: &Skin, cx: &App) -> impl IntoElement + use<> {
    let (ground, edge, still) = (sk.shade, sk.edge, cx.reduce_motion());
    let gap = sk.snap(raw(2.0));
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            let now = Instant::now();
            let up = WAITS.with_borrow_mut(|w| {
                let e = w.entry(id).or_insert((now, now));
                // away for a while: it is another wait
                if e.1.elapsed() > TICK * 8 {
                    e.0 = now;
                }
                e.1 = now;
                now - e.0
            });
            let still = still || (!cfg!(feature = "ui-lab") && !window.is_window_active());
            if !still || up < patience {
                again(TICK, window, cx);
            }
            if up < patience {
                return;
            }
            window.paint_quad(gpui::quad(b, px(super::skin::ROUND), ground, raw(1.0), edge, Default::default()));
            let b = b.inset(gap);
            let n = ((f32::from(b.size.width) / 10.0) as usize).max(3);
            // Only neighbours need a gap. The end lamps have the same inset.
            let wide = (b.size.width + gap) / n as f32;
            let h = b.size.height / paint::COPPER.len() as f32;
            let step = if still { n / 2 + 3 } else { (up.as_millis() / TICK.as_millis()) as usize };
            for i in 0..n {
                let k = 0.13 + 0.87 * lamp(i, n, step);
                for (row, c) in paint::COPPER.iter().enumerate() {
                    let c = lerp(rgb3(paint::WELL), rgb3(*c), k);
                    let at = point(b.origin.x + wide * i as f32, b.origin.y + h * row as f32);
                    window.paint_quad(fill(Bounds::new(at, size(wide - gap, h)), gpui::Rgba { r: c[0], g: c[1], b: c[2], a: 1.0 }));
                }
            }
        },
    )
    .w_full()
    .h(px(12.0))
}

/// The same in the middle of a picture that is not there yet.
pub fn awaited(id: &'static str, sk: &Skin, cx: &App) -> Div {
    div().absolute().inset_0().flex().items_center().justify_center()
        .child(div().w(px(160.0)).child(wait(id, Duration::from_millis(250), sk, cx)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The light goes to both ends and never leaves the row dark.
    #[test]
    fn a_wait_runs_there_and_back() {
        for n in [3, 7, 40] {
            let head = |step: usize| (0..n).position(|i| lamp(i, n, step) == 1.0);
            let path: Vec<_> = (0..2 * n - 1).map(|s| head(s).expect("a light")).collect();
            assert_eq!((path[0], path[n - 1], path[2 * n - 2]), (0, n - 1, 0));
            assert!(path.windows(2).all(|w| w[0].abs_diff(w[1]) == 1), "{path:?}");
        }
    }

    /// The name comes out whole at every size, on every scaling a display has,
    /// wherever the bar puts it: also where a dot is no whole number of pixels
    /// and the layout rounds the place it gets down.
    #[test]
    fn the_name_fits_its_picture_at_every_size() {
        let mut bad = Vec::new();
        for z in [0.75].into_iter().chain(super::super::skin::ZOOMS) {
            for s in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5] {
                let dot = 2.0 * z;
                // on whole pixels of the display, as the layout has it
                let snap = |v: f32| (v * s - 0.5).ceil() / s;
                for at in (0..40).map(|i| (snap(i as f32 * 0.7), snap(i as f32 * 0.3))) {
                    let whole = std::panic::catch_unwind(|| {
                        let (all, w, h) = lettering(at, dot, s);
                        let inked = |x: usize, y: usize| all[y * w + x] != 0;
                        // the name ends in a T, whose arm is the last thing on the
                        // right, and stands on its shadow; it starts with a G
                        assert!((0..h).any(|y| inked(w - 1, y)) && (0..w).any(|x| inked(x, h - 1)));
                        assert!((0..h).any(|y| inked(0, y)) && !inked(0, 0) && !inked(0, h - 1));
                    });
                    if whole.is_err() && bad.last() != Some(&(z, s)) {
                        bad.push((z, s));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "size and scaling: {bad:?}");
    }

    const MOODS: [Mood; 5] = [Mood::Idle, Mood::Work, Mood::Sleep, Mood::Cheer, Mood::Worry];

    /// He is there, in the middle, in every mood and at the size of a thumb.
    #[test]
    fn the_goblin_shows_up_in_every_mood() {
        for m in MOODS {
            for (w, h) in [(320, 180), (48, 32)] {
                let mut f = Frame::new(w, h, [0.0; 3]);
                portrait(&mut f, m, false);
                let drawn = f.z.iter().filter(|z| **z < f32::MAX).count();
                assert!(drawn > w * h / 10, "only {drawn} of {} pixels", w * h);
                assert!(drawn < w * h, "he fills the frame");
            }
        }
    }

    /// A frame has to fit well inside its tick on a slow machine.
    #[test]
    fn a_frame_is_quick() {
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let mut f = Frame::new(320, 180, [0.0; 3]);
            portrait(&mut f, Mood::Work, false);
            std::hint::black_box(f.blown(3));
        }
        let each = t.elapsed() / 5;
        assert!(each < std::time::Duration::from_millis(if cfg!(debug_assertions) { 400 } else { 12 }), "{each:?}");
    }

    #[test]
    fn a_blown_up_pixel_is_a_square() {
        let mut f = Frame::new(2, 1, [0.0; 3]);
        f.px[1] = pack([1.0; 3]);
        let (px, w, h) = f.blown(2);
        assert_eq!((w, h, px.len()), (4, 2, 32));
        assert_eq!((px[0], px[8], px[16], px[24]), (0, 255, 0, 255));
    }
}
