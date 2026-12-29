//! The scene behind Videos and Queue: a script as a row of towers with a goblin
//! on them, on a chequered floor under the moon.
//!
//! A tower is a stretch of the video, lit as high as the script is busy there,
//! like a level meter. The strokes themselves are for the lines (`trace.rs`,
//! the bench): in a script of any length they come by the thousand, and at the
//! size of this scene thousands of anything are noise.
//!
//! It is a picture of what is going on, and it moves when that changes: another
//! video, another state, a row of what the models look at, the mouse the goblin
//! keeps an eye on. It is one world and never starts over. From script to script
//! only the towers change; from one kind of thing to another the camera and the
//! goblin go on from where they are, once the cursor has come to rest. Every few seconds he does something of his own accord, a
//! [`Whim`], and while there is music he dances and the band plays. Between two
//! moves the picture stands still and is not drawn again.
//!
//! While the app works, so does he, whatever the scene is about (`toil.rs`). The
//! moon is as full as the work is done, see [`work`]. When a draft ends he cheers
//! under fireworks or stands in the dark, and while nothing goes on without an
//! answer he asks for it now and then, see [`tell`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use super::Instant;
use std::time::Duration;

use gpui::{canvas, point, size, App, Bounds, Canvas, DispatchPhase, EntityId, MouseMoveEvent, Pixels, Point, RenderImage, Styled, Task, Window};

use super::band::{self, Notes};
use super::bench::heat;
use super::chief::{self, Key};
use super::demo::{grain, lerp, night, pack, rgb3, steps, turn, turned, Face, Frame, Mood, Moon, Tri, V3};
use super::player::{self, Slot};
use super::skin::{paint, px, raw, zoom, SIDE};
use super::toil::{Runner, Toil, Work};
use crate::style::{level_at, Action};
use crate::{sound, viz};

/// How long a move takes, and a whole ride.
const CUT: Duration = Duration::from_millis(1100);
const RIDE: Duration = Duration::from_millis(7000);
/// How long something else has to stay before the camera turns to it, so that
/// walking through a list of all sorts does not swing it about.
const REST: Duration = Duration::from_millis(220);
/// How long the towers take to come up or go down, in seconds.
const RISE: f32 = 0.9;
/// How many towers a script is, and the least one stands for.
const TOWERS: usize = 44;
const LEAST_MS: f64 = 1500.0;
/// How high the busiest one is, and how high one of the lamps in it.
const HIGH: f32 = 2.4;
const LAMP: f32 = 0.2;

/// What the scene is about.
#[derive(Clone)]
pub enum Act {
    /// Nobody's script: the goblin himself.
    Goblin(Mood),
    /// A script, and whoever rides it.
    Script(Arc<Vec<Action>>),
    /// What the models look at right now.
    Seeing,
    /// The name slams down as tall as a house, and throws the goblin on top.
    Name,
}

/// The same thing to show is the same number.
fn sign(act: &Act) -> (u8, usize) {
    match act {
        Act::Goblin(m) => (0, *m as usize),
        Act::Script(a) => (1, Arc::as_ptr(a) as usize),
        Act::Seeing => (2, 0),
        Act::Name => (3, 0),
    }
}

/// What he does when nobody asked for anything.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Whim {
    Blink,
    /// One ear.
    Twitch,
    /// To one side and to the other.
    Glance,
    Hop,
    Spin,
    Nod,
    /// Deeply, in his sleep.
    Breathe,
    /// Along the towers and back.
    Run,
    /// An itch behind one ear.
    Scratch,
    Stretch,
    Shrug,
    Wave,
    /// With a foot.
    Tap,
    Shiver,
    Peek,
}

impl Whim {
    /// The poses of it, for one he does with more than his face.
    fn keys(self) -> &'static [Key] {
        match self {
            Whim::Scratch => &chief::SCRATCH,
            Whim::Stretch => &chief::STRETCH,
            Whim::Shrug => &chief::SHRUG,
            Whim::Wave => &chief::WAVE,
            Whim::Tap => &chief::TAP,
            Whim::Shiver => &chief::SHIVER,
            Whim::Peek => &chief::PEEK,
            _ => &[],
        }
    }

    fn long(self) -> Duration {
        Duration::from_millis(match self {
            Whim::Blink => 260,
            Whim::Twitch => 520,
            Whim::Glance => 1900,
            Whim::Hop => 700,
            Whim::Spin => 1100,
            Whim::Nod => 1300,
            Whim::Breathe => 3000,
            Whim::Run => 9000,
            _ => (self.keys().len() as u64 + 1) * chief::TICK_MS,
        })
    }

    /// The `n`th for this act, and how long he waits before it.
    fn next(act: &Act, n: u32) -> (Whim, Duration) {
        use Whim::*;
        let of = |all: &[Whim]| all[n as usize % all.len()];
        // no two waits alike, or it ticks
        let odd = (n.wrapping_mul(0x9e37_79b1) >> 16) as u64 % 1000;
        let (whim, wait) = match act {
            Act::Goblin(Mood::Sleep) => (Breathe, 3500),
            Act::Goblin(Mood::Work) | Act::Seeing => (of(&[Nod, Blink, Scratch, Glance, Peek, Blink, Nod, Twitch, Tap]), 1000),
            Act::Goblin(Mood::Worry) => (of(&[Glance, Shrug, Blink, Shiver, Twitch, Blink]), 1400),
            // he has his hands full
            Act::Name => (Blink, 1000),
            Act::Goblin(Mood::Cheer) => (of(&[Hop, Blink, Spin, Wave, Hop, Twitch, Stretch, Blink]), 1000),
            Act::Goblin(Mood::Idle) => (of(&[Blink, Wave, Glance, Tap, Blink, Hop, Stretch, Twitch, Scratch, Glance, Spin, Shrug, Blink, Peek]), 1800),
            Act::Script(_) => (of(&[Blink, Wave, Glance, Hop, Blink, Scratch, Run]), 1800),
        };
        (whim, Duration::from_millis(wait + odd * 2))
    }
}

/// How he holds himself: his face, and what is added to where he stands.
#[derive(Clone, Copy)]
struct Pose {
    face: Face,
    up: f32,
    spin: f32,
    nod: f32,
    /// How far along a run.
    run: Option<f32>,
    body: Key,
}

impl Default for Pose {
    fn default() -> Pose {
        Pose { face: Face::default(), up: 0.0, spin: 0.0, nod: 0.0, run: None, body: chief::STAND }
    }
}

impl Pose {
    fn of(whim: Option<(Whim, f32)>, look: (f32, f32)) -> Pose {
        let mut p = Pose { face: Face { look, ..Face::default() }, ..Pose::default() };
        let Some((whim, k)) = whim else { return p };
        // there and back once
        let arc = (k * std::f32::consts::PI).sin().max(0.0);
        match whim {
            Whim::Blink => p.face.shut = arc,
            Whim::Twitch => p.face.ears[usize::from(look.0 > 0.0)] = arc * 0.35 * (k * 25.0).cos(),
            Whim::Glance => {
                let side = (k * std::f32::consts::TAU).sin() * 1.3;
                p.face.look = (look.0 * (1.0 - arc) + side.clamp(-1.0, 1.0), look.1 * (1.0 - arc));
            }
            Whim::Hop => {
                p.up = arc * 0.55;
                p.face.ears = [-arc * 0.3; 2];
                p.face.gape = arc;
            }
            Whim::Spin => {
                p.spin = ease(k) * std::f32::consts::TAU;
                p.up = arc * 0.25;
                p.face.ears = [arc * 0.25; 2];
            }
            Whim::Nod => p.nod = (k * std::f32::consts::TAU * 2.0).sin().max(0.0) * 0.28,
            Whim::Breathe => {
                p.up = arc * 0.12;
                p.nod = -arc * 0.10;
                p.face.gape = arc * 0.5;
            }
            Whim::Run => (p.run, p.body) = (Some(k), chief::run(k)),
            _ => p.body = chief::gesture(whim.keys(), k),
        }
        p
    }

    fn working(mut self, work: &Work) -> Pose {
        if work.k > 0.0 {
            self.body = self.body.to(&work.key(), work.k);
        }
        self
    }

    /// `k` of the way into his dance.
    fn dancing(mut self, tick: f32, k: f32) -> Pose {
        if k > 0.0 {
            self.body = self.body.to(&chief::dance(tick), k);
        }
        self
    }
}

/// How busy every stretch of a script is: how high its tower, 0 to 1, and how
/// fast it moves there, in positions a second.
type Track = Vec<(f32, f32)>;

/// The whole of a script. A tower is as high as its stretch is busy beside the
/// busiest one, so that a slow script has its ups and downs as well; how fast
/// it is on the whole is in the colours.
fn track(a: &[Action]) -> Track {
    let end = a.last().map_or(0.0, |a| a.at as f64).max(1.0);
    let step = end / TOWERS as f64;
    // a stroke or two is no stretch: in a short clip neighbours share some
    let reach = step.max(LEAST_MS.min(end)) / 2.0;
    // how far it has gone by each vertex
    let mut gone = Vec::with_capacity(a.len());
    let mut sum = 0.0;
    for (i, x) in a.iter().enumerate() {
        sum += if i > 0 { (x.pos - a[i - 1].pos).abs() as f64 } else { 0.0 };
        gone.push(sum);
    }
    let by = |t: f64| {
        let i = a.partition_point(|x| (x.at as f64) <= t);
        if i == 0 { 0.0 } else { gone[i - 1] + (level_at(a, t) - a[i - 1].pos as f64).abs() }
    };
    let speeds: Vec<f64> = (0..TOWERS)
        .map(|i| {
            let mid = (i as f64 + 0.5) * step;
            let (from, to) = ((mid - reach).max(0.0), (mid + reach).min(end));
            (by(to) - by(from)) / ((to - from) / 1000.0).max(1e-3)
        })
        .collect();
    // one wild moment does not make the rest of it flat
    let mut order = speeds.clone();
    order.sort_by(f64::total_cmp);
    let top = order[TOWERS * 95 / 100].max(40.0);
    speeds.iter().map(|v| ((v / top).min(1.0) as f32, *v as f32)).collect()
}

/// Bring the towers `near`er to those of another script. Whether they are on
/// their way still.
fn follow(shown: &mut Track, to: &Track, near: f32) -> bool {
    let far = |a: &(f32, f32), b: &(f32, f32)| (a.0 - b.0).abs() > 0.02 || (a.1 - b.1).abs() > 4.0;
    if near >= 1.0 || shown.len() != to.len() || !shown.iter().zip(to).any(|(a, b)| far(a, b)) {
        shown.clone_from(to);
        return false;
    }
    for (a, b) in shown.iter_mut().zip(to) {
        *a = (a.0 + (b.0 - a.0) * near, a.1 + (b.1 - a.1) * near);
    }
    true
}

/// Where the towers stand: past the viewer from left to right and off into the
/// distance, in a long bend.
fn ground(k: f32) -> (f32, f32) {
    (-5.7 + k * 12.6, -5.2 - 6.6 * k * k + (k * 7.5).sin() * 0.7)
}

/// Who looks, from where: `yaw` to the right, `pitch` down.
#[derive(Clone, Copy, PartialEq)]
struct Eye {
    at: V3,
    yaw: f32,
    pitch: f32,
}

impl Eye {
    fn see(&self, p: V3) -> V3 {
        self.view()(p)
    }
    /// The same for many points.
    fn view(&self) -> impl Fn(V3) -> V3 {
        let (at, to) = (self.at, turned(self.yaw, self.pitch, 0.0));
        move |p| to([p[0] - at[0], p[1] - at[1], p[2] - at[2]])
    }
    fn blend(&self, to: &Eye, k: f32) -> Eye {
        Eye { at: lerp(self.at, to.at, k), yaw: self.yaw + (to.yaw - self.yaw) * k, pitch: self.pitch + (to.pitch - self.pitch) * k }
    }
}

/// Slow at both ends, and there at the end.
fn ease(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * k * (k * (k * 6.0 - 15.0) + 10.0)
}

/// Which way the moon is from everywhere, and how large it looks a step in front
/// of the eye.
const MOON: V3 = [0.62, 0.118, -1.0];
const ROUND: f32 = 0.088;

/// The sky over the floor. `far` is where the two meet.
struct Sky {
    far: f32,
    scale: f32,
    /// Not when it is behind whoever looks.
    moon: Option<Moon>,
}

impl Sky {
    fn row(&self, y: usize) -> [V3; 4] {
        night((self.far - (y as f32 + 0.5)) / self.scale / 0.62, y)
    }

    /// What a star shines through, if there is one to be seen.
    fn at(&self, x: usize, y: usize) -> Option<V3> {
        let c = self.row(y)[x & 3];
        match &self.moon {
            Some(m) if m.hides(x, y) => None,
            Some(m) => Some(m.over(c, x, y)),
            None => Some(c),
        }
    }
}

/// Which way a tile is, for a place on the floor in tiles.
fn whole(v: f32) -> i32 {
    let i = v as i32;
    i - i32::from(i as f32 > v)
}

/// Sky and floor, a row at a time: along one of them only the place on the floor
/// changes, and the dither comes again every four pixels. The moon, `lit` that
/// much, has its light on the floor under it.
fn world(f: &mut Frame, eye: &Eye, scale: f32, mid: (f32, f32), lit: f32) -> Sky {
    let ([dark, light], glow, path) = (paint::FLOOR.map(rgb3), rgb3(paint::NIGHT[0].1), rgb3(paint::MOON[4]));
    let far = mid.1 - eye.pitch.tan() * scale;
    let to = turned(eye.yaw, eye.pitch, 0.0)(MOON);
    let moon = (to[2] < -0.1).then(|| Moon { at: (mid.0 - to[0] / to[2] * scale, mid.1 + to[1] / to[2] * scale), r: ROUND * scale, lit });
    let sky = Sky { far, scale, moon };
    let (sy, cy) = eye.yaw.sin_cos();
    let (sp, cp) = eye.pitch.sin_cos();
    let x0 = f.at.0;
    f.rows(|y, row| {
        let fy = y as f32 + 0.5;
        let up = far - fy;
        if up >= 0.0 {
            let c = sky.row(y);
            let inks = c.map(pack);
            let near = moon.map_or((0, 0), |m| m.reach(y));
            for (x, px) in (x0..).zip(row) {
                *px = match &moon {
                    Some(m) if x >= near.0 && x < near.1 => pack(m.over(c[x & 3], x, y)),
                    _ => inks[x & 3],
                };
            }
            return;
        }
        // from a pixel back to the floor under it
        let d = (mid.1 - fy) / scale;
        let (dy, dz) = (d * cp - sp, -d * sp - cp);
        let t = eye.at[1] / (-dy).max(1e-4);
        let near = (1.1 / (1.0 + t * 0.05)).clamp(0.0, 1.0);
        let down = -up / scale;
        let shine = (1.0 - down / 0.2).max(0.0).powi(2) * 0.6;
        let tiles = [near * 0.12, near * 0.8].map(|lit| {
            [0, 1, 2, 3].map(|x| lerp(lerp(dark, light, steps(lit, 9.0, x, y).min(1.0)), glow, steps(shine, 7.0, x, y).min(1.0)))
        });
        let inks = tiles.map(|t| t.map(pack));
        // its light comes towards whoever looks, wider and fainter on the way
        let (wide, faint) = ((0.07 + down * 0.22) * scale, (1.0 - down / 0.6).max(0.0) * (0.2 + 0.8 * lit));
        let lane = moon.map_or(f32::MAX, |m| m.at.0);
        for (x, px) in (x0..).zip(row) {
            let d = (x as f32 + 0.5 - mid.0) / scale;
            let (dx, dz) = (d * cy - dz * sy, dz * cy + d * sy);
            let (wx, wz) = (eye.at[0] + dx * t, eye.at[2] + dz * t);
            let odd = (whole(wx / 1.6) ^ whole(wz / 1.6)) & 1 == 0;
            let odd = usize::from(odd);
            let on = 1.0 - (x as f32 + 0.5 - lane).abs() / wide;
            *px = if on > 0.0 {
                pack(lerp(tiles[odd][x & 3], path, steps(on * faint * [0.22, 0.5][odd], 12.0, x, y).min(1.0)))
            } else {
                inks[odd][x & 3]
            };
        }
    });
    sky
}

/// The dark something `big` across leaves on the floor under it.
fn shadow(f: &mut Frame, eye: &Eye, at: V3, big: f32, scale: f32, mid: (f32, f32)) {
    let rim = |i: usize| {
        let a = i as f32 / 16.0 * std::f32::consts::TAU;
        [at[0] - 0.35 * big + a.sin() * big * 1.25, 0.01, at[2] + a.cos() * big * 0.9]
    };
    for i in 0..16 {
        put(f, eye, [[at[0] - 0.35 * big, 0.01, at[2]], rim(i), rim(i + 1)], [0.0; 3], true, scale, mid);
    }
}

/// A piece with everything that lies behind the viewer left out.
fn put(f: &mut Frame, eye: &Eye, p: [V3; 3], ink: V3, glow: bool, scale: f32, mid: (f32, f32)) {
    let p = p.map(|p| eye.see(p));
    if p.iter().all(|p| p[2] < -0.25) {
        f.tri(&Tri { p, ink, glow, solid: false }, 0.0, scale, mid);
    }
}

/// How high a tower is, in whole lamps: one is always lit, so that a break is
/// still a place to stand on.
fn lamps(level: f32) -> usize {
    ((level * HIGH / LAMP).round() as usize).max(1)
}

fn towers(f: &mut Frame, eye: &Eye, tr: &Track, grown: f32, scale: f32, mid: (f32, f32)) {
    let [dark, bright] = [paint::WELL, paint::INK].map(rgb3);
    let spot = |k: f32, side: f32| {
        let ((x0, z0), (x1, z1)) = (ground(k), ground(k + 0.01));
        let (dx, dz) = (x1 - x0, z1 - z0);
        let l = (dx * dx + dz * dz).sqrt().max(1e-4);
        move |y: f32| [x0 - dz / l * side, y, z0 + dx / l * side]
    };
    for (i, (level, speed)) in tr.iter().enumerate() {
        let k = |v: f32| (i as f32 + v) / TOWERS as f32;
        // the near ones come up first
        let up = ease(grown * 2.2 - k(0.0) * 1.2);
        let n = (lamps(*level) as f32 * up).ceil() as usize;
        let mist = k(0.0) * 0.25;
        // the four corners, once around
        let feet = [spot(k(0.08), -0.5), spot(k(0.08), 0.5), spot(k(0.86), 0.5), spot(k(0.86), -0.5)];
        let quad = |f: &mut Frame, p: [V3; 4], ink: V3| {
            put(f, eye, [p[0], p[1], p[2]], ink, true, scale, mid);
            put(f, eye, [p[0], p[2], p[3]], ink, true, scale, mid);
        };
        // the sides that look at the viewer; the others are behind them
        let seen = [0, 1, 2, 3].map(|s| {
            let (a, b) = (feet[s](0.0), feet[(s + 1) % 4](0.0));
            (b[0] - a[0]) * (eye.at[2] - a[2]) - (b[2] - a[2]) * (eye.at[0] - a[0]) > 0.0
        });
        let foot = 0.05;
        for lamp in 0..n {
            // as a level meter: each lamp in the colour of the speed it stands
            // for, so the top of a tower says how fast that stretch is
            let of = *speed * (lamp + 1) as f32 / lamps(*level) as f32;
            let c = heat(of as f64);
            let ink = lerp([c.r, c.g, c.b], dark, mist);
            let (y0, y1) = (foot + lamp as f32 * LAMP, foot + (lamp as f32 + 0.72) * LAMP);
            let gap = foot + (lamp + 1) as f32 * LAMP;
            for s in (0..4).filter(|s| seen[*s]) {
                let (a, b) = (feet[s], feet[(s + 1) % 4]);
                // the two long sides, and the ends in their own shade
                let shade = [0.45, 0.12, 0.45, 0.5][s];
                quad(f, [a(y0), b(y0), b(y1), a(y1)], lerp(ink, dark, shade));
                quad(f, [a(y1), b(y1), b(gap), a(gap)], lerp(ink, dark, 0.86));
            }
            if lamp + 1 == n {
                quad(f, feet.map(|p| p(gap)), lerp(ink, bright, 0.55));
            }
        }
    }
}

/// How high one stands at `k`, and which way the row points there. Between two
/// towers it is a step, taken quickly.
fn on(tr: &Track, k: f32) -> (V3, f32) {
    let f = (k.clamp(0.0, 1.0) * TOWERS as f32 - 0.5).clamp(0.0, (TOWERS - 1) as f32);
    let i = (f as usize).min(TOWERS - 2);
    let [a, b] = [tr[i], tr[i + 1]].map(|t| 0.05 + lamps(t.0) as f32 * LAMP);
    let over = f - i as f32;
    let step = ease((over - 0.3) / 0.4);
    // and in a hop, or he would walk through the edge
    let hop = (step * std::f32::consts::PI).sin() * (0.10 + (b - a).abs() * 0.25);
    let ((x0, z0), (x1, z1)) = (ground(k), ground((k + 0.01).min(1.01)));
    ([x0, a + (b - a) * step + hop, z0], (x1 - x0).atan2(-(z1 - z0)))
}

/// Where the chief stands, how large his head is, which way he faces, and how he
/// holds his head besides.
#[derive(Clone, Copy)]
struct Spot {
    at: V3,
    big: f32,
    yaw: f32,
    neck: (f32, f32, f32),
}

impl Spot {
    /// On the way to another place, in a leap if it is far, and turning the
    /// shorter way around.
    fn blend(&self, to: &Spot, k: f32) -> Spot {
        use std::f32::consts::{PI, TAU};
        let mix = |a: f32, b: f32| a + (b - a) * k;
        let far = (0..3).map(|i| (to.at[i] - self.at[i]).powi(2)).sum::<f32>().sqrt();
        let mut at = lerp(self.at, to.at, k);
        at[1] += (k * PI).sin() * far.min(3.0) * 0.3;
        let turn = (to.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
        let neck = (mix(self.neck.0, to.neck.0), mix(self.neck.1, to.neck.1), mix(self.neck.2, to.neck.2));
        Spot { at, big: mix(self.big, to.big), yaw: self.yaw + turn * k, neck }
    }
}

/// Where everybody is: who looks, the goblin, the band and which way it faces,
/// and how much of the free place's width the picture takes for its scale.
#[derive(Clone, Copy)]
struct View {
    eye: Eye,
    him: Spot,
    band: (V3, f32),
    wide: f32,
}

impl View {
    fn blend(&self, to: &View, k: f32) -> View {
        View {
            eye: self.eye.blend(&to.eye, k),
            him: self.him.blend(&to.him, k),
            band: (lerp(self.band.0, to.band.0, k), self.band.1 + (to.band.1 - self.band.1) * k),
            wide: self.wide + (to.wide - self.wide) * k,
        }
    }

    /// Where the very first look comes from.
    fn afar() -> View {
        View {
            eye: Eye { at: [0.0, 1.9, 6.2], yaw: 0.5, pitch: 0.10 },
            him: Spot { at: [0.0, 0.0, -5.0], big: 0.75, yaw: 2.6, neck: (0.0, 0.0, 0.0) },
            band: ([5.0, 0.0, -8.0], -0.5),
            wide: 0.85,
        }
    }
}

/// The whole of the row fits, the others are not as wide.
fn wide(act: &Act) -> f32 {
    if matches!(act, Act::Script(_)) { 0.45 } else { 0.85 }
}

/// The chief somewhere in the world as `eye` sees him.
fn goblin(eye: &Eye, mood: Mood, pose: &Pose, on: Spot) -> Vec<Tri> {
    placed(eye, chief::chief(mood, &pose.face, &pose.body, on.neck), on, *pose)
}

/// Something made around where he stands, as `eye` sees it there.
fn placed(eye: &Eye, mut these: Vec<Tri>, on: Spot, pose: Pose) -> Vec<Tri> {
    let (see, faces) = (eye.view(), turned(on.yaw + pose.spin, 0.0, 0.0));
    for t in &mut these {
        t.p = t.p.map(|v| {
            let v = faces(v);
            see([on.at[0] + v[0] * on.big, on.at[1] + pose.up + v[1] * on.big, on.at[2] + v[2] * on.big])
        });
    }
    these.retain(|t| t.p.iter().all(|p| p[2] < -0.25));
    these
}

type Part = (usize, usize, usize, usize);

/// The part of a picture in which `these` and `those` are, with room for their
/// outline: the corner on a multiple of four, as the dither wants it.
fn around(these: &[Tri], those: &[V3], (w, h): (usize, usize), scale: f32, mid: (f32, f32)) -> Option<Part> {
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for p in these.iter().flat_map(|t| t.p).chain(those.iter().copied()) {
        let d = (-p[2]).max(0.05);
        let (x, y) = (mid.0 + p[0] / d * scale, mid.1 - p[1] / d * scale);
        (lo, hi) = ((lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y)));
    }
    let from = |v: f32| (v - 3.0).max(0.0) as usize & !3;
    let to = |v: f32, m: usize| ((v + 4.0).max(0.0) as usize).min(m);
    let (x, y) = (from(lo.0), from(lo.1));
    let (w, h) = (to(hi.0, w).checked_sub(x)?, to(hi.1, h).checked_sub(y)?);
    (w > 0 && h > 0).then_some((x, y, w, h))
}

/// Where he is on a run, and which way he faces: out along the row, about at
/// the end of it, and back to where he sits.
fn running(tr: &Track, k: f32, home: f32) -> (f32, f32) {
    let out = k < 0.5;
    let far = ease(if out { k * 2.0 } else { 2.0 - k * 2.0 });
    let seat = SEAT + (0.9 - SEAT) * far;
    let (_, yaw) = on(tr, seat);
    let (there, back) = (std::f32::consts::PI - yaw, -yaw);
    let about = |k: f32, at: f32| ease((k - at) / 0.07 + 0.5);
    let face = home + (there - home) * about(k, 0.035) + (back - there) * about(k, 0.5) + (home - back) * about(k, 0.965);
    (seat, face)
}

/// A pixel of the name, and how far away it stands.
const BLOCK: f32 = 0.25;
const NAME_Z: f32 = -7.6;
/// How high its first line is over the second, and its upper edge.
const SHELF: f32 = 8.4 * BLOCK;
const ROOF: f32 = SHELF + 7.0 * BLOCK;

/// The splash, in seconds from its start. The letters of the first line come
/// down, so far apart, and take so long.
const FIRST: f32 = 0.08;
const APART: f32 = 0.06;
const FALL: f32 = 0.2;
const FROM: f32 = 8.0;
/// The one the goblin rides down.
const HIS: usize = 3;
/// The second line bursts out of the floor under them, and he comes down again.
pub const BURST: f32 = 0.74;
pub const TOP: f32 = BURST + 0.68;
/// When everything has come to rest, and how long it all takes to fly apart.
const RESTS: f32 = TOP + 0.95;
const BREAKS: f32 = 0.9;

/// How far a letter of the first line is over its place, or nothing before it
/// is on its way.
fn falling(i: usize, secs: f32) -> Option<f32> {
    let k = (secs - FIRST - i as f32 * APART) / FALL;
    (k >= 0.0).then(|| FROM * (1.0 - k.min(1.0).powi(2)))
}

/// When a letter hits the floor.
pub const fn hits(i: usize) -> f32 {
    FIRST + i as f32 * APART + FALL
}

/// How far the second line is up: past its height, and back to it.
fn lifted(secs: f32) -> f32 {
    let k = ((secs - BURST) / 0.24).clamp(0.0, 1.0) - 1.0;
    if secs <= BURST { 0.0 } else { 1.0 + 2.9 * k.powi(3) + 1.9 * k.powi(2) }
}

/// How hard the ground shakes.
fn quake(secs: f32) -> f32 {
    let one = |at: f32, hard: f32| if secs < at { 0.0 } else { hard * (-(secs - at) * 9.0).exp() };
    (0..6).map(|i| one(hits(i), 0.05)).sum::<f32>() + one(BURST, 0.26) + one(TOP, 0.10)
}

/// Where the goblin is over the floor, how far around himself, and how he holds
/// himself.
fn thrown(secs: f32) -> (f32, f32, Key) {
    if secs < BURST {
        return (falling(HIS, secs).unwrap_or(FROM) + 7.0 * BLOCK, 0.0, chief::HANDS_UP);
    }
    let k = ((secs - BURST) / (TOP - BURST)).min(1.0);
    let from = 7.0 * BLOCK;
    // on the letter for as long as it is the faster one
    let up = (from + (ROOF - from) * (k * 4.0).min(1.0) + 0.8 * 4.0 * k * (1.0 - k)).max(from + lifted(secs) * SHELF);
    // on his feet, and into his knees
    let sink = (((secs - TOP) / 0.3).clamp(0.0, 1.0) * std::f32::consts::PI).sin();
    (up, ease(k) * 2.0 * std::f32::consts::TAU, chief::HANDS_UP.to(&chief::STAND, sink * 0.8))
}

/// A number between 0 and 1 for every number.
fn odd(n: usize) -> f32 {
    grain(n, 77)
}

/// A bit of something in the air, square to whoever looks.
fn bit(f: &mut Frame, eye: &Eye, at: V3, half: f32, ink: V3, scale: f32, mid: (f32, f32)) {
    let [x, y, z] = at;
    let p = [[x - half, y - half, z], [x + half, y - half, z], [x + half, y + half, z], [x - half, y + half, z]];
    put(f, eye, [p[0], p[1], p[2]], ink, true, scale, mid);
    put(f, eye, [p[0], p[2], p[3]], ink, true, scale, mid);
}

/// What is knocked out of the floor by the letters, thrown up by the second
/// line, and shot off to both sides when he has landed.
fn sparks(f: &mut Frame, eye: &Eye, secs: f32, scale: f32, mid: (f32, f32)) {
    const LIVES: f32 = 0.95;
    let mut burst = |at: f32, from: V3, wide: f32, n: usize, up: f32, out: f32, inks: &[u32]| {
        let t = secs - at;
        if !(0.0..LIVES).contains(&t) {
            return;
        }
        for i in 0..n {
            let r = |k: usize| odd(i * 4 + k + (at * 1000.0) as usize * 131);
            let side = r(0) * 2.0 - 1.0;
            let y = from[1] + up * (0.5 + 0.5 * r(1)) * t - 6.5 * t * t;
            let p = [from[0] + side * (wide + out * t), y.max(0.05), from[2] + 0.4 + (r(2) * 4.5 - 0.5) * t];
            bit(f, eye, p, 0.10 * (1.0 - t / LIVES) + 0.015, rgb3(inks[i % inks.len()]), scale, mid);
        }
    };
    for i in 0..6 {
        burst(hits(i), [(i as f32 * 6.0 - 15.0) * BLOCK, 0.0, NAME_Z], 0.6, 12, 3.4, 1.6, &[paint::EDGE, paint::HI_BRIGHT, paint::PANEL2]);
    }
    burst(BURST, [0.0, 0.0, NAME_Z], 4.2, 120, 8.5, 2.5, &paint::CHROME);
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        // one after the other, so that they are not each other's mirror
        burst(TOP + i as f32 * 0.05, [side * 5.0, 0.0, NAME_Z], 0.1, 70, 8.0, 1.5, &paint::COPPER);
    }
}

/// How long the fireworks are when nothing else is to be done, and when the
/// next video waits. The last rocket has burnt out by then.
const PARTY: f32 = 7.0;
const TOAST: f32 = 4.2;
const RISES: f32 = 0.65;
const BURNS: f32 = 1.25;

/// Rockets over the horizon, `secs` into all of it, which is so `long`.
fn fireworks(f: &mut Frame, eye: &Eye, (secs, long): (f32, f32), scale: f32, mid: (f32, f32)) {
    const APART: f32 = 0.42;
    const SPARKS: usize = 44;
    let inks = [paint::CHROME[1], paint::COPPER[2], paint::HI, paint::RIVAL, paint::WARN].map(rgb3);
    let white = rgb3(paint::INK);
    let many = ((long - RISES - BURNS) / APART) as usize + 1;
    for n in 0..many {
        let t = secs - n as f32 * APART;
        if !(0.0..RISES + BURNS).contains(&t) {
            continue;
        }
        let r = |k: usize| odd(n * 16 + k + 9000);
        // from one side to the other in turns, in what sky the lists leave
        let x = (if n % 2 == 0 { -1.0 } else { 1.0 }) * (0.6 + 5.4 * r(0)) - 0.8;
        let top = [x, eye.at[1] + 0.9 + 1.0 * r(1), -10.5 - 1.5 * r(2)];
        if t < RISES {
            let k = |t: f32| 1.0 - (1.0 - (t / RISES).clamp(0.0, 1.0)).powi(2);
            for i in 0..5 {
                let t = t - i as f32 * 0.03;
                if t > 0.0 {
                    bit(f, eye, [x + (1.0 - k(t)) * 0.5 * (r(3) - 0.5), top[1] * k(t), top[2]], 0.08 - i as f32 * 0.012, lerp(white, inks[4], i as f32 / 5.0), scale, mid);
                }
            }
            continue;
        }
        let t = t - RISES;
        let ink = inks[(r(4) * 5.0) as usize % 5];
        let wide = 1.15 + 0.5 * r(5);
        for i in 0..SPARKS {
            let way = i as f32 * 2.399_963;
            // a ball of them, seen from the front
            let out = ((i as f32 + 0.5) / SPARKS as f32).sqrt() * wide;
            for tail in 0..3 {
                let t = t - tail as f32 * 0.05;
                if t < 0.0 {
                    continue;
                }
                let k = 1.0 - (-t * 4.2).exp();
                let p = [top[0] + way.cos() * out * k, (top[1] + way.sin() * out * k - 0.75 * t * t).max(0.03), top[2]];
                let fade = 1.0 - t / BURNS;
                // some of them twinkle at the end
                let on = fade > 0.45 || odd(i * 7 + (t * 24.0) as usize) < 0.6;
                if on && fade > 0.0 {
                    bit(f, eye, p, (0.1 - tail as f32 * 0.024) * (0.35 + 0.65 * fade), lerp(ink, white, (1.0 - t * 5.0).max(0.0)), scale, mid);
                }
            }
        }
    }
}

/// The name, a block to a pixel, `secs` into the splash and `broke` seconds
/// after it began to fly apart.
fn name(f: &mut Frame, eye: &Eye, (secs, broke): (f32, f32), scale: f32, mid: (f32, f32)) {
    let [dark, side, bright] = [paint::WELL, paint::COPPER[0], paint::INK].map(rgb3);
    for (i, rows) in super::demo::NAME.iter().enumerate() {
        let (foot, tall) = if i < 6 {
            let Some(off) = falling(i, secs) else { continue };
            (lifted(secs) * SHELF + off, 1.0)
        } else {
            (0.0, lifted(secs))
        };
        if tall < 0.01 {
            continue;
        }
        let left = ((i % 6) as f32 * 6.0 - 17.5) * BLOCK;
        let (front, back) = (NAME_Z, NAME_Z - 1.8 * BLOCK);
        let ink = |x: usize, y: usize| rows.get(y).is_some_and(|r| r.as_bytes().get(x) == Some(&b'#'));
        for y in 0..7 {
            let at = |k: f32| foot + (7.0 - y as f32 - k) * BLOCK * tall;
            let (y0, y1) = (at(1.0), at(0.0));
            let face = rgb3(paint::CHROME[y]);
            for x in (0..5).filter(|x| ink(*x, y)) {
                let (x0, x1) = (left + x as f32 * BLOCK, left + (x + 1) as f32 * BLOCK);
                if broke > 0.0 {
                    // out from the middle, past whoever looks, and down
                    let r = |k: usize| odd((i * 35 + y * 5 + x) * 3 + k);
                    let t = broke;
                    let at = [
                        x0 * (1.0 + t * (1.0 + r(0))),
                        (y0 + ((y0 - 1.6) * 1.4 + 2.0 + 2.5 * r(1)) * t - 5.0 * t * t).max(0.05),
                        front + (1.0 + 8.0 * r(2)) * t,
                    ];
                    bit(f, eye, at, BLOCK * 0.5 * (1.0 - t / BREAKS), face, scale, mid);
                    continue;
                }
                let mut quad = |p: [V3; 4], ink: V3| {
                    put(f, eye, [p[0], p[1], p[2]], ink, true, scale, mid);
                    put(f, eye, [p[0], p[2], p[3]], ink, true, scale, mid);
                };
                quad([[x0, y0, front], [x1, y0, front], [x1, y1, front], [x0, y1, front]], face);
                if y == 0 || !ink(x, y - 1) {
                    quad([[x0, y1, front], [x1, y1, front], [x1, y1, back], [x0, y1, back]], lerp(face, bright, 0.45));
                }
                for (edge, open) in [(x0, x == 0 || !ink(x - 1, y)), (x1, !ink(x + 1, y))] {
                    if open {
                        quad([[edge, y0, front], [edge, y0, back], [edge, y1, back], [edge, y1, front]], lerp(lerp(face, side, 0.6), dark, 0.35));
                    }
                }
            }
        }
    }
}

/// What the scene is about. `cut` runs 0 to 1 while it moves there `from`
/// elsewhere, `ride` while somebody is taken along the towers.
struct Shot<'a> {
    act: &'a Act,
    from: Option<&'a View>,
    track: &'a Track,
    /// How far the towers are up, the stars are on their way, and the moon is
    /// full.
    grown: f32,
    sky: f32,
    lit: f32,
    /// How many seconds into the splash, and since the name began to fly apart.
    name: Option<(f32, f32)>,
    high: &'a [f32],
    film: Option<&'a viz::Seen>,
    /// How far the field has gone, once it does, 0 to 1.
    gone: f32,
    /// How far into the fireworks, and how long they are.
    party: Option<(f32, f32)>,
    cut: f32,
    ride: Option<f32>,
    pose: Pose,
    work: Work,
    /// How far the field has turned.
    drift: f32,
    /// How far each of the band is there, and what they play.
    on: [f32; 4],
    notes: Notes,
    /// How far the free place goes to the right.
    side: f32,
}

impl Shot<'_> {
    /// There is a field, or what is left of it.
    fn fields(&self) -> bool {
        matches!(self.act, Act::Seeing) || self.gone > 0.0 && self.gone < 1.0
    }
}

/// The tower the goblin stands on when nothing moves.
const SEAT: f32 = 11.5 / TOWERS as f32;

/// A place on the field, each way from -1 to 1, that is `high`.
fn field_at(x: f32, y: f32, high: f32, drift: f32) -> V3 {
    let p = turn([x * 2.9, 0.0, y * 2.0], swung(drift), 0.0, 0.0);
    [p[0], 0.25 + high * 1.9, p[2] - 4.4]
}

fn swung(drift: f32) -> f32 {
    0.32 + (drift * 0.25).sin() * 0.3
}

/// How high somebody stands who is there in the world: on the floor, or on the
/// field and as high as that is.
fn footing(high: &[f32], drift: f32, (x, z): (f32, f32)) -> f32 {
    let g = high.len().isqrt();
    let p = turn([x, 0.0, z + 4.4], -swung(drift), 0.0, 0.0);
    let (x, y) = (p[0] / 2.9, p[2] / 2.0);
    // he climbs onto its edge, which is steep, in a step
    let on = ease(1.0 - (x.abs().max(y.abs()) - 1.0) / 0.12);
    if g < 2 || on == 0.0 {
        return 0.0;
    }
    let c = |v: f32| ((v.clamp(-1.0, 1.0) + 1.0) / 2.0 * (g - 1) as f32).min(g as f32 - 1.001);
    let ((i, a), (j, b)) = ((c(x) as usize, c(x).fract()), (c(y) as usize, c(y).fract()));
    let row = |j: usize| high[j * g + i] * (1.0 - a) + high[j * g + i + 1] * a;
    (0.25 + (row(j) * (1.0 - b) + row(j + 1) * b) * 1.9) * on
}

/// The highest place on the field, unless the one it `was` is about as high.
fn peak(high: &[f32], was: Option<usize>) -> Option<usize> {
    let top = (0..high.len()).max_by(|a, b| high[*a].total_cmp(&high[*b]))?;
    // it wanders with what it is the top of
    let g = high.len().isqrt() as i32;
    let far = |a: usize, b: usize| (a as i32 % g - b as i32 % g).abs().max((a as i32 / g - b as i32 / g).abs());
    Some(was.filter(|w| *w < high.len() && far(*w, top) > 2 && high[*w] > high[top] - 0.15).unwrap_or(top))
}

/// How the world gets into a picture: how large that is, the scale, and where
/// the middle is.
type Lens = ((usize, usize), f32, (f32, f32));

/// The band as it is seen, kept for as long as nobody in it moves: it is most
/// of what there is to draw.
#[derive(Default)]
struct Troupe {
    tris: Vec<Tri>,
    of: Option<(Eye, (V3, f32), [f32; 4], Notes)>,
    part: Cell<Option<(Lens, Option<Part>)>>,
}

impl Troupe {
    fn of(kept: &Rc<Troupe>, eye: &Eye, at: (V3, f32), on: [f32; 4], notes: Notes) -> Rc<Troupe> {
        let of = Some((*eye, at, on, notes));
        if kept.of == of {
            return kept.clone();
        }
        let mut tris = band::band(at.0, at.1, &on, &notes);
        let see = eye.view();
        for t in &mut tris {
            t.p = t.p.map(&see);
        }
        tris.retain(|t| t.p.iter().all(|p| p[2] < -0.25));
        Rc::new(Troupe { tris, of, part: Cell::default() })
    }

    /// The part of a picture they are in.
    fn part(&self, lens: Lens) -> Option<Part> {
        if let Some((_, part)) = self.part.get().filter(|p| p.0 == lens) {
            return part;
        }
        let part = around(&self.tris, &[], lens.0, lens.1, lens.2);
        self.part.set(Some((lens, part)));
        part
    }
}

/// Who looks from where, and the goblin as he is seen from there.
struct Staged {
    view: View,
    eye: Eye,
    him: Vec<Tri>,
    band: Rc<Troupe>,
    /// The corners of the box the field stays in.
    field: Vec<V3>,
}

/// Where the band plays, and which way it looks: between what a scene is about
/// and the `side` of the free place, further back the less room there is. Both
/// are how far to the right of the middle something is, a step in front of the
/// eye.
fn stand(act: &Act, side: f32) -> (V3, f32) {
    let from = match act {
        // the row ends there, and the room beside it is always the same
        Act::Script(_) => return ([5.7, 0.0, -6.6], -0.5),
        Act::Goblin(_) => 0.34,
        Act::Seeing => 0.58,
        // out of the way of the letters
        Act::Name => return ([8.5, 0.0, -8.0], -0.5),
    };
    let yaw = ((from + side) / 2.0).atan() * 0.8;
    let ((sin, cos), (left, right)) = (yaw.sin_cos(), band::WIDE);
    // as far away as it takes for both ends to be in there: the right one is
    // turned towards the eye, the left one away from it
    let ends = |away: f32| (from * away + left * (from * sin + cos), side * away - right * (side * sin + cos));
    let (l, r) = ends(0.0);
    let away = ((l - r) / (side - from).max(0.1)).clamp(6.2, 14.0);
    let (l, r) = ends(away);
    ([(l + r) / 2.0, 0.0, 1.3 - away], -yaw)
}

/// `kept` is the band of the last picture.
fn arrange(s: &Shot, kept: &Rc<Troupe>) -> Staged {
    let (to, mood, body) = aim(s);
    let view = s.from.map_or(to, |from| from.blend(&to, ease(s.cut)));
    let eye = view.eye;
    let mut him = goblin(&eye, mood, &Pose { body, ..s.pose }, view.him);
    if s.work.k > 0.0 {
        // they stay on the ground, whatever he does
        him.extend(placed(&eye, s.work.things(ease(s.work.k)), view.him, Pose::default()));
    }
    let band = Troupe::of(kept, &eye, view.band, s.on, s.notes);
    let field = if s.fields() {
        [-1.0, 1.0].into_iter().flat_map(|x| [-1.0, 1.0].map(|y| (x, y)))
            .flat_map(|(x, y)| [0.0, 1.0].map(|h| eye.see(field_at(x, y, h, s.drift))))
            .collect()
    } else {
        Vec::new()
    };
    // a leap he is in goes on from there as well
    let mut view = view;
    view.him.at[1] += s.pose.up;
    view.him.yaw += s.pose.spin;
    Staged { view, eye, him, band, field }
}

/// Which way he faces at his work.
pub const TURNED: f32 = 0.8;

fn lerp3(a: (f32, f32, f32), b: (f32, f32, f32), k: f32) -> (f32, f32, f32) {
    let v = lerp([a.0, a.1, a.2], [b.0, b.1, b.2], k);
    (v[0], v[1], v[2])
}

/// Where the scene is to be, in what mood he is there and how he holds himself.
fn aim(s: &Shot) -> (View, Mood, Key) {
    let pose = &s.pose;
    let look = pose.face.look;
    let (eye, him, mood, body) = match s.act {
        Act::Goblin(mood) => {
            let eye = Eye { at: [0.0, 1.9, 1.2], yaw: 0.0, pitch: 0.10 };
            let (nod, lean) = match mood {
                Mood::Sleep => (0.38, 0.14),
                Mood::Worry => (0.12, -0.08),
                Mood::Cheer => (-0.05, 0.10),
                _ => (0.06, 0.0),
            };
            let sleeps = *mood == Mood::Sleep;
            // his head turns further than the rest of him
            let (yaw, neck) = if sleeps { (0.35, (0.0, nod + pose.nod, lean)) } else { (look.0 * 0.3, (look.0 * 0.45, nod + pose.nod - look.1 * 0.3, lean)) };
            (eye, Spot { at: [0.0, 0.0, -5.0], big: 0.75, yaw, neck }, *mood, pose.body)
        }
        Act::Script(_) => {
            let still = Eye { at: [0.0, 3.0, 1.2], yaw: 0.10, pitch: 0.15 };
            let home = look.0 * 0.75 + 0.1;
            let run = pose.run.filter(|_| s.ride.is_none()).map(|r| running(s.track, r, home));
            // the ride starts at the seat
            let seat = s.ride.map_or(run.map_or(SEAT, |r| r.0), |r| SEAT + (0.93 - SEAT) * r);
            let (at, yaw) = on(s.track, seat);
            let eye = s.ride.map_or(still, |r| {
                let (b, by) = on(s.track, (seat - 0.10).max(0.0));
                // over all of it, or it would jump along with him
                let behind = Eye { at: [b[0] - by.sin() * 1.4, HIGH + 1.6, b[2] + by.cos() * 1.4], yaw: by, pitch: 0.36 };
                // out of the still picture, and back into it
                still.blend(&behind, ease((r * 8.0).min(1.0)) * ease(((1.0 - r) * 8.0).min(1.0)))
            });
            let mood = if s.ride.is_some() || run.is_some() { Mood::Cheer } else { Mood::Idle };
            // he looks where he goes, and back at whoever watches
            let (yaw, neck) = match (s.ride, run) {
                (Some(_), _) => (std::f32::consts::PI - yaw, (0.0, 0.0, 0.0)),
                (_, Some((_, face))) => (face, (0.0, 0.0, 0.0)),
                _ => (home * 0.5, (home * 0.5, pose.nod - look.1 * 0.25, 0.0)),
            };
            let body = if s.ride.is_some() { chief::HANDS_UP } else { pose.body };
            (eye, Spot { at, big: 0.38, yaw, neck }, mood, body)
        }
        Act::Seeing => {
            // low enough for the moon to be over the hills
            let eye = Eye { at: [0.0, 2.6, 2.1], yaw: 0.0, pitch: 0.155 };
            // he stands by and watches
            let neck = (0.35 + look.0 * 0.4, 0.12 + pose.nod - look.1 * 0.2, 0.0);
            let Runner { at: (x, z), face, .. } = Runner::HOME;
            (eye, Spot { at: [x, 0.0, z], big: 0.56, yaw: face, neck }, Mood::Work, pose.body)
        }
        Act::Name => {
            let secs = s.name.map_or(RESTS, |n| n.0);
            // from low down among the letters back to where all of it is seen,
            // and shaken with the ground
            let k = 1.0 - (1.0 - (secs / BURST).min(1.0)).powi(3);
            let near = Eye { at: [-1.2, 0.7, -2.4], yaw: -0.22, pitch: -0.2 };
            let mut eye = near.blend(&Eye { at: [0.0, 2.0, 2.4], yaw: 0.0, pitch: -0.06 }, k);
            let q = quake(secs);
            eye.at[0] += (secs * 71.0).sin() * q;
            eye.at[1] += (secs * 93.0).cos() * q;
            let (up, spin, body) = thrown(secs);
            // on the upright of the letter
            let at = [-17.0 * BLOCK + HIS as f32 * 6.0 * BLOCK, up, NAME_Z - 0.2];
            (eye, Spot { at, big: 0.4, yaw: spin, neck: (0.0, 0.05, 0.0) }, Mood::Cheer, body)
        }
    };
    let (mut him, mut mood) = (him, mood);
    let w = if s.ride.is_some() || matches!(s.act, Act::Name) { 0.0 } else { ease(s.work.k) };
    if s.work.toil == Toil::Lantern {
        let Runner { at, face, .. } = s.work.run;
        // his face is towards whoever watches as far as it goes
        let neck = (-(face / 1.6).clamp(-1.0, 1.0) * 0.55 + look.0 * 0.2, 0.1 - look.1 * 0.12, 0.0);
        him = him.blend(&Spot { at: [at.0, footing(s.high, s.drift, at), at.1], big: 0.47, yaw: face, neck }, w);
    } else if w > 0.0 {
        if s.work.toil.aside() {
            // from the side one sees what he does, and he sees to it as well
            him.yaw += (TURNED - him.yaw) * w;
            him.neck = lerp3(him.neck, (look.0 * 0.25 - 0.3, 0.12 - look.1 * 0.12, 0.0), w);
        } else {
            // his other hand is where it seems to be from the front
            him.yaw *= 1.0 - w;
            let (side, up) = s.work.gaze();
            him.neck = lerp3(him.neck, (look.0 * 0.35 + side, 0.05 - look.1 * 0.15 + up, 0.0), w);
        }
        if w > 0.5 {
            mood = s.work.toil.mood();
        }
    }
    (View { eye, him, band: stand(s.act, s.side), wide: wide(s.act) }, mood, body)
}

/// What stands still as long as the camera does.
fn backdrop(f: &mut Frame, s: &Shot, st: &Staged, scale: f32, mid: (f32, f32)) {
    let eye = &st.eye;
    // The stars race until the name stands: once around, so that they end where
    // they always are.
    let rush = s.name.filter(|_| matches!(s.act, Act::Name)).map_or(0.0, |n| 1.0 - (1.0 - (n.0 / RESTS).min(1.0)).powi(2));
    let sky = world(f, eye, scale, mid, s.lit);
    f.stars(rgb3(paint::INK), s.sky * 0.9 + rush / 0.12, sky.far.max(0.0) as usize, |x, y| sky.at(x, y));
    if matches!(s.act, Act::Goblin(_)) {
        // the higher he is in his leap, the smaller; a hop on the spot leaves it
        let him = &st.view.him;
        let big = 0.96 * him.big * (1.0 - (him.at[1] - s.pose.up)).clamp(0.0, 1.0);
        shadow(f, eye, [him.at[0], 0.0, him.at[2]], big, scale, mid);
    }
    if s.grown > 0.0 {
        towers(f, eye, s.track, s.grown, scale, mid);
    }
    if let Some(at) = s.party {
        fireworks(f, eye, at, scale, mid);
    }
    if let Some(at) = s.name {
        name(f, eye, at, scale, mid);
        if at.1 == 0.0 {
            sparks(f, eye, at.0, scale, mid);
        }
    }
}

/// What the models look at, as hills. When it is done with they go down into the
/// ground, or turn into the towers of the script that came of them.
fn field(f: &mut Frame, s: &Shot, eye: &Eye, scale: f32, mid: (f32, f32)) {
    let (n, ramp) = (s.high.len().isqrt(), paint::RAMP.map(rgb3));
    if n < 2 {
        return;
    }
    let row = matches!(s.act, Act::Script(_));
    let light = rgb3(paint::COPPER[3]);
    let lamp = if s.work.toil == Toil::Lantern { ease(s.work.k) * 0.6 } else { 0.0 };
    let at = |x: usize, y: usize| {
        let c = |i: usize| i as f32 / (n - 1) as f32 * 2.0 - 1.0;
        field_at(c(x), c(y), s.high[y * n + x], s.drift)
    };
    // each piece goes when it likes: to a place in the towers, which are on
    // their way up, or down where it is
    let off = |x: usize, y: usize, p: [V3; 4]| {
        let r = |k: usize| odd((y * n + x) * 3 + k);
        let k = ease(s.gone * 1.6 - r(0) * 0.6);
        let mid: V3 = [0, 1, 2].map(|i| p.iter().map(|p| p[i]).sum::<f32>() / 4.0);
        let (to, big) = if row {
            let k = ((x as f32 + 0.5) / n as f32).clamp(0.01, 0.99);
            let (gx, gz) = ground(k);
            ([gx, on(s.track, k).0[1] * r(1), gz + 0.4], 0.8 * (1.0 - k.powi(8)))
        } else {
            ([mid[0], -0.05, mid[2]], 0.0)
        };
        let mut at = lerp(mid, to, k);
        at[1] += (k * std::f32::consts::PI).sin() * (0.3 + r(2)) * f32::from(u8::from(row));
        let size = 1.0 + (big - 1.0) * k;
        p.map(|p| [0, 1, 2].map(|i| at[i] + (p[i] - mid[i]) * size))
    };
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let h = (s.high[y * n + x] + s.high[(y + 1) * n + x + 1]) / 2.0;
            // the film lies on the ground, what is looked at glows out of it
            let film = s.film.filter(|v| v.fg > 0 && !player::covered())
                .and_then(|v| v.film.get(y * v.fg / n * v.fg + x * v.fg / n))
                .map_or(rgb3(paint::HI_DIM), |c| c.map(|v| v as f32 / 255.0));
            let ink = lerp(film.map(|v| v * 0.75 + 0.08), ramp[((h * 11.0) as usize).min(11)], (h * 2.2).min(0.9));
            let (a, b, c, d) = (at(x, y), at(x, y + 1), at(x + 1, y + 1), at(x + 1, y));
            // what he shines on
            let near = 1.0 - (a[0] - s.work.run.at.0).hypot(a[2] - s.work.run.at.1) / 1.7;
            let ink = if lamp > 0.0 && near > 0.0 { lerp(ink, light, near * lamp) } else { ink };
            let [a, b, c, d] = if s.gone > 0.0 { off(x, y, [a, b, c, d]) } else { [a, b, c, d] };
            put(f, eye, [a, b, c], ink, false, scale, mid);
            put(f, eye, [a, c, d], ink, false, scale, mid);
        }
    }
}

/// The parts of a picture in which something moves: the chief with the field,
/// and the band. One for both where they meet, since each is drawn when what is
/// in it moves, and must not show the other as it was.
fn parts(st: &Staged, dims: (usize, usize), scale: f32, mid: (f32, f32)) -> [Option<Part>; 2] {
    let (him, band) = (around(&st.him, &st.field, dims, scale, mid), st.band.part((dims, scale, mid)));
    let (Some(a), Some(b)) = (him, band) else { return [him, band] };
    if a.0 >= b.0 + b.2 || b.0 >= a.0 + a.2 || a.1 >= b.1 + b.3 || b.1 >= a.1 + a.3 {
        return [him, band];
    }
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    [Some((x, y, (a.0 + a.2).max(b.0 + b.2) - x, (a.1 + a.3).max(b.1 + b.3) - y)), None]
}

/// Everybody who moves: the chief with the field, and the band.
const ALL: [bool; 2] = [true; 2];

/// Who is in part `i` of these.
fn cast(places: &[Option<Part>; 2], i: usize) -> [bool; 2] {
    if places[1].is_none() { ALL } else { [i == 0, i == 1] }
}

/// Those `who` move, over a backdrop or a part of one.
fn moving(f: &mut Frame, s: &Shot, st: &Staged, who: [bool; 2], scale: f32, mid: (f32, f32)) {
    if who[0] {
        if s.fields() {
            field(f, s, &st.eye, scale, mid);
        }
        st.him.iter().for_each(|t| f.tri(t, 0.0, scale, mid));
    }
    if who[1] {
        st.band.tris.iter().for_each(|t| f.tri(t, 0.0, scale, mid));
    }
    f.outline([0.0; 3]);
}

/// A picture on the graphics card, and what it was made from.
#[derive(Default)]
struct Shown {
    slot: Slot,
    of: Option<(Frame, usize)>,
}

impl Shown {
    /// Show `f` with its pixels `k` times as large. Whether it is another
    /// picture: many a move is too small to change a pixel, and the same one is
    /// not sent again.
    fn put(&mut self, f: Option<Frame>, k: usize, window: &mut Window) -> bool {
        let same = match (&self.of, &f) {
            (Some((a, was)), Some(b)) => *was == k && a.at == b.at && (a.w, a.h) == (b.w, b.h) && a.px == b.px,
            (None, None) => true,
            _ => false,
        };
        if !same {
            let (px, w, h) = f.as_ref().map(|f| f.blown(k)).unwrap_or_default();
            self.slot.put(f.is_some().then(|| player::picture(px, w, h)).flatten(), window);
            self.of = f.map(|f| (f, k));
        }
        !same
    }

    /// What to paint, and where in the whole of it.
    fn up(&self) -> Option<(Arc<RenderImage>, Part)> {
        let (f, _) = self.of.as_ref()?;
        Some((self.slot.0.clone()?, (f.at.0, f.at.1, f.w, f.h)))
    }
}

/// Where the scene is in the window, and how it is to be drawn there.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    at: Point<Pixels>,
    /// The display's pixels to one of the window's, and to one of the picture's.
    s: f32,
    k: usize,
    dims: (usize, usize),
    /// The middle of the free place, and how large that is.
    mid: (f32, f32),
    room: (f32, f32),
    /// Nothing is to move.
    still: bool,
    covered: bool,
}

struct Set {
    animated: bool,
    /// What stands still.
    back: Shown,
    /// The parts of it with what moves.
    patches: [Shown; 2],
    /// What the screen says it is about, and where it is. Nowhere: another
    /// screen is up.
    asked: Option<Act>,
    place: Option<Place>,
    /// The pictures are those of this moment, and only have to be painted.
    fresh: bool,
    /// Whose window it is in. The next frame of the display is waited for
    /// there, or a later moment.
    root: Option<EntityId>,
    queued: bool,
    alarm: Option<Task<()>>,
    /// What stands still, to draw the parts over.
    base: Option<Frame>,
    act: Act,
    /// Something of another kind that is to be shown if it stays, since when.
    wish: Option<Instant>,
    /// The towers of the script, those that are up, and how far they are.
    track: Track,
    shown: Track,
    grown: f32,
    sky: f32,
    /// How full the moon is, and is to be.
    lit: f32,
    full: f32,
    /// The app works: on which video, and what there is for him to do, which had
    /// got how far when it began. How much of it is left, and how many seconds of
    /// video go by in one.
    busy: bool,
    of: u64,
    toil: Toil,
    began: Option<(f32, Instant)>,
    left: f32,
    speed: f32,
    /// What he does.
    work: Work,
    /// It is the same once more, from the start.
    again: bool,
    /// What a draft has just ended in, for how long, and how far that is.
    over: Option<(Toil, f32, f32)>,
    /// Somebody is to answer something, and where the button for that is.
    asks: bool,
    button: Option<Point<Pixels>>,
    /// What he does now and then while nothing goes on, since when.
    spell: Option<(Toil, Instant)>,
    /// The place on the field he is at, and on which side of it.
    peak: Option<(usize, f32)>,
    /// How many seconds into the splash, and since the name began to fly apart.
    name: Option<(f32, f32)>,
    /// The whole window is the scene's, and how far that is so.
    alone: bool,
    open: f32,
    high: Vec<f32>,
    /// What it was made from, and how far it has gone since it is done with.
    film: Option<viz::Seen>,
    melt: f32,
    /// Where everybody was in the last picture, and when the move under way
    /// began.
    view: View,
    from: View,
    /// When the move under way began, and how long it is.
    moved: Option<(Instant, Duration)>,
    ride: bool,
    /// Where he looks, and where he is on his way to.
    look: (f32, f32),
    want: (f32, f32),
    /// Where he is in the window.
    him: Point<Pixels>,
    /// What he is doing or about to do, from when on, and how many he has done.
    whim: Option<(Whim, Instant)>,
    whims: u32,
    drift: f32,
    on: [f32; 4],
    notes: Notes,
    band: Rc<Troupe>,
    last: Instant,
    pace: Pace,
    /// How far he is into his dance, and where in it.
    dance: f32,
    tick: f32,
    /// He is drawn the way he stands.
    posed: bool,
    /// What the picture that is up was drawn from.
    drawn: Option<((usize, usize), (i32, i32), usize, bool)>,
}

impl Set {
    /// Turn to what is to be shown now. How long it has to stay for that yet.
    fn turn_to(&mut self, act: &Act, now: Instant) -> Option<Duration> {
        if sign(&self.act) == sign(act) {
            self.wish = None;
            return None;
        }
        // the first picture of all waits for nothing
        if sign(&self.act).0 != sign(act).0 && self.drawn.is_some() && !self.alone {
            let left = REST.saturating_sub(now - *self.wish.get_or_insert(now));
            if !left.is_zero() {
                return Some(left);
            }
        }
        self.wish = None;
        let goes_on = matches!((&self.act, act), (Act::Script(_), Act::Script(_)));
        if let Act::Script(a) = act {
            self.track = track(a);
        }
        if matches!(act, Act::Seeing) {
            // the hills come up out of the ground
            self.high.clear();
            self.melt = 0.0;
        }
        if matches!(act, Act::Name) {
            self.name = Some((0.0, 0.0));
        }
        self.act = act.clone();
        if !goes_on {
            (self.ride, self.drawn, self.whim) = (false, None, None);
            // the splash has a camera of its own
            let cut = !matches!(act, Act::Name);
            (self.from, self.moved) = (self.view, cut.then_some((now, CUT)));
        }
        None
    }

    /// The towers go where they belong, in `gone` seconds. Whether that is
    /// another picture, and whether there is more to come.
    fn raise(&mut self, gone: f32) -> (bool, bool) {
        let to = f32::from(u8::from(matches!(self.act, Act::Script(_))));
        if self.grown == 0.0 && to > 0.0 {
            self.shown.clone_from(&self.track);
        }
        let rises = self.grown != to;
        let step = gone / RISE;
        self.grown += (to - self.grown).clamp(-step, step);
        let differs = to > 0.0 && self.shown != self.track;
        let follows = differs && follow(&mut self.shown, &self.track, 1.0 - (-gone * 9.0).exp());
        (rises || differs, self.grown != to || follows)
    }
}

impl Set {
    /// The splash goes on, or what is left of it flies apart while the scene goes
    /// to the free place, in `gone` seconds. Whether that is another picture,
    /// and whether there is more to come.
    fn settle(&mut self, gone: f32) -> (bool, bool) {
        let was = (self.name, self.open);
        let on = matches!(self.act, Act::Name);
        self.name = self.name.map(|(secs, broke)| if on { ((secs + gone).min(RESTS), 0.0) } else { (secs, broke + gone) }).filter(|n| n.1 < BREAKS);
        if !self.alone {
            self.open = (self.open - gone / CUT.as_secs_f32()).max(0.0);
        }
        let more = self.name.is_some_and(|n| !on || n.0 < RESTS);
        (was != (self.name, self.open), more || !self.alone && self.open > 0.0)
    }
}

/// How long the hills take to go.
const MELTS: f32 = 1.0;

impl Set {
    /// What is left of the hills goes, in `gone` seconds. Whether that is another
    /// picture.
    fn sink(&mut self, gone: f32) -> bool {
        if matches!(self.act, Act::Seeing) || self.melt >= 1.0 {
            return false;
        }
        self.melt = if self.high.is_empty() { 1.0 } else { (self.melt + gone / MELTS).min(1.0) };
        true
    }

    /// What he does now, if it is anything of that kind, and when he may think of
    /// something else.
    fn job(&mut self, now: Instant, still: bool) -> (Option<Toil>, Option<Duration>) {
        // nobody sees it in a window that is not looked at: it waits
        if let Some((toil, ..)) = self.over.filter(|_| !still) {
            self.spell = None;
            return (Some(toil), None);
        }
        if self.busy {
            self.spell = None;
            // on the towers there is only room for the anvil, and what has to be
            // seen from the side has none on the field
            let fits = match self.act {
                Act::Seeing => self.toil == Toil::Lantern,
                Act::Goblin(_) => self.toil != Toil::Lantern,
                _ => false,
            };
            return (Some(if fits { self.toil } else { Toil::Forge }), None);
        }
        let what = if matches!(self.act, Act::Goblin(Mood::Worry)) {
            Some(Toil::Puzzle)
        } else {
            self.asks.then_some(Toil::Ask)
        };
        let Some(what) = what else {
            self.spell = None;
            return (None, None);
        };
        let since = self.spell.filter(|s| s.0 == what).map_or(now, |s| s.1);
        self.spell = Some((what, since));
        if still {
            return (Some(what), None);
        }
        let at = (now - since).as_secs_f32().rem_euclid(SPELL + PAUSE);
        if at < SPELL { (Some(what), None) } else { (None, Some(Duration::from_secs_f32(SPELL + PAUSE - at))) }
    }
}

/// How long he goes on with what nobody answers, and how long he lets it be.
const SPELL: f32 = 8.5;
const PAUSE: f32 = 9.0;

/// How long one of the band takes to come on or go.
const COME: f32 = 0.6;

thread_local! {
    static EAR: RefCell<Option<Task<()>>> = const { RefCell::new(None) };
    /// One for the window: going from one screen to the next is a move in the
    /// same world, not another one.
    static SET: RefCell<Set> = RefCell::new(initial());
}

#[cfg(feature = "ui-lab")]
pub(super) fn lab_reset() {
    EAR.with_borrow_mut(|e| *e = None);
    SET.with_borrow_mut(|s| *s = initial());
}
#[cfg(feature = "ui-lab")]
pub(super) fn lab_ride() -> bool {
    SET.with_borrow(|s| s.ride)
}
/// Whether he is at work, how full the moon is to be, and what he does.
#[cfg(feature = "ui-lab")]
pub(super) fn lab_work() -> (bool, f32, String) {
    SET.with_borrow(|s| (s.busy, s.full, format!("{:?}", s.work.toil)))
}
#[cfg(feature = "ui-lab")]
pub(super) fn lab_live() -> bool {
    SET.with_borrow(|s| s.place.is_some() || s.alarm.is_some()) || EAR.with_borrow(Option::is_some)
}
#[cfg(feature = "ui-lab")]
pub(super) fn lab_gaze() -> (f32, f32) {
    SET.with_borrow(|s| s.want)
}

fn initial() -> Set {
    Set {
        animated: true,
        back: Shown::default(),
        patches: Default::default(),
        asked: None,
        place: None,
        fresh: false,
        root: None,
        queued: false,
        alarm: None,
        base: None,
        act: Act::Goblin(Mood::Idle),
        wish: None,
        track: Vec::new(),
        shown: Vec::new(),
        grown: 0.0,
        sky: 0.0,
        lit: 1.0,
        full: 1.0,
        busy: false,
        of: 0,
        toil: Toil::Forge,
        began: None,
        left: 1.0,
        speed: USUAL,
        work: Work::NONE,
        again: false,
        over: None,
        asks: false,
        button: None,
        spell: None,
        peak: None,
        name: None,
        alone: false,
        open: 0.0,
        view: View::afar(),
        from: View::afar(),
        high: Vec::new(),
        film: None,
        melt: 1.0,
        // the first look comes from afar
        moved: Some((Instant::now(), CUT)),
        ride: false,
        look: AHEAD,
        want: AHEAD,
        him: Point::default(),
        whim: None,
        whims: 0,
        drift: 0.0,
        on: [0.0; 4],
        notes: Notes::default(),
        band: Rc::default(),
        last: Instant::now(),
        pace: Pace(Instant::now()),
        dance: 0.0,
        tick: 0.0,
        posed: false,
        drawn: None,
    }
}

/// Where he looks as long as there is no mouse.
const AHEAD: (f32, f32) = (0.45, 0.0);

pub(super) fn animated() -> bool {
    SET.with_borrow(|s| s.animated)
}

/// Stop the ride and its clocks, and release the pictures on the graphics card.
pub(super) fn animate(on: bool, window: &mut Window) {
    SET.with_borrow_mut(|s| {
        if s.animated && !on {
            EAR.with_borrow_mut(|ear| *ear = None);
            s.back.put(None, 1, window);
            for patch in &mut s.patches {
                patch.put(None, 1, window);
            }
            *s = initial();
        }
        s.animated = on;
    });
}

/// He keeps an eye on the mouse. Whether that is news to him.
fn watch(at: Point<Pixels>) -> bool {
    SET.with_borrow_mut(|s| {
        // in steps, so that not every pixel is a new picture
        let far = |d: Pixels| ((f32::from(d) / 420.0).clamp(-1.0, 1.0) * 8.0).round() / 8.0;
        let want = (far(at.x - s.him.x), far(s.him.y - at.y));
        std::mem::replace(&mut s.want, want) != want
    })
}

/// Take the goblin for a ride along the whole script.
pub fn ride(window: &mut Window) {
    SET.with_borrow_mut(|s| {
        if s.animated && matches!(s.act, Act::Script(_)) && !s.ride {
            (s.ride, s.moved, s.drawn, s.fresh) = (true, Some((Instant::now(), RIDE)), None, false);
            window.refresh();
        }
    });
}

/// Look at it again when the next note is played, however long that takes.
fn listen(root: EntityId, window: &mut Window, cx: &mut App) {
    EAR.with_borrow_mut(|ear| {
        if ear.is_none() {
            *ear = Some(window.spawn(cx, async move |cx| {
                sound::next_note().await;
                // over before whoever is drawn next listens again
                if let Some(ear) = EAR.take() {
                    ear.detach();
                }
                let _ = cx.update(|window, cx| wake(Some(Duration::ZERO), root, window, cx));
            }));
        }
    });
}

/// Look at it again after `next`, or with the next frame of the display.
fn wake(next: Option<Duration>, root: EntityId, window: &mut Window, cx: &mut App) {
    SET.with_borrow_mut(|set| {
        if set.queued {
            return;
        }
        set.alarm = None;
        match next {
            Some(Duration::ZERO) => {
                set.queued = true;
                window.on_next_frame(move |window, cx| {
                    SET.with_borrow_mut(|s| s.queued = false);
                    tick(root, window, cx);
                });
            }
            Some(t) => {
                set.alarm = Some(window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(t).await;
                    // over before the next one is set
                    if let Some(alarm) = SET.with_borrow_mut(|s| s.alarm.take()) {
                        alarm.detach();
                    }
                    let _ = cx.update(|window, cx| tick(root, window, cx));
                }));
            }
            None => {}
        }
    });
}

/// How far apart the pictures of the scene are, whatever the display can do.
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// When the next picture may come.
#[derive(Clone, Copy)]
struct Pace(Instant);

impl Pace {
    /// Whether one may come `now`, which uses it up. They keep to a beat, so
    /// that a display that is no multiple of it still gets all of them; what
    /// comes a little early is on it, or a display of the same rate would miss
    /// every other one.
    fn due(&mut self, now: Instant) -> bool {
        if now + FRAME / 4 < self.0 {
            return false;
        }
        let next = self.0 + FRAME;
        self.0 = if next < now { now + FRAME } else { next };
        true
    }
}

/// Move on. The window is drawn only if that is another picture, and what lies
/// over the scene is not made anew for it.
fn tick(root: EntityId, window: &mut Window, cx: &mut App) {
    let (news, next) = SET.with_borrow_mut(|set| {
        let Some(place) = set.place else { return (false, None) };
        if !set.pace.due(Instant::now()) {
            return (false, Some(Duration::ZERO));
        }
        let (news, next) = set.advance(&place, window);
        set.fresh |= news;
        (news, next)
    });
    if news {
        cx.notify(root);
    }
    wake(next, root, window, cx);
    if SET.with_borrow(|s| s.place.is_some_and(|p| !p.still)) {
        listen(root, window, cx);
    }
}

/// What the scene is about from now on. Nothing to show yet leaves what is
/// there. For whoever has the scene behind them, whenever they are drawn; while
/// it has the window to itself that is only the name.
pub fn show(act: Option<Act>) {
    SET.with_borrow_mut(|s| {
        if s.alone && !matches!(act, Some(Act::Name)) {
            return;
        }
        let new = act.as_ref().map(sign) != s.asked.as_ref().map(sign);
        (s.asked, s.fresh) = (act, s.fresh && !new);
        if new {
            // it does not wait for the beat
            s.pace = Pace(Instant::now());
        }
    });
}

/// How many moons there are from new to full, and how many seconds it takes from
/// the first to the last.
const MOONS: f32 = 48.0;
const WAX: f32 = 1.6;
/// A tick of his work while there is no music, in seconds.
const TOIL: f32 = 0.45;

/// How many seconds of video a second of work usually gets through.
const USUAL: f32 = 10.0;

/// What the app is at: a video, the stage of its draft with how much of that is
/// done, and how many seconds the video runs. None of it for what has no stages.
#[derive(Default)]
pub struct Order {
    pub of: u64,
    pub stage: Option<(String, f32)>,
    pub secs: f32,
}

/// What the app works on, and how much of all there is to do is done, 0 to 1.
/// Whether that is another picture.
pub fn work(order: Option<Order>, done: f32) -> bool {
    SET.with_borrow_mut(|s| {
        let (busy, was) = (order.is_some(), s.toil);
        let order = order.unwrap_or_default();
        if !busy || order.of != s.of {
            (s.of, s.toil, s.began) = (order.of, Toil::Forge, None);
        }
        // between two stages he goes on with what he was at
        if let Some((key, got)) = order.stage {
            let toil = Toil::of(&key);
            if toil != s.toil || s.began.is_none() {
                (s.toil, s.began, s.speed) = (toil, Some((got, Instant::now())), USUAL);
            }
            // the next download begins with nothing
            s.again |= toil == Toil::Haul && 1.0 - got > s.left + 0.3;
            s.left = 1.0 - got;
            if let Some((from, when)) = s.began {
                let secs = when.elapsed().as_secs_f32();
                if secs > 1.0 {
                    s.speed = (got - from).max(0.0) * order.secs / secs;
                }
            }
        }
        let full = (done.clamp(0.0, 1.0) * MOONS).floor() / MOONS;
        let news = s.animated && (s.busy, s.full, was) != (busy, full, s.toil);
        if news {
            (s.busy, s.full, s.fresh) = (busy, full, false);
        }
        news
    })
}

/// Whether nothing goes on before somebody answers something, and what a draft
/// has ended in just now: well or not. Whether that is another picture.
pub fn tell(asks: bool, ended: Option<bool>) -> bool {
    SET.with_borrow_mut(|s| {
        if let Some(well) = ended {
            let long = match (well, s.busy) {
                (true, false) => PARTY,
                (true, true) => TOAST,
                (false, _) => SPELL,
            };
            s.over = Some((if well { Toil::Cheer } else { Toil::Puzzle }, long, 0.0));
        }
        let news = s.animated && (ended.is_some() || s.asks != asks);
        s.asks = asks;
        s.fresh &= !news;
        news
    })
}

/// Put on the button he is to point at.
pub fn here() -> Canvas<()> {
    canvas(|b, _, _| SET.with_borrow_mut(|s| s.button = Some(b.center())), |_, _, _, _| {}).absolute().inset_0()
}

/// No scene is up: nothing moves until there is one again.
pub fn away() {
    SET.with_borrow_mut(|s| (s.place, s.fresh, s.alarm) = (None, false, None));
}

/// Whether there is a field to show yet.
pub fn seeing() -> bool {
    viz::seen().is_some_and(|v| v.g > 1)
}

/// Give the scene the whole window from the start, or have it go to the free
/// place.
pub fn alone(yes: bool) {
    SET.with_borrow_mut(|s| {
        (s.alone, s.fresh) = (yes, false);
        if yes {
            s.open = 1.0;
        }
    });
}

/// The camera and the pieces of the title can outlast the list fade.
pub(super) fn opening() -> bool {
    SET.with_borrow(|s| {
        s.animated && s.place.is_some_and(|p| !p.still) && (s.name.is_some() || s.open > 0.0 || s.moved.is_some())
    })
}

/// How much of a screen's height its list has, however long it is: the rest is
/// the scene's, and neither moves when the other changes.
pub const LIST: f32 = 0.6;

impl Set {
    /// Go on to this moment. Whether that is another picture, and when to look
    /// again.
    fn advance(&mut self, place: &Place, window: &mut Window) -> (bool, Option<Duration>) {
        let Place { at: corner, s, k, dims, mut mid, mut room, still, covered } = *place;
        let act = match self.asked.clone().unwrap_or_else(|| self.act.clone()) {
            // there is something to see of it
            Act::Goblin(_) if self.busy && self.toil == Toil::Lantern && seeing() => Act::Seeing,
            Act::Goblin(_) if self.busy => Act::Goblin(Mood::Work),
            act => act,
        };
        let now = Instant::now();
        let rest = self.turn_to(&act, now);
        let gone = Some((now - self.last).as_secs_f32()).filter(|g| *g < 0.1).unwrap_or(0.016);
        self.last = now;
        let step = if still { f32::MAX } else { gone };
        let ((raised, rises), (tells, more), melts) = (self.raise(step), self.settle(step), self.sink(step));
        let waxes = self.lit != self.full;
        let nearer = step / WAX;
        self.lit += (self.full - self.lit).clamp(-nearer, nearer);
        let party = self.over.filter(|o| o.0 == Toil::Cheer && !still && !matches!(self.act, Act::Name)).map(|o| (o.2, o.1));
        let (raised, rises) = (raised || tells || waxes || melts || party.is_some(), rises || more || self.lit != self.full || self.melt < 1.0 && melts || party.is_some());
        // from the middle of the window to that of the free place
        let open = ease(self.open);
        let mix = |a: f32, b: f32| a + (b - a) * open;
        let (w, h) = (dims.0 as f32, dims.1 as f32);
        mid = (mix(mid.0, w / 2.0), mix(mid.1, h / 2.0));
        room = (mix(room.0, w), mix(room.1, h));
        let same = (dims, (mid.0 as i32, mid.1 as i32), k, covered);
        let mut news = false;
        if still {
            (self.moved, self.ride) = (self.moved.filter(|_| self.drawn.is_none()).map(|m| (m.0 - m.1, m.1)), false);
        }
        // work comes first, and a run he is on before that. Else he dances while
        // there is something to dance to, and not when something went wrong
        let beat = sound::tick().filter(|_| !still);
        let runs = matches!(self.whim, Some((Whim::Run, _)));
        let (job, pause) = if runs || self.ride || matches!(self.act, Act::Name) { (None, None) } else { self.job(now, still) };
        if let Some(over) = self.over.as_mut().filter(|o| job == Some(o.0)) {
            over.2 += gone;
        }
        self.over = self.over.filter(|o| o.2 < o.1);
        let works = job.is_some();
        let toil = job.unwrap_or(self.work.toil);
        if works && self.work.k == 0.0 || still && self.work.toil != toil {
            self.work = Work { toil, left: self.left, secs: 0.0, run: Runner::HOME, ..self.work };
            (self.peak, self.again) = (None, false);
        }
        let tick = beat.filter(|_| !self.ride && !matches!(self.act, Act::Goblin(Mood::Worry)));
        let dances = !works && !runs && tick.is_some_and(chief::dancing);
        let step = if still { 1.0 } else { gone / COME };
        let mut steps = dances || works && !still;
        for (k, on) in [(&mut self.dance, dances), (&mut self.work.k, works && self.work.toil == toil && !self.again)] {
            let to = f32::from(u8::from(on));
            steps |= *k != to;
            *k += (to - *k).clamp(-step, step);
        }
        // his hammer is up in a picture that stands still
        self.work.tick = if still { 1.4 } else { beat.unwrap_or(self.work.tick + gone / TOIL) };
        self.work.secs = if still { 3.2 } else { self.work.secs + gone };
        if let (Toil::Ask, Some(b)) = (self.work.toil, self.button) {
            let d = b - self.him;
            let (x, y) = (f32::from(d.x), -f32::from(d.y));
            let far = x.hypot(y).max(1.0);
            self.work.to = (x / far, y / far);
        }
        if !self.again {
            self.work.left += (self.left - self.work.left) * if still { 1.0 } else { 1.0 - (-gone * 2.0).exp() };
        }
        if self.work.toil == Toil::Crank && !still {
            self.work.turns += gone * (0.35 + self.speed / 25.0).min(1.8);
        }
        if let (Toil::Lantern, Some(top)) = (self.work.toil, peak(&self.high, self.peak.map(|p| p.0))) {
            let g = self.high.len().isqrt();
            let c = |i: usize| i as f32 / (g - 1).max(1) as f32 * 2.0 - 1.0;
            let to = field_at(c(top % g), c(top / g), 0.0, self.drift);
            // on the side he comes from, as long as it is the same place
            let side = self.peak.filter(|p| p.0 == top).map_or(if self.work.run.at.0 < to[0] { -1.0 } else { 1.0 }, |p| p.1);
            self.peak = Some((top, side));
            self.work.run.go((to[0] + side * 0.95, to[2] + 0.45), (to[0], to[2]), gone, still);
        }
        self.tick = tick.unwrap_or(self.tick);
        // one thing after the other: a move, then what he feels like
        if still || self.moved.is_some() || dances || works || matches!(self.act, Act::Name) {
            self.whim = None;
        } else if self.whim.is_none_or(|(w, from)| now >= from + w.long()) {
            let (w, wait) = Whim::next(&self.act, self.whims);
            self.whim = Some((w, now + wait));
            self.whims += 1;
            // the picture he is left in is the one without it
            self.posed = false;
        }
        let whim = self.whim.filter(|w| now >= w.1).map(|(w, from)| (w, (now - from).as_secs_f32() / w.long().as_secs_f32()));
        let d = (self.want.0 - self.look.0, self.want.1 - self.look.1);
        let looks = !still && d.0.abs().max(d.1.abs()) > 0.02;
        let near = 1.0 - (-gone * 11.0).exp();
        self.look = if looks { (self.look.0 + d.0 * near, self.look.1 + d.1 * near) } else { self.want };
        let run = self.moved.map(|(t, d)| (t.elapsed().as_secs_f32() / d.as_secs_f32()).min(1.0));
        let field = matches!(self.act, Act::Seeing)
            && viz::seen().is_some_and(|v| v.g > 1 && (self.high.len() != v.field.len() || self.high.iter().zip(&v.field).any(|(h, to)| (to.clamp(0.0, 1.0) - h).abs() > 0.04)));
        // the band: who comes on or goes, and what they play
        let mut comes = false;
        for (k, to) in self.on.iter_mut().zip(band::wanted()) {
            let to = f32::from(u8::from(to));
            comes |= *k != to;
            let step = if still { 1.0 } else { gone / COME };
            *k += (to - *k).clamp(-step, step);
        }
        let notes = if still { Notes::default() } else { Notes::now() };
        let plays = std::mem::replace(&mut self.notes, notes) != notes && self.on != [0.0; 4];
        let all = run.is_some() || raised || self.drawn != Some(same);
        let him = all || field || looks || whim.is_some() || !self.posed || steps;
        if him || comes || plays {
            if matches!(self.act, Act::Seeing) {
                self.film = viz::seen().or(self.film.take());
            }
            if let Some(v) = viz::seen().filter(|v| v.g > 1 && field) {
                let near = 1.0 - (-gone * 9.0).exp();
                self.high.resize(v.g * v.g, 0.0);
                for (h, to) in self.high.iter_mut().zip(&v.field) {
                    *h += (to.clamp(0.0, 1.0) - *h) * near;
                }
            }
            if field {
                self.drift += gone * 0.5;
            }
            let at = run.unwrap_or(1.0);
            self.sky = self.sky.max(ease(at));
            let cut = if self.ride { 1.0 } else { at };
            let wide = self.from.wide + (wide(&self.act) - self.from.wide) * ease(cut);
            let scale = (room.1 * 1.25).min(room.0 * wide);
            let shot = Shot {
                act: &self.act,
                from: Some(&self.from),
                track: &self.shown,
                grown: self.grown,
                sky: self.sky,
                lit: self.lit,
                name: self.name,
                high: &self.high,
                film: self.film.as_ref(),
                gone: if matches!(self.act, Act::Seeing) { 0.0 } else { self.melt },
                party,
                cut,
                ride: self.ride.then_some(at).filter(|r| *r < 1.0),
                pose: Pose::of(whim, self.look).dancing(self.tick, self.dance).working(&self.work),
                work: self.work,
                drift: self.drift,
                on: self.on.map(ease),
                notes,
                side: room.0 / 2.0 / scale,
            };
            let staged = arrange(&shot, &self.band);
            self.band = staged.band.clone();
            // while the camera or the towers move everything is new, and
            // he is in it
            let whole = run.is_some_and(|k| k < 1.0) || rises;
            if all {
                let mut f = Frame::new(dims.0, dims.1, rgb3(paint::WELL));
                backdrop(&mut f, &shot, &staged, scale, mid);
                if whole {
                    moving(&mut f, &shot, &staged, ALL, scale, mid);
                    news |= self.back.put(Some(f), k, window);
                    self.base = None;
                } else {
                    let mut lined = f.cut((0, 0, dims.0, dims.1));
                    lined.outline([0.0; 3]);
                    news |= self.back.put(Some(lined), k, window);
                    self.base = Some(f);
                }
            }
            let places = if whole { [None, None] } else { parts(&staged, dims, scale, mid) };
            // whoever was in one part with the other is in none now
            let apart = places.map(|p| p.is_some()) != self.patches.each_ref().map(|p| p.of.is_some());
            let stirs = [him || places[1].is_none(), comes || plays];
            for (i, (shown, new)) in self.patches.iter_mut().zip(stirs).enumerate() {
                match (places[i], &self.base) {
                    (Some(p), Some(base)) if new || all || apart => {
                        let mut f = base.cut(p);
                        moving(&mut f, &shot, &staged, cast(&places, i), scale, mid);
                        news |= shown.put(Some(f), k, window);
                    }
                    (Some(_), Some(_)) => {}
                    _ => news |= shown.put(None, k, window),
                }
            }
            // his face is where his eyes are
            if let Some(p) = staged.him.first().map(|t| t.p[0]) {
                let to = |v: f32| raw(v * k as f32 / s);
                let d = (-p[2]).max(0.05);
                self.him = corner + point(to(mid.0 + p[0] / d * scale), to(mid.1 - p[1] / d * scale));
            }
            (self.drawn, self.posed, self.view) = (Some(same), true, staged.view);
            if at >= 1.0 {
                (self.moved, self.ride) = (None, false);
            }
        }
        let next = match self.whim {
            _ if still && self.moved.is_none() => rest,
            // a move is over, and he may think of something
            None => Some(Duration::ZERO),
            _ if rises || looks || field || whim.is_some() || steps || comes || plays => Some(Duration::ZERO),
            Some((_, from)) => Some(from.saturating_duration_since(now).min(rest.unwrap_or(Duration::MAX)).min(pause.unwrap_or(Duration::MAX))),
        };
        (news, next)
    }
}

/// The scene over all of what `root` has under its bar. What it is about stands
/// in the free place under the list. `root` is drawn again when it moves, and
/// the screens over it are not.
pub fn stage(root: EntityId, cx: &App) -> Canvas<()> {
    let still = cx.reduce_motion();
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            let s = window.scale_factor();
            let k = ((2.0 * zoom() * s).round() as usize).max(2);
            let dims = (
                (f32::from(b.size.width) * s / k as f32).ceil() as usize,
                (f32::from(b.size.height) * s / k as f32).ceil() as usize,
            );
            if dims.0 < 16 || dims.1 < 16 {
                return away();
            }
            let grid = |v: Pixels| f32::from(v) * s / k as f32;
            let (w, h) = (dims.0 as f32 - grid(px(SIDE)), dims.1 as f32);
            let room = (w, h * (1.0 - LIST));
            let mid = (w / 2.0, h * LIST + room.1 * 0.46);
            let still = still || (!cfg!(feature = "ui-lab") && !window.is_window_active());
            let place = Place { at: b.origin, s, k, dims, mid, room, still, covered: player::covered() };
            let (pictures, next) = SET.with_borrow_mut(|set| {
                if set.root.replace(root) != Some(root) {
                    // another window, which nobody waits in yet
                    (set.queued, set.alarm) = (false, None);
                }
                let same = set.place.replace(place) == Some(place);
                // drawn because of the picture that is ready, or for a reason of
                // the window's own
                let next = if std::mem::take(&mut set.fresh) && same {
                    None
                } else if set.pace.due(Instant::now()) || !same || set.drawn.is_none() {
                    Some(set.advance(&place, window).1)
                } else {
                    Some(Some(Duration::ZERO))
                };
                let [a, b] = &set.patches;
                ([set.back.up(), a.up(), b.up()], next)
            });
            if let Some(next) = next {
                wake(next, root, window, cx);
            }
            if !still {
                listen(root, window, cx);
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && watch(e.position) {
                        wake(Some(Duration::ZERO), root, window, cx);
                    }
                });
            }
            let len = |v: usize| raw((v * k) as f32 / s);
            let snap = |v: Pixels| raw((f32::from(v) * s).round() / s);
            let from = point(snap(b.origin.x), snap(b.origin.y));
            window.with_content_mask(Some(gpui::ContentMask { bounds: b }), |window| {
                for (img, (x, y, w, h)) in pictures.into_iter().flatten() {
                    player::paint(window, Bounds::new(from + point(len(x), len(y)), size(len(w), len(h))), img);
                }
            });
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(n: i64) -> Vec<Action> {
        (0..n).map(|i| Action { at: i * 400, pos: if i % 2 == 0 { 10 } else { 90 } }).collect()
    }

    /// At rest, with everybody there.
    fn shot<'a>(act: &'a Act, track: &'a Track) -> Shot<'a> {
        let grown = f32::from(u8::from(matches!(act, Act::Script(_))));
        Shot { act, from: None, track, grown, sky: 1.0, lit: 1.0, name: matches!(act, Act::Name).then_some((RESTS, 0.0)), high: &[], film: None, gone: 1.0, party: None, cut: 1.0, ride: None, pose: Pose::default(), work: Work::NONE, drift: 0.0, on: [1.0; 4], notes: Notes::default(), side: 1.4 }
    }

    /// No display gets more than sixty pictures a second, and none much fewer
    /// than it could have, also when its frames come unevenly.
    #[test]
    fn sixty_pictures_a_second_on_every_display() {
        for hz in [30.0, 59.94, 60.0, 75.0, 90.0, 119.88, 120.0, 143.0, 144.0, 165.0, 240.0, 360.0] {
            let start = Instant::now();
            let mut pace = Pace(start);
            let n = (0..(hz * 10.0) as u32)
                .filter(|i| {
                    let late = f64::from(i * 7 % 5) * 0.0004;
                    pace.due(start + Duration::from_secs_f64(f64::from(*i) / hz + late))
                })
                .count();
            let most = 10.0 * f64::min(hz, 60.0);
            assert!((most * 0.99 - 1.0..=most + 1.0).contains(&(n as f64)), "{hz} Hz: {n} in ten seconds");
        }
    }

    /// Whatever comes next, the picture goes on from the one before: nobody
    /// jumps, not even when a move is broken off for another.
    #[test]
    fn every_move_goes_on_from_where_it_is() {
        let a = Arc::new(wave(200));
        let tr = track(&a);
        let acts = [Act::Goblin(Mood::Idle), Act::Goblin(Mood::Sleep), Act::Script(a.clone()), Act::Seeing, Act::Name];
        let far = |a: &View, b: &View| {
            let d = |a: V3, b: V3| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
            let turn = (a.him.yaw - b.him.yaw).rem_euclid(std::f32::consts::TAU);
            d(a.eye.at, b.eye.at).max(d(a.him.at, b.him.at)).max(d(a.band.0, b.band.0)).max((a.eye.yaw - b.eye.yaw).abs()).max((a.wide - b.wide).abs()).max(turn.min(std::f32::consts::TAU - turn))
        };
        for one in &acts {
            for two in &acts {
                for at in [0.0, 0.3, 1.0] {
                    let afar = View::afar();
                    // he may get to work, or stop, on the way
                    let toil = match two {
                        Act::Seeing => Toil::Lantern,
                        Act::Goblin(Mood::Idle) => Toil::Ask,
                        _ => Toil::Crank,
                    };
                    let was = arrange(&Shot { cut: at, from: Some(&afar), work: Work { toil, k: 1.0 - at, ..Work::NONE }, ..shot(one, &tr) }, &Rc::default()).view;
                    let mut last = was;
                    for i in 0..=100 {
                        let work = Work { toil, k: (at * 100.0 - i as f32 * 2.0).max(0.0) / 100.0, ..Work::NONE };
                        let v = arrange(&Shot { cut: i as f32 / 100.0, from: Some(&was), work, ..shot(two, &tr) }, &Rc::default()).view;
                        assert!(far(&v, &last) < if i == 0 { 1e-3 } else { 0.35 }, "{:?} to {:?} at {i}: {}", sign(one), sign(two), far(&v, &last));
                        last = v;
                    }
                    assert!(far(&last, &arrange(&shot(two, &tr), &Rc::default()).view) < 1e-3);
                }
            }
        }
    }

    /// Another script is other towers and nothing else, and what is only passed
    /// by does not turn the camera.
    #[test]
    fn walking_through_a_list_starts_nothing_over() {
        SET.with_borrow_mut(|s| {
            let t = Instant::now();
            let ms = |n| t + Duration::from_millis(n);
            let [a, b] = [200, 90].map(|n| Act::Script(Arc::new((0..n).map(|i| Action { at: i * 300 + i * i, pos: if i % 2 == 0 { 0 } else { 100 } }).collect())));
            let other = Act::Goblin(Mood::Cheer);
            assert!(s.turn_to(&a, ms(0)).is_none() && s.moved.is_some());
            assert_eq!(s.raise(f32::MAX), (true, false));
            // it is there, and he is on a run
            (s.moved, s.whim, s.whims) = (None, Some((Whim::Run, ms(0))), 3);
            s.drawn = Some(((9, 9), (0, 0), 2, false));
            let was = s.shown.clone();
            assert!(s.turn_to(&b, ms(10)).is_none());
            assert!(s.moved.is_none() && s.drawn.is_some() && s.whims == 3 && matches!(s.whim, Some((Whim::Run, _))));
            assert_eq!(s.raise(0.016), (true, true));
            assert!(s.shown != was && s.shown != s.track, "the towers are on their way");
            let n = (0..200).take_while(|_| s.raise(0.016).1).count();
            assert!(n < 60 && s.shown == s.track, "{n} pictures");
            assert_eq!(s.raise(0.016), (false, false));
            // passed by
            assert!(s.turn_to(&other, ms(100)).is_some() && s.turn_to(&other, ms(200)).is_some());
            assert!(s.turn_to(&b, ms(210)).is_none() && s.moved.is_none());
            // and stayed on
            assert!(s.turn_to(&other, ms(300)).is_some() && s.moved.is_none());
            assert!(s.turn_to(&other, ms(300) + REST).is_none() && s.moved.is_some());
            assert_eq!(s.raise(0.016), (true, true), "the towers go down again");
        });
    }

    /// Whether he works is up to the app, and the moon goes by how much is done,
    /// a step at a time.
    #[test]
    fn he_works_when_the_app_does() {
        SET.with_borrow_mut(|s| *s = initial());
        let any = || Some(Order::default());
        assert!(!work(None, 1.0), "nothing to do, and the moon is full");
        assert!(work(any(), 0.0) && !work(any(), 0.001) && work(any(), 0.5));
        let news = (0..=1000).filter(|i| work(any(), *i as f32 / 1000.0)).count();
        assert!(news <= MOONS as usize + 1, "{news} pictures");
        assert!(work(None, 1.0) && !work(None, 1.0));
        // more of it is lit the more is done
        let lit = |lit: f32| {
            let m = Moon { at: (32.0, 32.0), r: 16.0, lit };
            let bright = |x: usize, y: usize| m.hides(x, y) && m.over([0.0; 3], x, y)[0] > 0.5;
            (0..64 * 64).filter(|i| bright(i % 64, i / 64)).count()
        };
        let all: Vec<usize> = (0..=8).map(|i| lit(i as f32 / 8.0)).collect();
        let whole = std::f32::consts::PI * 256.0;
        assert!(all.windows(2).all(|w| w[0] < w[1]) && all[0] > 20, "{all:?}");
        assert!((all[4] as f32 / whole - 0.5).abs() < 0.12 && all[8] as f32 > whole * 0.95, "{all:?}");
    }

    /// The dark film must never cover the pictures or perforations as they
    /// turn onto the floor. Compare their pixels with and without the border.
    #[test]
    fn projector_pictures_stay_visible_through_the_bend() {
        let act = Act::Goblin(Mood::Work);
        let track = track(&wave(9));
        let work = Work { toil: Toil::Crank, k: 1.0, ..Work::NONE };
        let (view, ..) = aim(&Shot { work, ..shot(&act, &track) });
        let stock = lerp(rgb3(paint::WELL), rgb3(paint::EDGE), 0.16);
        let (scale, mid) = (480.0, (-80.0, -10.0));
        for i in 0..48 {
            let at = Work { turns: i as f32 / 48.0, ..work };
            let film = placed(&view.eye, at.things(1.0), view.him, Pose::default());
            let mut all = Frame::new(192, 176, [0.0; 3]);
            let mut marks = Frame::new(all.w, all.h, [0.0; 3]);
            for t in film.iter().filter(|t| t.glow) {
                all.tri(t, 0.0, scale, mid);
                if t.ink != stock {
                    marks.tri(t, 0.0, scale, mid);
                }
            }
            let drawn = marks.z.iter().filter(|&&z| z < f32::MAX).count();
            let hidden = marks.z.iter().zip(&all.z).filter(|(z, actual)| **z < f32::MAX && actual < z).count();
            assert!(drawn > 0 && hidden == 0, "step {i}: film obscured {hidden} of {drawn} pixels");
        }
    }

    /// Each stage has its job, he goes on with it until the next one, and cranks
    /// as fast as the work goes.
    #[test]
    fn every_stage_has_its_job() {
        let at = |of: u64, stage: Option<(&str, f32)>| work(Some(Order { of, stage: stage.map(|(k, d)| (k.into(), d)), secs: 600.0 }), 0.5);
        SET.with_borrow_mut(|s| *s = initial());
        let toil = || SET.with_borrow(|s| s.toil);
        at(1, None);
        assert_eq!(toil(), Toil::Forge);
        assert!(at(1, Some(("console.stage.normalize", 0.1))));
        assert_eq!(toil(), Toil::Crank);
        assert!(!at(1, None) && toil() == Toil::Crank, "between two stages");
        // a tenth of ten minutes in the last three seconds
        SET.with_borrow_mut(|s| s.began = Some((0.1, Instant::now() - Duration::from_secs(3))));
        at(1, Some(("console.stage.normalize", 0.2)));
        SET.with_borrow(|s| assert!((s.speed - 20.0).abs() < 0.5 && s.left == 0.8, "{} {}", s.speed, s.left));
        for (stage, what) in [("console.stage.cuts", Toil::Snip), ("console.stage.autocrop", Toil::Search), ("anything else", Toil::Forge)] {
            assert!(at(1, Some((stage, 0.0))));
            assert_eq!(toil(), what);
        }
        assert!(at(1, Some(("console.stage.encode", 0.3))) && toil() == Toil::Lantern);
        at(2, None);
        assert_eq!(toil(), Toil::Forge, "another video");
        at(0, Some((super::super::toil::FETCH, 0.8)));
        assert!(toil() == Toil::Haul && !SET.with_borrow(|s| s.again));
        at(0, Some((super::super::toil::FETCH, 0.0)));
        assert!(SET.with_borrow(|s| s.again), "the next link");
        assert!(work(None, 1.0));
    }

    /// Work comes first, but for how the last of it ended. What waits for an
    /// answer he shows now and then, and he is still in between.
    #[test]
    fn he_shows_how_it_ended() {
        SET.with_borrow_mut(|s| *s = initial());
        let ms = |n: f32| Duration::from_secs_f32(n);
        let t = Instant::now();
        let job = |after: f32, still: bool| SET.with_borrow_mut(|s| s.job(t + ms(after), still));
        assert!(!tell(false, None) && job(0.0, false) == (None, None));
        // a question
        assert!(tell(true, None) && !tell(true, None));
        assert_eq!(job(0.0, false).0, Some(Toil::Ask));
        assert_eq!(job(SPELL - 0.1, false).0, Some(Toil::Ask));
        let (none, wait) = job(SPELL + 1.0, false);
        assert!(none.is_none() && (wait.unwrap().as_secs_f32() - PAUSE + 1.0).abs() < 0.01, "{wait:?}");
        assert_eq!(job(SPELL + PAUSE + 0.1, false).0, Some(Toil::Ask));
        assert_eq!(job(SPELL + 1.0, true).0, Some(Toil::Ask), "in a picture that stands still");
        // the app has something to do meanwhile
        assert!(work(Some(Order::default()), 0.2) && job(0.0, false).0 == Some(Toil::Forge));
        assert!(tell(true, Some(true)));
        SET.with_borrow(|s| assert_eq!(s.over, Some((Toil::Cheer, TOAST, 0.0))));
        assert_eq!((job(0.0, false).0, job(0.0, true).0), (Some(Toil::Cheer), Some(Toil::Forge)), "it waits for whoever is away");
        work(None, 1.0);
        assert!(tell(false, Some(false)) && job(0.0, false).0 == Some(Toil::Puzzle));
        SET.with_borrow_mut(|s| (s.over, s.act) = (None, Act::Goblin(Mood::Worry)));
        assert_eq!(job(0.0, false).0, Some(Toil::Puzzle), "the cursor is on one that failed");
    }

    /// The hills are gone a second after they are done with, and the rockets when
    /// the fireworks are over.
    #[test]
    fn nothing_is_left_of_it() {
        let a = Arc::new(wave(80));
        let tr = track(&a);
        let high = vec![0.5; 24 * 24];
        let draw = |shot: &Shot| {
            let st = arrange(shot, &Rc::default());
            let mut f = Frame::new(240, 135, [0.0; 3]);
            backdrop(&mut f, shot, &st, 100.0, (90.0, 82.0));
            moving(&mut f, shot, &st, ALL, 100.0, (90.0, 82.0));
            f.px
        };
        for act in [Act::Script(a.clone()), Act::Goblin(Mood::Idle)] {
            let plain = draw(&shot(&act, &tr));
            for (gone, party, same) in [(1.0, None, true), (0.4, None, false), (1.0, Some((1.0, PARTY)), false), (1.0, Some((PARTY, PARTY)), true), (1.0, Some((TOAST, TOAST)), true)] {
                assert_eq!(draw(&Shot { high: &high, gone, party, ..shot(&act, &tr) }) == plain, same, "{gone} {party:?}");
            }
        }
        SET.with_borrow_mut(|s| {
            *s = initial();
            (s.melt, s.high, s.act) = (0.0, high.clone(), Act::Script(a.clone()));
            let n = (0..500).take_while(|_| s.sink(0.016)).count();
            assert!((60..66).contains(&n) && s.melt == 1.0, "{n} pictures");
        });
    }

    /// He stands on the field as it is drawn, and stays with a place until
    /// another one is clearly higher.
    #[test]
    fn he_stands_on_the_field() {
        let g = 24;
        let mut high = vec![0.0; g * g];
        for i in 0..g * g {
            high[i] = 0.5 + 0.5 * ((i % g) as f32 * 0.5).sin() * ((i / g) as f32 * 0.4).cos();
        }
        let c = |i: usize| i as f32 / (g - 1) as f32 * 2.0 - 1.0;
        for drift in [0.0, 3.0, 11.0] {
            for i in 0..g * g {
                let p = field_at(c(i % g), c(i / g), high[i], drift);
                let y = footing(&high, drift, (p[0], p[2]));
                assert!((y - p[1]).abs() < 0.02, "{i}: {y} on {}", p[1]);
            }
        }
        assert!(footing(&high, 0.0, Runner::HOME.at) == 0.0 && footing(&[], 0.0, (0.0, -4.4)) == 0.0);
        let hills = |a: f32, b: f32| (0..g * g).map(|i| if i == 100 { a } else if i == 400 { b } else { 0.0 }).collect::<Vec<_>>();
        assert_eq!(peak(&hills(0.9, 1.0), None), Some(400));
        assert_eq!(peak(&hills(0.9, 1.0), Some(100)), Some(100));
        assert_eq!(peak(&hills(0.7, 1.0), Some(100)), Some(400));
        assert_eq!(peak(&[], Some(3)), None);
    }

    /// The moon is in the free place in every scene that stands still.
    #[test]
    fn the_list_does_not_hide_the_moon() {
        let list = (1.0 - LIST) * 0.46 / ((1.0 - LIST) * 1.25);
        let a = Arc::new(wave(80));
        let tr = track(&a);
        for act in [Act::Goblin(Mood::Idle), Act::Script(a.clone()), Act::Seeing] {
            let eye = arrange(&shot(&act, &tr), &Rc::default()).eye;
            let to = turned(eye.yaw, eye.pitch, 0.0)(MOON);
            let top = -to[1] / to[2] + ROUND;
            assert!(top < list, "{:?}: {top} over {list}", sign(&act));
        }
    }

    /// The towers are the whole script: quiet where it is quiet, high where it
    /// is busy, and as long as it is.
    #[test]
    fn the_towers_tell_where_things_happen() {
        // a slow half, a break, a fast third
        let mut a: Vec<Action> = (0..300).map(|i| Action { at: i * 1000, pos: if i % 2 == 0 { 20 } else { 80 } }).collect();
        a.extend((0..1000).map(|i| Action { at: 400_000 + i * 200, pos: if i % 2 == 0 { 20 } else { 80 } }));
        let t = track(&a);
        let at = |s: f32| t[(s / 600.0 * TOWERS as f32) as usize];
        assert!((at(150.0).1 - 60.0).abs() < 3.0 && (at(500.0).1 - 300.0).abs() < 5.0, "{:?} {:?}", at(150.0), at(500.0));
        assert!(at(500.0).0 > 0.95 && (at(150.0).0 - 0.2).abs() < 0.03 && at(350.0).0 < 0.02);
        // a slow script has its highs and lows as well
        let slow: Vec<Action> = a.iter().map(|x| Action { at: x.at * 4, pos: x.pos }).collect();
        assert!(track(&slow).iter().zip(&t).all(|(s, t)| (s.0 - t.0).abs() < 0.02));
        for short in [vec![], vec![Action { at: 0, pos: 40 }], wave(2)] {
            let t = track(&short);
            assert!(t.len() == TOWERS && t.iter().all(|t| t.0.is_finite() && t.1.is_finite()));
        }
    }

    /// He never sinks into the row he goes along.
    #[test]
    fn he_stands_on_what_is_under_him() {
        let tr: Track = (0..TOWERS).map(|i| if i % 3 == 0 { (1.0, 300.0) } else { (0.1, 30.0) }).collect();
        for i in 0..2000 {
            let k = i as f32 / 2000.0;
            let (tower, over) = ((k * TOWERS as f32) as usize, (k * TOWERS as f32).fract());
            let top = 0.05 + lamps(tr[tower].0) as f32 * LAMP;
            if (0.2..0.8).contains(&over) {
                assert!((on(&tr, k).0[1] - top).abs() < 1e-3, "at {k}: {} over {top}", on(&tr, k).0[1]);
            }
        }
    }

    /// The splash plays once and comes to rest. When something else is to be seen
    /// the name flies apart, and the scene ends where the lists leave it room.
    #[test]
    fn the_name_goes_when_the_lists_come() {
        SET.with_borrow_mut(|s| {
            (s.alone, s.open) = (true, 1.0);
            s.turn_to(&Act::Name, Instant::now());
            assert!(s.moved.is_none() && s.name == Some((0.0, 0.0)));
            let run = |s: &mut Set| (0..1000).take_while(|_| s.settle(0.016).1).count();
            let n = run(s);
            assert!((120..160).contains(&n) && s.name == Some((RESTS, 0.0)) && s.open == 1.0, "{n} pictures");
            assert_eq!(s.settle(0.016), (false, false), "it stands still");
            s.alone = false;
            s.turn_to(&Act::Goblin(Mood::Idle), Instant::now());
            let n = run(s);
            assert!((60..80).contains(&n) && s.name.is_none() && s.open == 0.0, "{n} pictures");
            assert_eq!(s.settle(0.016), (false, false));
        });
    }

    /// He is never in the letters he stands on, ends on top of them, and does
    /// not jump on the way.
    #[test]
    fn he_is_thrown_on_top() {
        let mut last = None;
        for i in 0..=400 {
            let secs = i as f32 * RESTS / 400.0;
            let (up, _, _) = thrown(secs);
            if let Some(off) = falling(HIS, secs) {
                let roof = lifted(secs).min(1.0) * SHELF + off + 7.0 * BLOCK;
                assert!(up > roof - 0.45, "at {secs}: {up} in {roof}");
            }
            assert!(last.is_none_or(|l: f32| (l - up).abs() < 0.55), "at {secs}: {last:?} to {up}");
            last = Some(up);
        }
        assert!((thrown(RESTS).0 - ROOF).abs() < 1e-3 && thrown(RESTS).2 == chief::HANDS_UP && lifted(RESTS) == 1.0);
        assert!(quake(RESTS) < 0.001 && (0..6).all(|i| hits(i) < BURST));
    }

    /// What a move costs, picture by picture, at the size of a large window.
    #[test]
    #[ignore = "a measurement: cargo test --release -- --ignored --nocapture what_a_frame_costs"]
    fn what_a_frame_costs() {
        let (dims, scale, mid) = ((614, 344), 172.0, (243.0, 269.0));
        let a = Arc::new(wave(200));
        let tr = track(&a);
        let time = |what: &str, f: &mut dyn FnMut()| {
            let t = Instant::now();
            (0..60).for_each(|_| f());
            println!("{what}: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
        };
        let row: Vec<i8> = (0..576).map(|i| (i % 24 * 4) as i8).collect();
        viz::publish_heat(&row, 1, 24);
        let high = viz::seen().unwrap().field;
        let busy = Act::Goblin(Mood::Work);
        let none = (Toil::Forge, 0.0);
        for (name, act, (toil, k)) in [
            ("goblin", Act::Goblin(Mood::Idle), none), ("track", Act::Script(a.clone()), none), ("name", Act::Name, none),
            ("anvil", busy.clone(), (Toil::Forge, 1.0)), ("projector", busy.clone(), (Toil::Crank, 1.0)), ("lantern", Act::Seeing, (Toil::Lantern, 1.0)),
            ("scissors", busy.clone(), (Toil::Snip, 1.0)), ("torch", busy.clone(), (Toil::Search, 1.0)), ("crates", busy, (Toil::Haul, 1.0)),
            ("fireworks", Act::Script(a.clone()), (Toil::Cheer, 1.0)),
        ] {
            let work = Work { toil, k, tick: 40.4, turns: 0.4, secs: 1.6, left: 0.1, ..Work::NONE };
            // the most there is at once: the hills go while the rockets fly
            let ends = toil == Toil::Cheer;
            let (gone, party) = if ends { (0.5, Some((3.0, PARTY))) } else { (1.0, None) };
            let shot = Shot { pose: Pose::default().dancing(3.4, 1.0).working(&work), work, high: &high, gone, party, ..shot(&act, &tr) };
            let st = arrange(&shot, &Rc::default());
            let mut base = Frame::new(dims.0, dims.1, [0.0; 3]);
            backdrop(&mut base, &shot, &st, scale, mid);
            time(&format!("{name}, all of it"), &mut || {
                let mut f = Frame::new(dims.0, dims.1, [0.0; 3]);
                backdrop(&mut f, &shot, &st, scale, mid);
                moving(&mut f, &shot, &st, ALL, scale, mid);
                std::hint::black_box(f.blown(5));
            });
            time(&format!("{name}, arranged"), &mut || drop(std::hint::black_box(arrange(&shot, &Rc::default()))));
            let places = parts(&st, dims, scale, mid);
            for (i, part) in places.into_iter().enumerate().filter_map(|(i, p)| Some((i, p?))) {
                time(&format!("{name}, {} x {} of it", part.2, part.3), &mut || {
                    let mut f = base.cut(part);
                    moving(&mut f, &shot, &st, cast(&places, i), scale, mid);
                    std::hint::black_box(f.blown(5));
                });
            }
        }
    }

    /// A whim ends the way it began, and every one of them has its turn.
    #[test]
    fn a_whim_leaves_him_as_he_was() {
        let look = (0.3, -0.2);
        let mut seen = std::collections::HashSet::new();
        let moods = [Mood::Idle, Mood::Work, Mood::Sleep, Mood::Cheer, Mood::Worry].map(Act::Goblin);
        for act in moods.into_iter().chain([Act::Script(Arc::new(wave(9))), Act::Seeing]) {
            for n in 0..20 {
                let (whim, wait) = Whim::next(&act, n);
                seen.insert(format!("{whim:?}"));
                assert!(wait >= Duration::from_secs(1), "{whim:?} is on the heels of another");
                for k in [0.0, 1.0] {
                    let p = Pose::of(Some((whim, k)), look);
                    let turned = (p.spin / std::f32::consts::TAU).fract();
                    for v in [p.up, turned, p.nod, p.face.shut, p.face.ears[0], p.face.ears[1], p.face.gape, p.face.look.0 - look.0, p.face.look.1 - look.1] {
                        assert!(v.abs() < 1e-3, "{whim:?} at {k}: {p:?}", p = p.face);
                    }
                }
            }
        }
        assert_eq!(seen.len(), 15);
        let tr = track(&wave(80));
        for k in [0.0, 1.0] {
            let (seat, face) = running(&tr, k, 0.4);
            assert!((seat - SEAT).abs() < 1e-3 && (face - 0.4).abs() < 0.01, "{k}: {seat} {face}");
        }
    }

    /// Nobody dances behind the list, however high the tower is.
    #[test]
    fn the_list_hides_nobody() {
        // how far over the middle the list ends, a step in front of the eye
        let list = (1.0 - LIST) * 0.46 / ((1.0 - LIST) * 1.25);
        let a = Arc::new(wave(200));
        let tr = track(&a);
        for act in [Act::Goblin(Mood::Cheer), Act::Script(a.clone()), Act::Seeing] {
            let mut top = (0.0f32, 0.0);
            for i in 0..56 * 6 {
                let tick = i as f32 / 6.0;
                let toil = [Toil::Forge, Toil::Crank, Toil::Snip, Toil::Search, Toil::Haul, Toil::Cheer, Toil::Ask, Toil::Puzzle][i % 8];
                let work = Work { toil, k: 1.0, tick, turns: tick, secs: tick, left: (i % 50) as f32 / 49.0, ..Work::NONE };
                let toils = Shot { pose: Pose::default().working(&work), work, ..shot(&act, &tr) };
                let shot = Shot { pose: Pose::default().dancing(tick, 1.0), ..shot(&act, &tr) };
                let st = arrange(&shot, &Rc::default());
                let at_work = arrange(&toils, &st.band);
                for p in st.him.iter().chain(&st.band.tris).chain(&at_work.him).flat_map(|t| t.p) {
                    top = if -p[1] / p[2] > top.0 { (-p[1] / p[2], tick) } else { top };
                }
            }
            assert!(top.0 < list, "{:?}: {} over {list} at tick {}", sign(&act), top.0, top.1);
        }
    }

    /// Every scene fills its frame, with whoever it is about in it.
    #[test]
    fn every_scene_is_drawn() {
        let afar = View::afar();
        let a = Arc::new(wave(80));
        let tr = track(&a);
        for act in [Act::Goblin(Mood::Idle), Act::Goblin(Mood::Sleep), Act::Script(a.clone()), Act::Seeing, Act::Name] {
            for (cut, ride) in [(0.0, None), (0.5, None), (1.0, None), (1.0, Some(0.5))] {
                let (dims, scale, mid) = ((240, 135), 100.0, (90.0, 82.0));
                let toil = match act {
                    Act::Goblin(Mood::Sleep) => Toil::Crank,
                    Act::Goblin(_) => Toil::Haul,
                    Act::Seeing => Toil::Lantern,
                    _ => Toil::Forge,
                };
                let work = Work { toil, k: if ride.is_none() { cut } else { 0.0 }, tick: 0.4, ..Work::NONE };
                let shot = Shot { cut, from: Some(&afar), ride, work, pose: Pose::default().working(&work), lit: cut, ..shot(&act, &tr) };
                let st = arrange(&shot, &Rc::default());
                let mut base = Frame::new(dims.0, dims.1, [0.0; 3]);
                backdrop(&mut base, &shot, &st, scale, mid);
                let mut f = base.cut((0, 0, dims.0, dims.1));
                moving(&mut f, &shot, &st, ALL, scale, mid);
                // the parts something moves in are those parts of the whole,
                // and nothing moves anywhere else
                let mut g = base.cut((0, 0, dims.0, dims.1));
                g.outline([0.0; 3]);
                let places = parts(&st, dims, scale, mid);
                for (i, part) in places.into_iter().enumerate().filter_map(|(i, p)| Some((i, p?))) {
                    let mut p = base.cut(part);
                    moving(&mut p, &shot, &st, cast(&places, i), scale, mid);
                    for (y, row) in p.px.chunks_exact(part.2).enumerate() {
                        let i = (part.1 + y) * dims.0 + part.0;
                        g.px[i..i + part.2].copy_from_slice(row);
                    }
                }
                let off = g.px.iter().zip(&f.px).filter(|(a, b)| a != b).count();
                assert!(off < 12, "{off} pixels differ at {cut} {ride:?}");
                if cut == 1.0 && !matches!(act, Act::Seeing) {
                    assert!(f.z.iter().filter(|z| **z < f32::MAX).count() > 300);
                }
            }
        }
    }
}
