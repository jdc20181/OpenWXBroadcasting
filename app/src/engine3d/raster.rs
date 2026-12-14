//! Off-screen CPU renderer: triangles with a depth buffer and directional + ambient lighting,
//! into a premultiplied tiny-skia `Pixmap` (transparent where nothing is drawn), so Program can
//! composite it like any other layer.

use tiny_skia::Pixmap;

use super::camera::Camera;
use super::math::{Mat4, Vec3};
use super::scene::Scene;

/// Draw `scene` seen from `camera` into a new `width` x `height` pixmap.
pub fn render(scene: &Scene, camera: &Camera, width: u32, height: u32) -> Option<Pixmap> {
    let mut pm = Pixmap::new(width, height)?;
    render_into(&mut pm, scene, camera);
    Some(pm)
}

/// Draw `scene` over what is already in `pm` (depth starts empty).
pub fn render_into(pm: &mut Pixmap, scene: &Scene, camera: &Camera) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let aspect = w as f32 / h as f32;
    let vp = camera.view_proj(aspect);
    let mut depth = vec![f32::INFINITY; w * h];
    let mut meshes = Vec::new();
    scene.root.flatten(Mat4::IDENTITY, &mut meshes);
    let light = scene.light;
    let to_light = -light.direction.normalize();
    let data = pm.data_mut();
    for (world, mesh) in meshes {
        let mvp = vp * world;
        // Screen-space vertices: (x px, y px, depth 0..1), None when behind the camera.
        let screen: Vec<Option<(f32, f32, f32)>> = mesh
            .positions
            .iter()
            .map(|p| {
                let [x, y, z, cw] = mvp.transform4(*p);
                (cw > 1e-4).then(|| ((x / cw * 0.5 + 0.5) * w as f32, (1.0 - (y / cw * 0.5 + 0.5)) * h as f32, z / cw * 0.5 + 0.5))
            })
            .collect();
        let normals: Vec<Vec3> = mesh.normals.iter().map(|n| world.transform_dir(*n).normalize()).collect();
        for tri in mesh.indices.chunks_exact(3) {
            let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            let (Some(a), Some(b), Some(c)) = (screen.get(idx[0]).copied().flatten(), screen.get(idx[1]).copied().flatten(), screen.get(idx[2]).copied().flatten()) else { continue };
            // Flat light per triangle from the averaged vertex normals.
            let n = idx.iter().filter_map(|i| normals.get(*i)).fold(Vec3::default(), |s, n| s + *n).normalize();
            let lambert = n.dot(to_light).max(0.0);
            let k = (light.ambient + (1.0 - light.ambient) * lambert).clamp(0.0, 1.0);
            let col = [mesh.color[0] * light.color[0] * k, mesh.color[1] * light.color[1] * k, mesh.color[2] * light.color[2] * k, mesh.color[3]];
            fill_triangle(data, &mut depth, w, h, a, b, c, col);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_triangle(data: &mut [u8], depth: &mut [f32], w: usize, h: usize, a: (f32, f32, f32), b: (f32, f32, f32), c: (f32, f32, f32), col: [f32; 4]) {
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-6 {
        return;
    }
    let (x0, x1) = (a.0.min(b.0).min(c.0).floor().max(0.0) as usize, (a.0.max(b.0).max(c.0).ceil() as usize).min(w));
    let (y0, y1) = (a.1.min(b.1).min(c.1).floor().max(0.0) as usize, (a.1.max(b.1).max(c.1).ceil() as usize).min(h));
    let alpha = col[3].clamp(0.0, 1.0);
    let px = [(col[0].clamp(0.0, 1.0) * alpha * 255.0) as u8, (col[1].clamp(0.0, 1.0) * alpha * 255.0) as u8, (col[2].clamp(0.0, 1.0) * alpha * 255.0) as u8, (alpha * 255.0) as u8];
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
            depth[i] = z;
            let o = i * 4;
            if alpha >= 0.999 {
                data[o..o + 4].copy_from_slice(&px);
            } else {
                for ch in 0..4 {
                    data[o + ch] = (px[ch] as f32 + data[o + ch] as f32 * (1.0 - alpha)).min(255.0) as u8;
                }
            }
        }
    }
}
