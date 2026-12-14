use super::anim::{Easing, Track, Tween};
use super::camera::Camera;
use super::math::{v3, Mat4};
use super::tilt::{self, Tilt};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn matrices_compose_and_project() {
    let m = Mat4::translation(v3(1.0, 2.0, 3.0)) * Mat4::scale(v3(2.0, 2.0, 2.0));
    let p = m.transform_point(v3(1.0, 1.0, 1.0));
    assert!(close(p.x, 3.0) && close(p.y, 4.0) && close(p.z, 5.0));
    let r = Mat4::rotation_z(std::f32::consts::FRAC_PI_2).transform_point(v3(1.0, 0.0, 0.0));
    assert!(close(r.x, 0.0) && close(r.y, 1.0));
    // The point the camera looks at lands in the middle of the frame.
    let cam = Camera::orbit(v3(0.0, 0.0, 0.0), 5.0, 45.0, 30.0, 40f32.to_radians());
    let c = cam.view_proj(16.0 / 9.0).transform_point(v3(0.0, 0.0, 0.0));
    assert!(close(c.x, 0.0) && close(c.y, 0.0), "{c:?}");
}

#[test]
fn orbit_pitch_and_bearing() {
    let flat = Camera::orbit(v3(0.0, 0.0, 0.0), 2.0, 0.0, 0.0, 0.7);
    assert!(close(flat.eye.z, 2.0) && close(flat.eye.x, 0.0) && close(flat.eye.y, 0.0));
    // Pitched 60° with bearing 0: the camera sits south of the target, looking north.
    let low = Camera::orbit(v3(0.0, 0.0, 0.0), 2.0, 60.0, 0.0, 0.7);
    assert!(low.eye.y < -1.0 && close(low.eye.z, 1.0), "{:?}", low.eye);
    // The ray through the centre points at the target.
    let ray = low.ray(0.0, 0.0, 1.0);
    let to = (low.target - low.eye).normalize();
    assert!(close(ray.dot(to), 1.0));
}

#[test]
fn easing_and_tracks() {
    for e in [Easing::Linear, Easing::EaseIn, Easing::EaseOut, Easing::EaseInOut, Easing::ExpoOut] {
        assert!(close(e.apply(0.0), 0.0) && close(e.apply(1.0), 1.0), "{e:?}");
        assert!(e.apply(0.25) <= e.apply(0.75));
    }
    assert!(Easing::EaseOut.apply(0.5) > 0.5 && Easing::EaseIn.apply(0.5) < 0.5);
    let t = Track::new().key(0.0, 0.0f32, Easing::Linear).key(2.0, 10.0, Easing::Linear).key(3.0, 0.0, Easing::Step);
    assert!(close(t.sample(-1.0).unwrap(), 0.0));
    assert!(close(t.sample(1.0).unwrap(), 5.0));
    assert!(close(t.sample(2.5).unwrap(), 10.0), "step holds until the key");
    assert!(close(t.sample(9.0).unwrap(), 0.0));
    let mut tw = Tween::at_rest(0.0f32);
    tw.retarget(10.0, 0.0, 2.0);
    assert!(close(tw.value(1.0), 5.0) && close(tw.value(5.0), 10.0));
}

#[test]
fn tilt_turns_the_short_way_and_flat_is_untouched() {
    let a = Tilt { pitch_deg: 0.0, bearing_deg: 350.0 };
    let b = Tilt { pitch_deg: 40.0, bearing_deg: 10.0 };
    let mid = a.lerp(b, 0.5);
    assert!(close(mid.bearing_deg, 0.0) || close(mid.bearing_deg, 360.0), "{mid:?}");
    assert!(close(mid.pitch_deg, 20.0));
    let mut src = tiny_skia::Pixmap::new(64, 36).unwrap();
    src.fill(tiny_skia::Color::from_rgba8(10, 200, 30, 255));
    let out = tilt::warp(&src, Tilt::default(), [0, 0, 0], ([0, 0, 0], [0, 0, 0]));
    assert_eq!(out.data(), src.data());
}

#[test]
fn tilted_frame_has_sky_on_top_and_map_below() {
    let mut src = tiny_skia::Pixmap::new(160, 90).unwrap();
    src.fill(tiny_skia::Color::from_rgba8(0, 200, 0, 255));
    let out = tilt::warp(&src, Tilt { pitch_deg: 65.0, bearing_deg: 0.0 }, [5, 5, 5], ([0, 0, 255], [0, 0, 200]));
    let px = |x: usize, y: usize| {
        let o = (y * 160 + x) * 4;
        [out.data()[o], out.data()[o + 1], out.data()[o + 2]]
    };
    // The top of a steep view is far ground fading into the horizon haze (bluish), the bottom is
    // the map itself.
    assert!(px(80, 1)[2] > 90 && px(80, 1)[1] < 60, "haze at the top: {:?}", px(80, 1));
    assert!(px(80, 88)[1] > 150, "map at the bottom: {:?}", px(80, 88));
}

#[test]
fn glb_box_loads_and_renders() {
    let glb = super::gltf_load::box_glb(1.0, 1.0, 1.0, [0.9, 0.3, 0.2, 1.0]);
    let node = super::gltf_load::load_glb(&glb).unwrap_or_else(|e| panic!("glb: {e:#}"));
    let mut meshes = Vec::new();
    node.flatten(Mat4::IDENTITY, &mut meshes);
    assert_eq!(meshes.len(), 1);
    assert_eq!(meshes[0].1.positions.len(), 24);
    assert_eq!(meshes[0].1.indices.len(), 36);
    let scene = super::scene::Scene { root: node, ..Default::default() };
    let cam = Camera::orbit(v3(0.0, 0.0, 0.0), 4.0, 55.0, 30.0, 0.7);
    let pm = super::raster::render(&scene, &cam, 120, 90).unwrap();
    let centre = &pm.data()[(45 * 120 + 60) * 4..(45 * 120 + 60) * 4 + 4];
    assert_eq!(centre[3], 255, "box covers the centre");
    assert_eq!(pm.data()[3], 0, "corner stays transparent");
}

/// Headless renders (CWX_QA_NEW_DIR set): the tilted map over a radar-like test frame, and the
/// procedural glTF box lit and shaded. Also prints the 1080p warp time.
#[test]
fn qa_engine3d_renders() {
    let Some(dir) = std::env::var_os("CWX_QA_NEW_DIR").map(std::path::PathBuf::from) else { return };
    // A map-like frame: dark land, county grid, a radar blob and a warning box.
    let (w, h) = (1920u32, 1080u32);
    let mut src = tiny_skia::Pixmap::new(w, h).unwrap();
    src.fill(tiny_skia::Color::from_rgba8(28, 34, 44, 255));
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(70, 80, 96, 255);
    let st = tiny_skia::Stroke { width: 2.0, ..Default::default() };
    for i in 0..=24 {
        let x = i as f32 * 80.0;
        let mut pb = tiny_skia::PathBuilder::new();
        pb.move_to(x, 0.0);
        pb.line_to(x, h as f32);
        if let Some(p) = pb.finish() {
            src.stroke_path(&p, &paint, &st, tiny_skia::Transform::identity(), None);
        }
    }
    for j in 0..=14 {
        let y = j as f32 * 80.0;
        let mut pb = tiny_skia::PathBuilder::new();
        pb.move_to(0.0, y);
        pb.line_to(w as f32, y);
        if let Some(p) = pb.finish() {
            src.stroke_path(&p, &paint, &st, tiny_skia::Transform::identity(), None);
        }
    }
    for (r, c) in [(260.0, (40, 170, 60)), (190.0, (240, 220, 40)), (120.0, (240, 120, 30)), (55.0, (220, 30, 40))] {
        let mut pb = tiny_skia::PathBuilder::new();
        pb.push_oval(tiny_skia::Rect::from_xywh(900.0 - r * 1.4, 520.0 - r, r * 2.8, r * 2.0).unwrap());
        paint.set_color_rgba8(c.0, c.1, c.2, 255);
        if let Some(p) = pb.finish() {
            src.fill_path(&p, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
        }
    }
    paint.set_color_rgba8(255, 40, 40, 255);
    let warn = tiny_skia::PathBuilder::from_rect(tiny_skia::Rect::from_xywh(1080.0, 380.0, 260.0, 180.0).unwrap());
    src.stroke_path(&warn, &paint, &tiny_skia::Stroke { width: 6.0, ..Default::default() }, tiny_skia::Transform::identity(), None);
    std::fs::create_dir_all(&dir).unwrap();
    src.save_png(dir.join("tilt-0-flat.png")).unwrap();
    let start = std::time::Instant::now();
    let out = tilt::warp(&src, Tilt { pitch_deg: 55.0, bearing_deg: 20.0 }, [18, 22, 30], ([40, 70, 120], [150, 175, 205]));
    println!("1080p tilt warp: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    out.save_png(dir.join("tilt-55.png")).unwrap();

    let glb = super::gltf_load::box_glb(1.2, 0.8, 0.6, [0.18, 0.62, 0.95, 1.0]);
    let node = super::gltf_load::load_glb(&glb).unwrap_or_else(|e| panic!("glb: {e:#}"));
    let scene = super::scene::Scene { root: node, ..Default::default() };
    let cam = Camera::orbit(v3(0.0, 0.0, 0.0), 3.5, 58.0, 35.0, 0.7);
    let mut pm = tiny_skia::Pixmap::new(960, 540).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(14, 20, 32, 255));
    super::raster::render_into(&mut pm, &scene, &cam);
    pm.save_png(dir.join("gltf-box.png")).unwrap();
}
