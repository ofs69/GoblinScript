//! The VR preview: ffmpeg's `v360=output=flat` mapping, per pixel, on the CPU.
//!
//! The aiming screen projects the eye frames itself, so a drag redraws instead
//! of asking ffmpeg for a picture. It has to be the SAME picture, or aiming on
//! it would be aiming at something the draft never renders: the axes, the
//! rotation order and the smearing past the lens edge are all v360's.
//!
//! The axes: x right, y down, z forward. A viewport pixel is a ray through a
//! rectilinear lens, the ray is turned by `Ry(yaw) * Rp(pitch) * Rr(roll)`, and
//! the turned ray lands somewhere on the eye.

use crate::vr::Config;

type M3 = [[f64; 3]; 3];

fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// `Ry(yaw) * Rp(pitch) * Rr(roll)`, degrees in.
fn rotation(yaw: f64, pitch: f64, roll: f64) -> M3 {
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    let (sr, cr) = roll.to_radians().sin_cos();
    let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let rp = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
    let rr = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
    mul(&mul(&ry, &rp), &rr)
}

/// Everything about an aim that turns a viewport position into a place on the
/// eye.
#[derive(Clone, Copy)]
struct Lens {
    r: M3,
    tx: f64,
    ty: f64,
    kind: Kind,
    /// Half the lens's own field of view, radians (fisheye only).
    half: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// 180 degrees across the frame.
    Half,
    /// 360 degrees across the frame.
    Full,
    Fisheye,
}

impl Lens {
    fn new(cfg: &Config) -> Lens {
        Lens {
            r: rotation(cfg.aim.yaw, cfg.aim.pitch, cfg.roll),
            tx: (cfg.h_fov.to_radians() / 2.0).tan(),
            ty: (cfg.v_fov_eff().to_radians() / 2.0).tan(),
            kind: match cfg.projection.as_str() {
                "fisheye" => Kind::Fisheye,
                "equirect" => Kind::Full,
                _ => Kind::Half,
            },
            half: cfg.ih_fov.to_radians() / 2.0,
        }
    }

    /// The direction a viewport position looks in; `x` and `y` in [-1, 1].
    fn ray(&self, x: f64, y: f64) -> [f64; 3] {
        let v = [x * self.tx, y * self.ty, 1.0];
        let n = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
        std::array::from_fn(|i| {
            (self.r[i][0] * v[0] + self.r[i][1] * v[1] + self.r[i][2] * v[2]) / n
        })
    }

    /// Where that direction lands on the eye, as fractions of it. Unclamped:
    /// the caller smears the edge, exactly as the render does.
    fn uv(&self, d: [f64; 3]) -> (f64, f64) {
        use std::f64::consts::PI;
        match self.kind {
            Kind::Fisheye => {
                let theta = d[2].clamp(-1.0, 1.0).acos();
                let r = theta / self.half * 0.5;
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                if l < 1e-9 {
                    (0.5, 0.5)
                } else {
                    (0.5 + d[0] / l * r, 0.5 + d[1] / l * r)
                }
            }
            k => {
                let span = if k == Kind::Full { 2.0 * PI } else { PI };
                (
                    d[0].atan2(d[2]) / span + 0.5,
                    d[1].clamp(-1.0, 1.0).asin() / PI + 0.5,
                )
            }
        }
    }

    /// Does that direction leave what the lens recorded?
    fn past_edge(&self, d: [f64; 3]) -> bool {
        match self.kind {
            Kind::Full => false,
            Kind::Half => d[0].atan2(d[2]).abs() > std::f64::consts::FRAC_PI_2,
            Kind::Fisheye => d[2].clamp(-1.0, 1.0).acos() > self.half,
        }
    }
}

/// A `w` x `h` BGRA viewport of a `src` eye (BGRA, `sw` x `sh`) at the aim.
pub fn project(cfg: &Config, src: &[u8], sw: usize, sh: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![255u8; w * h * 4];
    if sw == 0 || sh == 0 || w == 0 || h == 0 || src.len() < sw * sh * 4 {
        return out;
    }
    let lens = Lens::new(cfg);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
    let band = h.div_ceil(threads);
    std::thread::scope(|sc| {
        for (b, rows) in out.chunks_mut(band * w * 4).enumerate() {
            sc.spawn(move || {
                for (dy, row) in rows.chunks_exact_mut(w * 4).enumerate() {
                    let y = (2 * (b * band + dy) + 1) as f64 / h as f64 - 1.0;
                    for (x, px) in row.chunks_exact_mut(4).enumerate() {
                        let x = (2 * x + 1) as f64 / w as f64 - 1.0;
                        let (u, v) = lens.uv(lens.ray(x, y));
                        sample(src, sw, sh, u, v, px);
                    }
                }
            });
        }
    });
    out
}

/// Bilinear, clamped to the edge: past it the last pixel repeats, which is the
/// smear an over-aimed render shows.
fn sample(src: &[u8], sw: usize, sh: usize, u: f64, v: f64, out: &mut [u8]) {
    let fx = (u.clamp(0.0, 1.0) * sw as f64 - 0.5).clamp(0.0, (sw - 1) as f64);
    let fy = (v.clamp(0.0, 1.0) * sh as f64 - 0.5).clamp(0.0, (sh - 1) as f64);
    let (x0, y0) = (fx as usize, fy as usize);
    let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
    let (ax, ay) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
    let at = |x: usize, y: usize| &src[(y * sw + x) * 4..(y * sw + x) * 4 + 3];
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    for i in 0..3 {
        let top = a[i] as f32 * (1.0 - ax) + b[i] as f32 * ax;
        let bot = c[i] as f32 * (1.0 - ax) + d[i] as f32 * ax;
        out[i] = (top * (1.0 - ay) + bot * ay + 0.5) as u8;
    }
}

/// The share of the viewport that looks past what the lens recorded -- where
/// the draft would read a smear. On a coarse grid: a warning, not a
/// measurement.
pub fn past_edge(cfg: &Config) -> f64 {
    const NX: usize = 41;
    const NY: usize = 23;
    let lens = Lens::new(cfg);
    let out = (0..NY)
        .flat_map(|j| (0..NX).map(move |i| (i, j)))
        .filter(|&(i, j)| {
            let x = (2 * i + 1) as f64 / NX as f64 - 1.0;
            let y = (2 * j + 1) as f64 / NY as f64 - 1.0;
            lens.past_edge(lens.ray(x, y))
        })
        .count();
    out as f64 / (NX * NY) as f64
}

/// The viewport's outline on the eye, as fractions of it: what the panorama
/// draws, so the aim shows where on the whole picture it is.
pub fn outline(cfg: &Config) -> Vec<(f64, f64)> {
    const N: usize = 24;
    let lens = Lens::new(cfg);
    let side = |a: (f64, f64), b: (f64, f64)| {
        (0..N).map(move |i| {
            let k = i as f64 / N as f64;
            (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)
        })
    };
    side((-1.0, -1.0), (1.0, -1.0))
        .chain(side((1.0, -1.0), (1.0, 1.0)))
        .chain(side((1.0, 1.0), (-1.0, 1.0)))
        .chain(side((-1.0, 1.0), (-1.0, -1.0)))
        .map(|(x, y)| {
            let (u, v) = lens.uv(lens.ray(x, y));
            (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0))
        })
        .collect()
}

/// The aim that puts a place on the eye at the viewport's centre: a click on
/// the panorama. Yaw and pitch, degrees.
pub fn aim_at(cfg: &Config, u: f64, v: f64) -> (f64, f64) {
    let d = match cfg.projection.as_str() {
        "fisheye" => {
            let (dx, dy) = ((u - 0.5) * 2.0, (v - 0.5) * 2.0);
            let r = (dx * dx + dy * dy).sqrt();
            let theta = (r * cfg.ih_fov.to_radians() / 2.0).min(std::f64::consts::PI);
            if r < 1e-9 {
                [0.0, 0.0, 1.0]
            } else {
                [dx / r * theta.sin(), dy / r * theta.sin(), theta.cos()]
            }
        }
        p => {
            let span = if p == "equirect" { 360.0_f64 } else { 180.0 };
            let lon = ((u - 0.5) * span).to_radians();
            let lat = ((v - 0.5) * 180.0).to_radians();
            [lon.sin() * lat.cos(), lat.sin(), lon.cos() * lat.cos()]
        }
    };
    // forward is Ry(yaw) * Rp(pitch) * z = (sin y cos p, -sin p, cos y cos p)
    let pitch = (-d[1]).clamp(-1.0, 1.0).asin().to_degrees();
    (d[0].atan2(d[2]).to_degrees(), pitch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vr::Aim;

    fn cfg(projection: &str, yaw: f64, pitch: f64) -> Config {
        Config { projection: projection.into(), aim: Aim { yaw, pitch }, ..Config::default() }
    }

    #[test]
    fn straight_ahead_is_the_middle_of_the_eye() {
        for p in ["hequirect", "equirect", "fisheye"] {
            let l = Lens::new(&cfg(p, 0.0, 0.0));
            let (u, v) = l.uv(l.ray(0.0, 0.0));
            assert!((u - 0.5).abs() < 1e-9 && (v - 0.5).abs() < 1e-9, "{p}: {u},{v}");
        }
    }

    // A click on the panorama has to centre what was clicked, on every lens.
    #[test]
    fn a_click_on_the_panorama_centres_that_place() {
        for p in ["hequirect", "equirect", "fisheye"] {
            for (u, v) in [(0.3, 0.6), (0.62, 0.41), (0.5, 0.75)] {
                let (yaw, pitch) = aim_at(&cfg(p, 0.0, 0.0), u, v);
                let l = Lens::new(&cfg(p, yaw, pitch));
                let got = l.uv(l.ray(0.0, 0.0));
                assert!(
                    (got.0 - u).abs() < 1e-6 && (got.1 - v).abs() < 1e-6,
                    "{p}: asked for {u},{v}, got {got:?}"
                );
            }
        }
    }

    #[test]
    fn only_an_aim_past_the_lens_smears() {
        assert_eq!(past_edge(&cfg("hequirect", 0.0, 0.0)), 0.0);
        assert!(past_edge(&cfg("hequirect", 80.0, 0.0)) > 0.3);
        assert_eq!(past_edge(&cfg("equirect", 170.0, 0.0)), 0.0);
    }

    /// The preview against the engine the draft renders with. Skipped where
    /// ffmpeg is not installed, like the other tests that need it.
    #[test]
    fn the_preview_is_what_v360_renders() {
        if crate::ffmpeg::have_tools().is_err() {
            return;
        }
        // smooth on purpose: the two sample differently at a hard edge, and
        // what is under test is WHERE they look
        let (sw, sh) = (640usize, 640usize);
        let mut px = vec![255u8; sw * sh * 4];
        for y in 0..sh {
            for x in 0..sw {
                let p = &mut px[(y * sw + x) * 4..][..4];
                p[0] = (x * 255 / sw) as u8;
                p[1] = (y * 255 / sh) as u8;
                p[2] = ((x + y) * 255 / (sw + sh)) as u8;
            }
        }
        let eye = crate::vr::Eye { w: sw, h: sh, px };
        for c in [
            cfg("hequirect", 0.0, -29.0),
            cfg("hequirect", 35.0, 12.0),
            Config { roll: 15.0, ..cfg("hequirect", -20.0, 5.0) },
            cfg("equirect", 100.0, -40.0),
            Config { ih_fov: 190.0, ..cfg("fisheye", 20.0, -25.0) },
        ] {
            let (w, h) = (320usize, 180usize);
            let ours = project(&c, &eye.px, sw, sh, w, h);
            let theirs = crate::vr::reference(&eye, &c, w, h, &|| true).expect("v360 renders");
            let worst = ours
                .chunks_exact(4)
                .zip(theirs.chunks_exact(4))
                .map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap())
                .max()
                .unwrap();
            assert!(worst <= 6, "{} {:?}: off by {worst}", c.projection, c.aim);
        }
    }
}
