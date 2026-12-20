//! Off-screen CPU renderer: triangles with a depth buffer into a premultiplied tiny-skia
//! `Pixmap` (transparent where nothing is drawn), so Program can composite it like any other
//! layer.
//!
//! Quality pass:
//! - drawn at twice the size each way and averaged down, so edges are smooth (anti-aliased);
//! - light worked out at every corner and blended across each triangle: the sun, a soft sky light
//!   from above and a dimmer bounce from the ground, a gentle shine, and darker low down (contact
//!   shading), instead of one flat colour per triangle;
//! - distant surfaces fade toward a light haze;
//! - soft shadows on the ground: each object's outline is cast along the sun onto the ground
//!   surface it covers.

use tiny_skia::Pixmap;

use super::camera::Camera;
use super::math::{Mat4, Vec3};
use super::scene::Scene;

/// Haze colour (linear 0..1): a pale sky blue.
const HAZE: [f32; 3] = [0.66, 0.73, 0.82];
/// How dark a ground shadow is (share of the light kept).
const SHADOW_KEEP: f32 = 0.58;

/// Draw `scene` seen from `camera` into a new `width` x `height` pixmap.
pub fn render(scene: &Scene, camera: &Camera, width: u32, height: u32) -> Option<Pixmap> {
    let mut pm = Pixmap::new(width, height)?;
    render_into(&mut pm, scene, camera);
    Some(pm)
}

/// Draw `scene` over what is already in `pm` (depth starts empty).
pub fn render_into(pm: &mut Pixmap, scene: &Scene, camera: &Camera) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    if w == 0 || h == 0 {
        return;
    }
    // Twice the size each way up to about 1080p (4x the pixels); a 4K object draws at its size.
    let ss = if w * h <= 1920 * 1088 { 2 } else { 1 };
    let (sw, sh) = (w * ss, h * ss);
    let mut color = vec![[0f32; 4]; sw * sh];
    let mut depth = vec![f32::INFINITY; sw * sh];
    let aspect = w as f32 / h as f32;
    let vp = camera.view_proj(aspect);
    let mut meshes = Vec::new();
    scene.root.flatten(Mat4::IDENTITY, &mut meshes);
    let light = scene.light;
    let to_light = -light.direction.normalize();
    // Haze starts a little beyond the subject: distances are relative to the camera's orbit.
    let subject = (camera.eye - camera.target).length().max(0.1);
    let project = |mvp: &Mat4, p: Vec3| -> Option<(f32, f32, f32)> {
        let [x, y, z, cw] = mvp.transform4(p);
        (cw > 1e-4).then(|| ((x / cw * 0.5 + 0.5) * sw as f32, (1.0 - (y / cw * 0.5 + 0.5)) * sh as f32, z / cw * 0.5 + 0.5))
    };

    for (world, mesh) in &meshes {
        let mvp = vp * *world;
        let screen: Vec<Option<(f32, f32, f32)>> = mesh.positions.iter().map(|p| project(&mvp, *p)).collect();
        // Lit colour at each corner.
        let shade: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let wp = world.transform_point(*p);
                let n = mesh.normals.get(i).map(|n| world.transform_dir(*n).normalize()).unwrap_or(super::math::v3(0.0, 0.0, 1.0));
                let lambert = n.dot(to_light).max(0.0);
                // Soft sky light from above, a dimmer bounce from the ground below.
                let fill = light.ambient * (0.62 + 0.58 * (0.5 + 0.5 * n.z));
                // Contact shading: a little darker in the first metre or so above the ground.
                let contact = 0.78 + 0.22 * (wp.z / 1.2).clamp(0.0, 1.0);
                let k = (fill + (1.0 - light.ambient) * lambert * 1.08) * contact;
                let view = (camera.eye - wp).normalize();
                let half = (to_light + view).normalize();
                let shine = n.dot(half).max(0.0).powf(28.0) * 0.16 * (lambert > 0.0) as u8 as f32;
                let fog = (((camera.eye - wp).length() / subject - 0.95) * 0.32).clamp(0.0, 0.42);
                std::array::from_fn(|c| {
                    let lit = (mesh.color[c] * light.color[c] * k + shine).clamp(0.0, 1.0);
                    lit * (1.0 - fog) + HAZE[c] * fog
                })
            })
            .collect();
        let alpha = mesh.color[3].clamp(0.0, 1.0);
        for tri in mesh.indices.chunks_exact(3) {
            let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            let (Some(a), Some(b), Some(c)) = (screen.get(idx[0]).copied().flatten(), screen.get(idx[1]).copied().flatten(), screen.get(idx[2]).copied().flatten()) else { continue };
            let (Some(ca), Some(cb), Some(cc)) = (shade.get(idx[0]), shade.get(idx[1]), shade.get(idx[2])) else { continue };
            fill_triangle(&mut color, &mut depth, sw, sh, [a, b, c], [*ca, *cb, *cc], alpha);
        }
    }

    shadows(&mut color, &depth, sw, sh, &meshes, &vp, light.direction, &project);

    // Average down to the output size and lay it over what is already there.
    let data = pm.data_mut();
    let inv = 1.0 / (ss * ss) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for dy in 0..ss {
                let row = (y * ss + dy) * sw;
                for dx in 0..ss {
                    let s = color[row + x * ss + dx];
                    for k in 0..4 {
                        acc[k] += s[k];
                    }
                }
            }
            let a = acc[3] * inv;
            if a <= 0.0 {
                continue;
            }
            let o = (y * w + x) * 4;
            for k in 0..4 {
                let src = acc[k] * inv * 255.0;
                data[o + k] = (src + data[o + k] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            }
            // Premultiplied colour never exceeds alpha.
            for k in 0..3 {
                data[o + k] = data[o + k].min(data[o + 3]);
            }
        }
    }
}

/// Soft ground shadows: every opaque triangle above the ground is cast along the sun onto the
/// plane z = 0; where the visible surface there is that ground, it is darkened. The shadow
/// outline is blurred a little so it reads as soft daylight shadow.
#[allow(clippy::too_many_arguments)]
fn shadows(color: &mut [[f32; 4]], depth: &[f32], sw: usize, sh: usize, meshes: &[(Mat4, &super::scene::Mesh)], vp: &Mat4, sun: Vec3, project: &impl Fn(&Mat4, Vec3) -> Option<(f32, f32, f32)>) {
    let dir = sun.normalize();
    if dir.z > -0.05 {
        return; // sun at or below the horizon
    }
    let mut cover = vec![0f32; sw * sh];
    let mut any = false;
    for (world, mesh) in meshes {
        if mesh.color[3] < 0.99 {
            continue; // see-through surfaces (water) cast none
        }
        let pts: Vec<Vec3> = mesh.positions.iter().map(|p| world.transform_point(*p)).collect();
        for tri in mesh.indices.chunks_exact(3) {
            let corners = [tri[0] as usize, tri[1] as usize, tri[2] as usize].map(|i| pts.get(i).copied());
            let [Some(a), Some(b), Some(c)] = corners else { continue };
            if a.z.max(b.z).max(c.z) <= 0.02 {
                continue; // the ground itself
            }
            let onto = |p: Vec3| p - dir * (p.z.max(0.0) / dir.z);
            let (Some(pa), Some(pb), Some(pc)) = (project(vp, onto(a)), project(vp, onto(b)), project(vp, onto(c))) else { continue };
            any |= mark_ground(&mut cover, depth, sw, sh, [pa, pb, pc]);
        }
    }
    if !any {
        return;
    }
    // Two box blurs (about a 5-pixel soft edge at the supersampled size).
    let blurred = box_blur(&box_blur(&cover, sw, sh, 2), sw, sh, 2);
    for (i, px) in color.iter_mut().enumerate() {
        let s = blurred[i];
        if s > 0.0 && px[3] > 0.0 {
            let keep = 1.0 - (1.0 - SHADOW_KEEP) * s.min(1.0);
            for k in 0..3 {
                px[k] *= keep;
            }
        }
    }
}

/// Marks covered pixels whose visible surface is the ground at the shadow's own depth.
fn mark_ground(cover: &mut [f32], depth: &[f32], w: usize, h: usize, [a, b, c]: [(f32, f32, f32); 3]) -> bool {
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-6 {
        return false;
    }
    let (x0, x1) = (a.0.min(b.0).min(c.0).floor().max(0.0) as usize, (a.0.max(b.0).max(c.0).ceil().max(0.0) as usize).min(w));
    let (y0, y1) = (a.1.min(b.1).min(c.1).floor().max(0.0) as usize, (a.1.max(b.1).max(c.1).ceil().max(0.0) as usize).min(h));
    let mut any = false;
    for y in y0..y1 {
        let py = y as f32 + 0.5;
        for x in x0..x1 {
            let pxf = x as f32 + 0.5;
            let w0 = ((b.0 - pxf) * (c.1 - py) - (b.1 - py) * (c.0 - pxf)) / area;
            let w1 = ((c.0 - pxf) * (a.1 - py) - (c.1 - py) * (a.0 - pxf)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
            let i = y * w + x;
            // The ground is what's visible here when its depth matches the cast point's.
            let d = depth[i];
            if d.is_finite() && (d - z).abs() <= 0.0025 * (1.0 - z).max(0.02) + 1e-5 {
                cover[i] = 1.0;
                any = true;
            }
        }
    }
    any
}

fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut tmp = vec![0f32; src.len()];
    let mut out = vec![0f32; src.len()];
    let span = (2 * r + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut sum: f32 = (0..=r.min(w - 1)).map(|x| row[x]).sum::<f32>() + row[0] * r as f32;
        for x in 0..w {
            tmp[y * w + x] = sum / span;
            let add = row[(x + r + 1).min(w - 1)];
            let sub = row[x.saturating_sub(r)];
            sum += add - sub;
        }
    }
    for x in 0..w {
        let col = |y: usize| tmp[y * w + x];
        let mut sum: f32 = (0..=r.min(h - 1)).map(col).sum::<f32>() + col(0) * r as f32;
        for y in 0..h {
            out[y * w + x] = sum / span;
            let add = col((y + r + 1).min(h - 1));
            let sub = col(y.saturating_sub(r));
            sum += add - sub;
        }
    }
    out
}

/// One triangle with its corner colours blended across it (premultiplied, over what's there).
fn fill_triangle(color: &mut [[f32; 4]], depth: &mut [f32], w: usize, h: usize, [a, b, c]: [(f32, f32, f32); 3], [ca, cb, cc]: [[f32; 3]; 3], alpha: f32) {
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-6 {
        return;
    }
    let (x0, x1) = (a.0.min(b.0).min(c.0).floor().max(0.0) as usize, (a.0.max(b.0).max(c.0).ceil().max(0.0) as usize).min(w));
    let (y0, y1) = (a.1.min(b.1).min(c.1).floor().max(0.0) as usize, (a.1.max(b.1).max(c.1).ceil().max(0.0) as usize).min(h));
    for y in y0..y1 {
        let py = y as f32 + 0.5;
        for x in x0..x1 {
            let pxf = x as f32 + 0.5;
            let w0 = ((b.0 - pxf) * (c.1 - py) - (b.1 - py) * (c.0 - pxf)) / area;
            let w1 = ((c.0 - pxf) * (a.1 - py) - (c.1 - py) * (a.0 - pxf)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
            let i = y * w + x;
            if !(0.0..=1.0).contains(&z) || z >= depth[i] {
                continue;
            }
            // See-through surfaces don't hide what's behind them from later shadows.
            if alpha >= 0.999 {
                depth[i] = z;
            }
            let rgb: [f32; 3] = std::array::from_fn(|k| (w0 * ca[k] + w1 * cb[k] + w2 * cc[k]).clamp(0.0, 1.0));
            let px = &mut color[i];
            if alpha >= 0.999 {
                *px = [rgb[0], rgb[1], rgb[2], 1.0];
            } else {
                for k in 0..3 {
                    px[k] = rgb[k] * alpha + px[k] * (1.0 - alpha);
                }
                px[3] = alpha + px[3] * (1.0 - alpha);
            }
        }
    }
}
