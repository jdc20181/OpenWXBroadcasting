//! 3D clouds and storms (CWXB-117): fair-weather cumulus building, a supercell growing its tower
//! and anvil, a rain shaft and a snow squall, animated over time and seen by a slowly turning
//! camera. Clouds are built from lit puffs (soft spheres placed in 3D, sorted far to near, each
//! shaded by height and by the sun), which reads as a volume on the CPU renderer without a GPU.
//! Rain falls as streaks and snow as flakes below the cloud base. Shown through Graphics Studio's
//! diagram layer (`storm3d_*` names), which supplies the layer's time.

use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap, Point, Shader, SpreadMode, Stroke, Transform};

use super::camera::Camera;
use super::math::{v3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StormKind {
    Cumulus,
    Supercell,
    Rain,
    Snow,
}

impl StormKind {
    /// Diagram names and their picker labels.
    pub const NAMES: [(&'static str, &'static str); 4] = [
        ("storm3d_cumulus", "3D: fair-weather clouds building"),
        ("storm3d_supercell", "3D: supercell growing (tower, anvil, rain, lightning)"),
        ("storm3d_rain", "3D: storm with a rain shaft"),
        ("storm3d_snow", "3D: snow squall"),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "storm3d_cumulus" => Self::Cumulus,
            "storm3d_supercell" => Self::Supercell,
            "storm3d_rain" => Self::Rain,
            "storm3d_snow" => Self::Snow,
            _ => return None,
        })
    }
}

/// One soft sphere of cloud (km): centre, radius, how lit it is (0 shadowed base .. 1 sunlit top).
#[derive(Clone, Copy, Debug)]
pub struct Puff {
    pub p: Vec3,
    pub r: f32,
    pub lit: f32,
}

/// Small deterministic random numbers, so each frame builds the same cloud.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const BASE: f32 = 1.5;
/// Storm cloud base, set a little high so the rain shaft under it shows on screen.
const STORM_BASE: f32 = 2.6;

/// A heap cloud at (x, y): a flat base and a tower `height` km above it.
fn cumulus(out: &mut Vec<Puff>, rng: &mut Rng, x: f32, y: f32, width: f32, height: f32, dark: f32) {
    let n_base = (width * 4.0) as usize + 4;
    for _ in 0..n_base {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let d = rng.range(0.0, width * 0.5);
        out.push(Puff { p: v3(x + a.cos() * d, y + a.sin() * d, BASE + 0.3), r: rng.range(0.45, 0.75) * width * 0.45, lit: 0.25 - dark * 0.2 });
    }
    let levels = (height / 0.45).ceil().max(1.0) as usize;
    for k in 0..levels {
        let f = (k as f32 + 0.5) / levels as f32;
        let z = BASE + 0.5 + height * f;
        // Narrower towards the top, with cauliflower bumps.
        let ring = width * 0.5 * (1.0 - 0.45 * f);
        for _ in 0..3 {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let d = rng.range(0.0, ring * 0.7);
            out.push(Puff { p: v3(x + a.cos() * d, y + a.sin() * d, z), r: rng.range(0.5, 0.8) * ring.max(0.4), lit: 0.35 + 0.6 * f - dark * 0.25 });
        }
    }
}

/// The puffs of a storm at `t` seconds into its animation.
pub fn puffs(kind: StormKind, t: f32) -> Vec<Puff> {
    let mut out = Vec::new();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    match kind {
        StormKind::Cumulus => {
            for i in 0..8 {
                let (x, y) = (rng.range(-13.0, 13.0), rng.range(-3.0, 16.0));
                let start = i as f32 * 0.6;
                let grow = smooth((t - start) / 7.0);
                let width = rng.range(1.6, 3.2);
                let tall = rng.range(1.2, 3.0);
                cumulus(&mut out, &mut rng, x + t * 0.08, y, width * (0.5 + 0.5 * grow), 0.3 + tall * grow, 0.0);
            }
        }
        StormKind::Supercell | StormKind::Rain => {
            // The tower is nearly full height by 6 s, so the anvil has time to spread on air.
            let grow = smooth(t / 7.0);
            let top = 3.0 + 9.0 * grow;
            // A broad, flat, dark base: many puffs in a thin layer, each resting on the base line,
            // in a tone close to the tower's lower part, so the bottom reads as a level shelf
            // rather than one round bulb under the tower.
            for _ in 0..90 {
                let a = rng.range(0.0, std::f32::consts::TAU);
                let d = rng.range(0.0, 6.5).sqrt() * 6.5f32.sqrt();
                let r = rng.range(1.3, 1.8);
                out.push(Puff { p: v3(a.cos() * d + 2.0, a.sin() * d * 0.85, STORM_BASE + r * 0.85), r, lit: rng.range(0.14, 0.2) });
            }
            // The updraft tower: as wide as most of the base, swelling a little with height
            // (a real storm column is several miles across), so it never reads as a thin stalk.
            let levels = (top / 0.6) as usize;
            for k in 0..levels {
                let f = k as f32 / levels.max(1) as f32;
                let z = STORM_BASE + 1.0 + (top - 1.0) * f;
                let lean = f * 1.0;
                let ring = 3.8 + 1.0 * f;
                for _ in 0..9 {
                    let a = rng.range(0.0, std::f32::consts::TAU);
                    let d = rng.range(0.0, ring);
                    let r = rng.range(2.0, 3.0);
                    // Never below the flat base: the low puffs rest on it instead of bulging under it.
                    let z = z.max(STORM_BASE + 0.4 + r * 0.9);
                    out.push(Puff { p: v3(1.0 + lean + a.cos() * d, a.sin() * d, z), r, lit: 0.25 + 0.7 * f });
                }
            }
            // Anvil: once the tower reaches the top of the troposphere it flattens into a wide,
            // thin, flat-topped sheet. Most of it streams downwind, some backs upwind, and it is
            // much wider than the tower in every direction.
            let spread = smooth((t - 3.5) / 6.0);
            if spread > 0.0 && kind == StormKind::Supercell {
                let len = 18.0 * spread;
                let back = 4.5 * spread;
                let n = ((len + back) * 2.2) as usize + 1;
                for k in 0..n {
                    let f = k as f32 / n as f32;
                    let x = 2.0 - back + (len + back) * f;
                    // Downwind distance from the tower, 0 at the tower.
                    let down = ((x - 2.0) / len.max(0.1)).clamp(0.0, 1.0);
                    let half = 5.0 + 4.0 * down;
                    for _ in 0..6 {
                        out.push(Puff {
                            p: v3(x + rng.range(-0.8, 0.8), rng.range(-half, half), top - 0.5 + rng.range(-0.5, 0.3) - down * 0.4),
                            r: rng.range(1.5, 2.2) * (1.0 - 0.25 * down),
                            lit: 0.85 - 0.25 * down,
                        });
                    }
                }
                // Overshooting top.
                out.push(Puff { p: v3(2.0, 0.0, top + 0.8 * spread), r: 2.2, lit: 1.0 });
                // Wall cloud: a broad, shallow lowering of the base under the updraft.
                for _ in 0..12 {
                    let r = rng.range(1.0, 1.4);
                    out.push(Puff { p: v3(0.2 + rng.range(-1.8, 1.8), rng.range(-1.8, 1.8), STORM_BASE + r * 0.85 - 0.35 * spread), r, lit: 0.12 });
                }
            }
            if kind == StormKind::Rain {
                // Neighbouring cells along the line.
                for (x, y) in [(-9.0, 4.0), (9.0, 6.0)] {
                    cumulus(&mut out, &mut rng, x, y, 3.0, 2.0 + 4.0 * grow, 0.5);
                }
            }
        }
        StormKind::Snow => {
            // A low, wide, grey snow-squall deck.
            for _ in 0..140 {
                let (x, y) = (rng.range(-14.0, 14.0), rng.range(-4.0, 14.0));
                out.push(Puff { p: v3(x + t * 0.15, y, BASE + rng.range(-0.3, 1.4)), r: rng.range(1.0, 1.9), lit: rng.range(0.25, 0.6) });
            }
        }
    }
    out
}

/// The camera for a storm at `t`: a slow orbit so the 3D shape shows.
pub fn camera(kind: StormKind, t: f32) -> Camera {
    // Seen from near the ground, looking up a little, so the clouds stand against the sky. Close
    // enough that the storm fills the frame instead of sitting small on the horizon.
    let (target, dist, eye_z) = match kind {
        StormKind::Cumulus => (v3(0.0, 6.0, 2.4), 19.0, 0.3),
        StormKind::Supercell => (v3(6.5, 0.0, 6.5), 27.0, 0.4),
        StormKind::Rain => (v3(0.0, 2.0, 5.6), 27.0, 0.3),
        StormKind::Snow => (v3(0.0, 4.0, 1.6), 20.0, 0.3),
    };
    let b = (-25.0 + t * 2.0f32).to_radians();
    let eye = v3(target.x - b.sin() * dist, target.y - b.cos() * dist, eye_z);
    Camera { eye, target, up: v3(0.0, 0.0, 1.0), fov_y: 48f32.to_radians(), ..Camera::default() }
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color::from_rgba(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), a.clamp(0.0, 1.0)).unwrap_or(Color::TRANSPARENT)
}

/// Draw the storm into a `w` x `h` box (`tf` places the box; `time` in seconds; `opacity` 0..1).
#[allow(clippy::too_many_arguments)]
pub fn draw(pm: &mut Pixmap, tf: Transform, mask: Option<&Mask>, w: f32, h: f32, kind: StormKind, time: f32, opacity: f32) {
    let t = time.max(0.0);
    let cam = camera(kind, t);
    let aspect = w / h.max(1.0);
    let vp = cam.view_proj(aspect);
    let project = |p: Vec3| -> Option<(f32, f32, f32)> {
        let [x, y, _, cw] = vp.transform4(p);
        (cw > 0.05).then(|| ((x / cw * 0.5 + 0.5) * w, (1.0 - (y / cw * 0.5 + 0.5)) * h, cw))
    };
    let stormy = matches!(kind, StormKind::Supercell | StormKind::Rain);
    let snowy = kind == StormKind::Snow;
    // Sky and ground, split at the horizon.
    let (_, _, fwd) = cam.basis();
    let far = cam.eye + v3(fwd.x, fwd.y, 0.0).normalize() * 2000.0;
    let horizon = project(v3(far.x, far.y, 0.0)).map_or(h * 0.6, |p| p.1).clamp(0.0, h);
    let (sky_top, sky_low) = if stormy {
        ((0.20, 0.25, 0.33), (0.55, 0.60, 0.66))
    } else if snowy {
        ((0.48, 0.53, 0.60), (0.78, 0.81, 0.85))
    } else {
        ((0.18, 0.40, 0.72), (0.66, 0.80, 0.93))
    };
    let fill_grad = |pm: &mut Pixmap, y0: f32, y1: f32, a: (f32, f32, f32), b: (f32, f32, f32)| {
        if y1 - y0 < 0.5 {
            return;
        }
        let Some(rect) = tiny_skia::Rect::from_xywh(0.0, y0, w, y1 - y0) else { return };
        let mut paint = Paint { anti_alias: false, ..Paint::default() };
        paint.shader = LinearGradient::new(Point::from_xy(0.0, y0), Point::from_xy(0.0, y1), vec![GradientStop::new(0.0, rgba(a.0, a.1, a.2, opacity)), GradientStop::new(1.0, rgba(b.0, b.1, b.2, opacity))], SpreadMode::Pad, Transform::identity())
            .unwrap_or(Shader::SolidColor(rgba(a.0, a.1, a.2, opacity)));
        pm.fill_rect(rect, &paint, tf, mask);
    };
    fill_grad(pm, 0.0, horizon, sky_top, sky_low);
    let ground = if snowy { ((0.86, 0.88, 0.92), (0.70, 0.73, 0.78)) } else { ((0.30, 0.40, 0.28), (0.16, 0.24, 0.15)) };
    fill_grad(pm, horizon, h, ground.0, ground.1);

    // Precipitation under the cloud base (drawn before the cloud so the base sits on top).
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    match kind {
        StormKind::Supercell | StormKind::Rain => {
            let heavy = smooth((t - 1.0) / 4.0);
            // Under the base (forward flank for the supercell), so the shaft tops hide in the cloud.
            let (x0, x1, y0, y1) = if kind == StormKind::Supercell { (1.5, 7.5, -4.0, 4.0) } else { (-2.0, 5.0, -3.5, 3.5) };
            // Rain shaft: overlapping dark curtains from the cloud base to the ground, slanting
            // with the wind, darkest under the base and softer at the ground, so the shaft reads
            // as a grey wall against the sky.
            if heavy > 0.0 {
                // Many narrow, overlapping curtains: the edges fade out instead of ending in a line.
                for k in 0..16 {
                    let j = k as f32 / 15.0;
                    let (cx, cy) = (x0 + (x1 - x0) * (0.1 + 0.8 * rng.next()), y0 + (y1 - y0) * j);
                    let half = (x1 - x0) * rng.range(0.08, 0.2);
                    let corners = [
                        project(v3(cx - half, cy, STORM_BASE + 0.7)),
                        project(v3(cx + half, cy, STORM_BASE + 0.7)),
                        project(v3(cx + half - 0.8, cy, 0.0)),
                        project(v3(cx - half - 0.6, cy, 0.0)),
                    ];
                    let [Some(a), Some(b), Some(c), Some(d)] = corners else { continue };
                    let mut pb = PathBuilder::new();
                    pb.move_to(a.0, a.1);
                    pb.line_to(b.0, b.1);
                    pb.line_to(c.0, c.1);
                    pb.line_to(d.0, d.1);
                    pb.close();
                    let Some(path) = pb.finish() else { continue };
                    let alpha = 0.15 * heavy * opacity;
                    let mut paint = Paint::default();
                    paint.shader = LinearGradient::new(
                        Point::from_xy(0.0, a.1.min(b.1)),
                        Point::from_xy(0.0, c.1.max(d.1)),
                        vec![GradientStop::new(0.0, rgba(0.30, 0.34, 0.42, alpha)), GradientStop::new(1.0, rgba(0.42, 0.46, 0.54, alpha * 0.55))],
                        SpreadMode::Pad,
                        Transform::identity(),
                    )
                    .unwrap_or(Shader::SolidColor(rgba(0.30, 0.34, 0.42, alpha)));
                    pm.fill_path(&path, &paint, FillRule::Winding, tf, mask);
                }
            }
            for _ in 0..(520.0 * heavy) as usize {
                let (x, y, phase) = (rng.range(x0, x1), rng.range(y0, y1), rng.next());
                let z = STORM_BASE - ((t * 2.4 + phase * STORM_BASE) % STORM_BASE);
                if let (Some(a), Some(b)) = (project(v3(x, y, z)), project(v3(x - 0.08, y, (z - 0.4).max(0.0)))) {
                    let width = (w / a.2.max(1.0) * 0.06).clamp(1.0, 2.5);
                    stroke(pm, tf, mask, &[(a.0, a.1), (b.0, b.1)], rgba(0.50, 0.56, 0.66, 0.45 * opacity), width);
                }
            }
        }
        StormKind::Snow => {
            for _ in 0..900 {
                let (x, y, phase) = (rng.range(-12.0, 12.0), rng.range(-4.0, 12.0), rng.next());
                let z = BASE - ((t * 0.35 + phase * BASE) % BASE);
                let sway = (t * 1.3 + phase * 40.0).sin() * 0.12;
                if let Some(p) = project(v3(x + sway + t * 0.15, y, z)) {
                    let r = (w * 0.05 / p.2).clamp(0.8, 3.5);
                    if let Some(path) = PathBuilder::from_circle(p.0, p.1, r) {
                        let mut paint = Paint::default();
                        paint.set_color(rgba(1.0, 1.0, 1.0, 0.85 * opacity));
                        pm.fill_path(&path, &paint, FillRule::Winding, tf, mask);
                    }
                }
            }
        }
        StormKind::Cumulus => {}
    }

    // Lightning: a short flash now and then once the storm is tall.
    let flash = stormy && t > 6.0 && ((t * 0.37).fract() < 0.04);
    // Cloud puffs, far to near.
    let tan = (cam.fov_y / 2.0).tan();
    let mut list: Vec<(f32, f32, f32, f32, f32)> = puffs(kind, t)
        .into_iter()
        .filter_map(|pf| {
            let (x, y, d) = project(pf.p)?;
            let r = pf.r / (d * tan) * h * 0.5;
            (r > 0.3).then_some((d, x, y, r, pf.lit))
        })
        .collect();
    list.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (lit_c, shade_c) = if stormy {
        ((0.93, 0.94, 0.96), (0.28, 0.30, 0.35))
    } else if snowy {
        ((0.86, 0.88, 0.91), (0.50, 0.53, 0.58))
    } else {
        ((1.0, 1.0, 1.0), (0.62, 0.67, 0.75))
    };
    // Clouds used to read as stacks of balls. Now each puff is a soft,
    // rimless blob broken up by billowy noise, brighter on top and darker underneath, blended into
    // its neighbours, so a cloud reads as one lumpy volume with wispy edges instead of discs.
    // Drawn at three quarters of the layer's on-screen size (clouds are soft) and scaled up.
    let sx = (tf.sx * tf.sx + tf.ky * tf.ky).sqrt().max(0.05);
    let sy = (tf.kx * tf.kx + tf.sy * tf.sy).sqrt().max(0.05);
    let (cw, ch) = (((w * sx * 0.75).round() as usize).clamp(8, 1920), ((h * sy * 0.75).round() as usize).clamp(8, 1080));
    let (kx, ky) = (cw as f32 / w.max(1.0), ch as f32 / h.max(1.0));
    let mut layer = vec![[0f32; 4]; cw * ch];
    let noise = cloud_noise();
    for (i, (_, x, y, r, lit)) in list.into_iter().enumerate() {
        let lit = if flash { (lit + 0.35).min(1.0) } else { lit };
        let (x, y, r) = (x * kx, y * ky, r * kx.max(ky) * 1.15);
        if r < 0.5 {
            continue;
        }
        // Each puff samples the noise at its own offset, so neighbours don't repeat.
        let (ox, oy) = ((i * 37 % 256) as f32, (i * 91 % 256) as f32);
        let scale = 48.0 / r.max(4.0);
        let (x0, x1) = ((x - r).floor().max(0.0) as usize, ((x + r).ceil().max(0.0) as usize).min(cw));
        let (y0, y1) = ((y - r).floor().max(0.0) as usize, ((y + r).ceil().max(0.0) as usize).min(ch));
        for py in y0..y1 {
            let dy = (py as f32 + 0.5 - y) / r;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - x) / r;
                let d2 = dx * dx + dy * dy;
                if d2 >= 1.0 {
                    continue;
                }
                let n = noise_at(noise, ox + (px as f32 - x) * scale * 0.25, oy + (py as f32 - y) * scale * 0.25);
                // Soft core; the noise eats into the edge for a billowy, wispy outline.
                let core = (1.0 - d2).powf(1.1);
                let a = ((core * 1.7 + (n - 0.5) * 1.9 * core.sqrt()) - 0.22).clamp(0.0, 1.0) * 0.95 * opacity;
                if a <= 0.003 {
                    continue;
                }
                // Lit from above: tops brighter, undersides darker, a little texture from the noise.
                let k = (lit + (-dy) * 0.26 + (n - 0.5) * 0.30).clamp(0.0, 1.0);
                let c = [shade_c.0 + (lit_c.0 - shade_c.0) * k, shade_c.1 + (lit_c.1 - shade_c.1) * k, shade_c.2 + (lit_c.2 - shade_c.2) * k];
                let dst = &mut layer[py * cw + px];
                for j in 0..3 {
                    dst[j] = c[j] * a + dst[j] * (1.0 - a);
                }
                dst[3] = a + dst[3] * (1.0 - a);
            }
        }
    }
    if let Some(mut clouds) = Pixmap::new(cw as u32, ch as u32) {
        for (px, v) in clouds.pixels_mut().iter_mut().zip(&layer) {
            let a = v[3].clamp(0.0, 1.0);
            let q = |c: f32| (c.clamp(0.0, a) * 255.0).round() as u8;
            if let Some(c) = tiny_skia::PremultipliedColorU8::from_rgba(q(v[0]), q(v[1]), q(v[2]), (a * 255.0).round() as u8) {
                *px = c;
            }
        }
        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..tiny_skia::PixmapPaint::default() };
        pm.draw_pixmap(0, 0, clouds.as_ref(), &paint, tf.pre_scale(1.0 / kx, 1.0 / ky), mask);
    }
    if flash {
        let mut pts = Vec::new();
        let (mut x, mut y) = (3.5 + ((t * 0.37).floor() * 1.7).sin() * 2.0, 0.0);
        for k in 0..=8 {
            let z = STORM_BASE * (1.0 - k as f32 / 8.0);
            if let Some(p) = project(v3(x, y, z)) {
                pts.push((p.0, p.1));
            }
            x += ((k as f32 * 2.3 + t).sin()) * 0.35;
            y += ((k as f32 * 1.7).cos()) * 0.2;
        }
        stroke(pm, tf, mask, &pts, rgba(1.0, 0.97, 0.75, opacity), 3.0);
        stroke(pm, tf, mask, &pts, rgba(1.0, 1.0, 1.0, 0.35 * opacity), 9.0);
    }
}

/// A 256 x 256 tiling billow noise (four octaves of value noise, 0..1), made once.
fn cloud_noise() -> &'static [f32] {
    static NOISE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    NOISE.get_or_init(|| {
        const N: usize = 256;
        let hash = |x: usize, y: usize, o: usize| -> f32 {
            let mut h = (x as u64 & 255) * 374_761_393 + (y as u64 & 255) * 668_265_263 + o as u64 * 2_147_483_647;
            h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
            ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
        };
        let mut out = vec![0f32; N * N];
        let mut total = 0.0;
        for (o, (cell, amp)) in [(32usize, 0.5f32), (16, 0.25), (8, 0.15), (4, 0.10)].into_iter().enumerate() {
            total += amp;
            let cells = N / cell;
            for y in 0..N {
                for x in 0..N {
                    let (gx, gy) = (x / cell, y / cell);
                    let (fx, fy) = ((x % cell) as f32 / cell as f32, (y % cell) as f32 / cell as f32);
                    let (sx, sy) = (smooth(fx), smooth(fy));
                    let v = |a: usize, b: usize| hash(a % cells, b % cells, o);
                    let top = v(gx, gy) + (v(gx + 1, gy) - v(gx, gy)) * sx;
                    let bot = v(gx, gy + 1) + (v(gx + 1, gy + 1) - v(gx, gy + 1)) * sx;
                    // Billows: folded noise gives rounded heaps with creases between them.
                    let val = top + (bot - top) * sy;
                    out[y * N + x] += (1.0 - (val * 2.0 - 1.0).abs()) * amp;
                }
            }
        }
        out.iter_mut().for_each(|v| *v /= total);
        out
    })
}

/// Bilinear sample of the tiling noise at (x, y) (texels, wraps).
fn noise_at(noise: &[f32], x: f32, y: f32) -> f32 {
    const N: usize = 256;
    let (fx, fy) = (x.rem_euclid(N as f32), y.rem_euclid(N as f32));
    let (x0, y0) = (fx as usize % N, fy as usize % N);
    let (x1, y1) = ((x0 + 1) % N, (y0 + 1) % N);
    let (tx, ty) = (fx.fract(), fy.fract());
    let a = noise[y0 * N + x0] + (noise[y0 * N + x1] - noise[y0 * N + x0]) * tx;
    let b = noise[y1 * N + x0] + (noise[y1 * N + x1] - noise[y1 * N + x0]) * tx;
    a + (b - a) * ty
}

fn stroke(pm: &mut Pixmap, tf: Transform, mask: Option<&Mask>, pts: &[(f32, f32)], color: Color, width: f32) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for p in &pts[1..] {
        pb.line_to(p.0, p.1);
    }
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color(color);
    pm.stroke_path(&path, &paint, &Stroke { width, ..Stroke::default() }, tf, mask);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storms_grow_and_draw() {
        // The supercell tower rises and its anvil appears.
        let top = |t| puffs(StormKind::Supercell, t).iter().map(|p| p.p.z).fold(0.0, f32::max);
        assert!(top(12.0) > top(1.0) + 5.0);
        assert!(puffs(StormKind::Supercell, 12.0).len() > puffs(StormKind::Supercell, 1.0).len());
        for (name, _) in StormKind::NAMES {
            let kind = StormKind::from_name(name).unwrap();
            let mut pm = Pixmap::new(480, 270).unwrap();
            draw(&mut pm, Transform::identity(), None, 480.0, 270.0, kind, 10.0, 1.0);
            // Something was drawn over most of the frame, and not all one colour.
            let px = pm.pixels();
            assert!(px.iter().filter(|p| p.alpha() > 0).count() > px.len() * 9 / 10, "{name}");
            assert!(px.iter().any(|p| p.red() != px[0].red()), "{name}");
            if let Some(dir) = std::env::var_os("CWX_STORM3D_DIR") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                let mut big = Pixmap::new(1280, 720).unwrap();
                for (i, t) in [2.0f32, 6.0, 12.0].into_iter().enumerate() {
                    big.fill(Color::TRANSPARENT);
                    draw(&mut big, Transform::identity(), None, 1280.0, 720.0, kind, t, 1.0);
                    big.save_png(dir.join(format!("{name}-{i}.png"))).unwrap();
                }
            }
        }
    }
}
