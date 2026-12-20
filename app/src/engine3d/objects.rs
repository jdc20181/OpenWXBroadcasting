//! AR-style 3D objects for explainers (CWXB-118): our own procedural models (house, car, tree,
//! power pole, and a flood scene where water rises around a house and car), drawn by the engine's
//! CPU renderer and composited over a graphic or map like any layer. They drop in, then turn
//! slowly so they read as 3D. A glTF binary (.glb, e.g. a CC0 model) can be shown the same way
//! with `object3d_glb:<path>`. Shown through Graphics Studio's diagram layer (`object3d_*`).

use std::sync::Arc;

use tiny_skia::{Mask, Pixmap, PixmapPaint, Transform};

use super::camera::Camera;
use super::math::{v3, Mat4, Vec3};
use super::scene::{Light, Mesh, Node, Scene};

/// Diagram names and their picker labels.
pub const NAMES: [(&str, &str); 5] = [
    ("object3d_house", "3D object: house"),
    ("object3d_car", "3D object: car"),
    ("object3d_tree", "3D object: tree"),
    ("object3d_pole", "3D object: power pole"),
    ("object3d_flood", "3D: floodwater rising around a house and car"),
];

pub fn is_object(name: &str) -> bool {
    name.starts_with("object3d_")
}

/// Builds a mesh face by face; each face gets its own corners so it lights flat.
#[derive(Default)]
struct Builder {
    mesh: Mesh,
}

impl Builder {
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
        let i = self.mesh.positions.len() as u32;
        self.mesh.positions.extend([a, b, c, d]);
        self.mesh.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let i = self.mesh.positions.len() as u32;
        self.mesh.positions.extend([a, b, c]);
        self.mesh.indices.extend([i, i + 1, i + 2]);
    }
    /// Box from `lo` to `hi`.
    fn cuboid(&mut self, lo: Vec3, hi: Vec3) {
        let p = |x: bool, y: bool, z: bool| v3(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
        self.quad(p(false, false, true), p(true, false, true), p(true, true, true), p(false, true, true));
        self.quad(p(false, true, false), p(true, true, false), p(true, false, false), p(false, false, false));
        self.quad(p(true, false, false), p(true, true, false), p(true, true, true), p(true, false, true));
        self.quad(p(false, true, false), p(false, false, false), p(false, false, true), p(false, true, true));
        self.quad(p(true, true, false), p(false, true, false), p(false, true, true), p(true, true, true));
        self.quad(p(false, false, false), p(true, false, false), p(true, false, true), p(false, false, true));
    }
    /// Upright cylinder (or cone when `r1` is 0) from z0 to z1 around (x, y).
    fn cylinder(&mut self, x: f32, y: f32, z0: f32, z1: f32, r0: f32, r1: f32, sides: usize) {
        let at = |k: usize, r: f32, z: f32| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            v3(x + a.cos() * r, y + a.sin() * r, z)
        };
        for k in 0..sides {
            let (a0, a1, b0, b1) = (at(k, r0, z0), at(k + 1, r0, z0), at(k, r1, z1), at(k + 1, r1, z1));
            if r1 > 0.0 {
                self.quad(a0, a1, b1, b0);
                self.tri(v3(x, y, z1), b0, b1);
            } else {
                self.tri(a0, a1, v3(x, y, z1));
            }
            self.tri(v3(x, y, z0), a1, a0);
        }
    }
    /// Flat disc facing up (a water surface): one fan, no bottom or sides, so a see-through
    /// surface never fights the ground for the same depth.
    fn disc(&mut self, x: f32, y: f32, z: f32, r: f32, sides: usize) {
        let at = |k: usize| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            v3(x + a.cos() * r, y + a.sin() * r, z)
        };
        for k in 0..sides {
            self.tri(v3(x, y, z), at(k), at(k + 1));
        }
    }
    /// Wheel: a cylinder lying along y.
    fn wheel(&mut self, x: f32, y0: f32, y1: f32, z: f32, r: f32) {
        let sides = 12;
        let at = |k: usize, y: f32| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            v3(x + a.cos() * r, y, z + a.sin() * r)
        };
        for k in 0..sides {
            self.quad(at(k, y0), at(k + 1, y0), at(k + 1, y1), at(k, y1));
            self.tri(v3(x, y0, z), at(k + 1, y0), at(k, y0));
            self.tri(v3(x, y1, z), at(k, y1), at(k + 1, y1));
        }
    }
    fn done(mut self, color: [f32; 4]) -> Arc<Mesh> {
        self.mesh.color = color;
        self.mesh.compute_normals();
        Arc::new(self.mesh)
    }
}

fn part(name: &str, build: impl FnOnce(&mut Builder), color: [f32; 4], at: Mat4) -> Node {
    let mut b = Builder::default();
    build(&mut b);
    Node::mesh(name, b.done(color), at)
}

/// House about 9 m x 7 m, centred on the origin, sitting on z = 0 (metres).
fn house(at: Mat4) -> Node {
    let mut n = Node { name: "house".into(), transform: at, ..Node::default() };
    n.children.push(part("walls", |b| b.cuboid(v3(-4.5, -3.5, 0.0), v3(4.5, 3.5, 3.2)), [0.86, 0.80, 0.68, 1.0], Mat4::IDENTITY));
    n.children.push(part("roof", |b| {
        let (l, r, e, ridge) = (-4.9, 4.9, 3.2, 5.6);
        b.quad(v3(l, -3.9, e), v3(r, -3.9, e), v3(r, 0.0, ridge), v3(l, 0.0, ridge));
        b.quad(v3(r, 3.9, e), v3(l, 3.9, e), v3(l, 0.0, ridge), v3(r, 0.0, ridge));
        b.tri(v3(l, -3.9, e), v3(l, 0.0, ridge), v3(l, 3.9, e));
        b.tri(v3(r, 3.9, e), v3(r, 0.0, ridge), v3(r, -3.9, e));
    }, [0.55, 0.20, 0.17, 1.0], Mat4::IDENTITY));
    n.children.push(part("door", |b| b.cuboid(v3(-0.6, -3.56, 0.0), v3(0.6, -3.5, 2.1)), [0.35, 0.22, 0.14, 1.0], Mat4::IDENTITY));
    for x in [-3.0, 2.2] {
        n.children.push(part("window", |b| b.cuboid(v3(x, -3.56, 1.2), v3(x + 1.2, -3.5, 2.3)), [0.55, 0.75, 0.92, 1.0], Mat4::IDENTITY));
    }
    n
}

/// Car about 4.6 m long, on z = 0.
fn car(at: Mat4) -> Node {
    let mut n = Node { name: "car".into(), transform: at, ..Node::default() };
    n.children.push(part("body", |b| b.cuboid(v3(-2.3, -0.9, 0.35), v3(2.3, 0.9, 1.05)), [0.80, 0.12, 0.12, 1.0], Mat4::IDENTITY));
    n.children.push(part("cabin", |b| b.cuboid(v3(-1.2, -0.8, 1.05), v3(1.0, 0.8, 1.6)), [0.62, 0.78, 0.90, 1.0], Mat4::IDENTITY));
    n.children.push(part("wheels", |b| {
        for x in [-1.45, 1.45] {
            b.wheel(x, -1.0, -0.75, 0.38, 0.38);
            b.wheel(x, 0.75, 1.0, 0.38, 0.38);
        }
    }, [0.08, 0.08, 0.09, 1.0], Mat4::IDENTITY));
    n
}

fn tree(at: Mat4) -> Node {
    let mut n = Node { name: "tree".into(), transform: at, ..Node::default() };
    n.children.push(part("trunk", |b| b.cylinder(0.0, 0.0, 0.0, 2.5, 0.3, 0.25, 8), [0.42, 0.28, 0.16, 1.0], Mat4::IDENTITY));
    n.children.push(part("crown", |b| {
        b.cylinder(0.0, 0.0, 1.8, 6.0, 2.2, 0.0, 10);
        b.cylinder(0.0, 0.0, 3.6, 7.6, 1.6, 0.0, 10);
    }, [0.18, 0.48, 0.22, 1.0], Mat4::IDENTITY));
    n
}

fn pole(at: Mat4) -> Node {
    let mut n = Node { name: "pole".into(), transform: at, ..Node::default() };
    n.children.push(part("pole", |b| b.cylinder(0.0, 0.0, 0.0, 11.0, 0.18, 0.14, 8), [0.45, 0.33, 0.22, 1.0], Mat4::IDENTITY));
    n.children.push(part("arm", |b| b.cuboid(v3(-1.6, -0.08, 10.0), v3(1.6, 0.08, 10.2)), [0.45, 0.33, 0.22, 1.0], Mat4::IDENTITY));
    n.children.push(part("insulators", |b| {
        for x in [-1.4, 0.0, 1.4] {
            b.cylinder(x, 0.0, 10.2, 10.55, 0.07, 0.07, 6);
        }
    }, [0.82, 0.84, 0.86, 1.0], Mat4::IDENTITY));
    n
}

fn ground(radius: f32, color: [f32; 4]) -> Node {
    part("ground", |b| b.cylinder(0.0, 0.0, -0.05, 0.0, radius, radius, 32), color, Mat4::IDENTITY)
}

/// The scene and camera for an object at `t` seconds. None for unknown names.
pub fn scene(name: &str, t: f32) -> Option<(Scene, Camera)> {
    // Drop in over the first second with a small bounce, then turn slowly.
    let drop = {
        let k = (t / 0.9).clamp(0.0, 1.0);
        let fall = (1.0 - k) * (1.0 - k) * 12.0;
        let bounce = if k >= 1.0 { ((t - 0.9) * 9.0).sin() * (-(t - 0.9) * 5.0).exp() * 0.4 } else { 0.0 };
        fall + bounce.max(0.0)
    };
    let spin = Mat4::rotation_z(t * 0.35);
    let lift = Mat4::translation(v3(0.0, 0.0, drop));
    let mut root = Node::default();
    let (target, dist, pitch) = match name {
        "object3d_house" => {
            root.children.push(ground(9.0, [0.30, 0.45, 0.28, 1.0]));
            root.children.push(house(lift * spin));
            (v3(0.0, 0.0, 2.6), 26.0, 68.0)
        }
        "object3d_car" => {
            root.children.push(ground(4.5, [0.32, 0.33, 0.35, 1.0]));
            root.children.push(car(lift * spin));
            (v3(0.0, 0.0, 0.8), 11.0, 70.0)
        }
        "object3d_tree" => {
            root.children.push(ground(4.0, [0.30, 0.45, 0.28, 1.0]));
            root.children.push(tree(lift * spin));
            (v3(0.0, 0.0, 3.8), 19.0, 72.0)
        }
        "object3d_pole" => {
            root.children.push(ground(3.0, [0.30, 0.45, 0.28, 1.0]));
            root.children.push(pole(lift * spin));
            (v3(0.0, 0.0, 5.8), 22.0, 74.0)
        }
        "object3d_flood" => {
            root.children.push(ground(16.0, [0.30, 0.45, 0.28, 1.0]));
            root.children.push(house(Mat4::translation(v3(-3.0, 3.0, 0.0))));
            root.children.push(car(Mat4::translation(v3(5.0, -3.5, 0.0)) * Mat4::rotation_z(0.5)));
            root.children.push(tree(Mat4::translation(v3(8.0, 5.0, 0.0))));
            // Water rises to 0.6 m (about 2 feet: enough to float a car) over 8 seconds.
            let depth = 0.6 * ((t - 1.0) / 8.0).clamp(0.0, 1.0);
            if depth > 0.01 {
                root.children.push(part("water", |b| b.disc(0.0, 0.0, depth, 15.5, 48), [0.20, 0.42, 0.62, 0.62], Mat4::IDENTITY));
            }
            (v3(1.0, 0.0, 1.6), 30.0, 66.0)
        }
        n if n.starts_with("object3d_glb:") => {
            let path = n.trim_start_matches("object3d_glb:");
            let node = std::fs::read(path).ok().and_then(|b| super::gltf_load::load_glb(&b).ok())?;
            let mut placed = Node { name: "model".into(), transform: lift * spin, ..Node::default() };
            placed.children.push(node);
            root.children.push(placed);
            (v3(0.0, 0.0, 0.8), 8.0, 70.0)
        }
        _ => return None,
    };
    let cam = Camera::orbit(target, dist, pitch, -30.0, 38f32.to_radians());
    Some((Scene { root, light: Light::default() }, cam))
}

/// Draw the object into a `w` x `h` box placed by `tf` (transparent around it, so it sits over
/// whatever the graphic or map shows underneath).
#[allow(clippy::too_many_arguments)]
pub fn draw(pm: &mut Pixmap, tf: Transform, mask: Option<&Mask>, w: f32, h: f32, name: &str, time: f32, opacity: f32) -> bool {
    let Some((scene, cam)) = scene(name, time.max(0.0)) else { return false };
    // Render at the box's size on screen, so it stays sharp.
    let sx = (tf.sx * tf.sx + tf.ky * tf.ky).sqrt().max(0.05);
    let sy = (tf.kx * tf.kx + tf.sy * tf.sy).sqrt().max(0.05);
    let (pw, ph) = (((w * sx).round() as u32).clamp(8, 2160), ((h * sy).round() as u32).clamp(8, 2160));
    let Some(off) = super::raster::render(&scene, &cam, pw, ph) else { return true };
    let paint = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..PixmapPaint::default() };
    pm.draw_pixmap(0, 0, off.as_ref(), &paint, tf.pre_scale(w / pw as f32, h / ph as f32), mask);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_render_and_flood_rises() {
        for (name, _) in NAMES {
            let mut pm = Pixmap::new(320, 180).unwrap();
            assert!(draw(&mut pm, Transform::identity(), None, 320.0, 180.0, name, 3.0, 1.0), "{name}");
            let drawn = pm.pixels().iter().filter(|p| p.alpha() > 0).count();
            assert!(drawn > 2000, "{name}: {drawn} pixels");
            if let Some(dir) = std::env::var_os("CWX_STORM3D_DIR") {
                let mut big = Pixmap::new(1280, 720).unwrap();
                big.fill(tiny_skia::Color::from_rgba8(24, 32, 48, 255));
                draw(&mut big, Transform::identity(), None, 1280.0, 720.0, name, 9.5, 1.0);
                big.save_png(std::path::PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
            }
        }
        let water = |t| scene("object3d_flood", t).unwrap().0.root.children.iter().any(|n| n.name == "water");
        assert!(!water(0.5) && water(6.0));
        assert!(scene("nope", 1.0).is_none());
    }
}
