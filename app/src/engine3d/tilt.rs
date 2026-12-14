//! Tilted map (CWXB-163): the finished map frame (base map, radar, warnings, drawings) is draped
//! on a plane in 3D and seen by a camera with pitch and bearing. Above the horizon is sky; past
//! the map's edges the ground fades to the map's dark background. At pitch 0 and bearing 0 the
//! frame is returned untouched, so the 2D path costs nothing.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tiny_skia::Pixmap;

use super::camera::Camera;
use super::math::v3;

/// Camera tilt for the map: pitch 0 = straight down (flat map), up to 70°; bearing turns the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tilt {
    pub pitch_deg: f32,
    pub bearing_deg: f32,
}

impl Tilt {
    pub const MAX_PITCH: f32 = 70.0;

    pub fn is_flat(&self) -> bool {
        self.pitch_deg.abs() < 0.05 && self.bearing_deg.rem_euclid(360.0).abs() < 0.05
    }

    pub fn clamped(self) -> Tilt {
        Tilt { pitch_deg: self.pitch_deg.clamp(0.0, Self::MAX_PITCH), bearing_deg: self.bearing_deg.rem_euclid(360.0) }
    }

    /// The preset camera moves offered in Map Studio: (label, tilt).
    pub fn presets() -> [(&'static str, Tilt); 4] {
        [
            ("Flat", Tilt { pitch_deg: 0.0, bearing_deg: 0.0 }),
            ("Tilt", Tilt { pitch_deg: 45.0, bearing_deg: 0.0 }),
            ("Low look", Tilt { pitch_deg: 62.0, bearing_deg: 0.0 }),
            ("From the southwest", Tilt { pitch_deg: 50.0, bearing_deg: 35.0 }),
        ]
    }

    pub fn lerp(self, to: Tilt, t: f32) -> Tilt {
        // Turn the short way round.
        let mut db = (to.bearing_deg - self.bearing_deg).rem_euclid(360.0);
        if db > 180.0 {
            db -= 360.0;
        }
        Tilt { pitch_deg: self.pitch_deg + (to.pitch_deg - self.pitch_deg) * t, bearing_deg: (self.bearing_deg + db * t).rem_euclid(360.0) }
    }
}

impl super::anim::Lerp for Tilt {
    fn lerp(self, to: Tilt, t: f32) -> Tilt {
        Tilt::lerp(self, to, t)
    }
}

const FOV: f32 = 0.6981317; // 40°

/// The tilt Program shows: eases toward the scene's tilt over 1.6 s (a camera move between
/// views), so changing the pitch or picking a preset flies instead of jumping.
fn shown() -> &'static std::sync::Mutex<(super::anim::Tween<Tilt>, std::time::Instant)> {
    static S: std::sync::OnceLock<std::sync::Mutex<(super::anim::Tween<Tilt>, std::time::Instant)>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new((super::anim::Tween::at_rest(Tilt::default()), std::time::Instant::now())))
}

/// The animated tilt for this frame, heading for `target`.
pub fn animated(target: Tilt) -> Tilt {
    let Ok(mut s) = shown().lock() else { return target };
    let now = s.1.elapsed().as_secs_f32();
    s.0.retarget(target.clamped(), now, 1.6);
    s.0.value(now)
}

/// True while a camera move is still under way (Program keeps redrawing the map).
pub fn moving() -> bool {
    shown().lock().map(|s| s.0.duration > 0.0 && s.1.elapsed().as_secs_f32() < s.0.start + s.0.duration + 0.05).unwrap_or(false)
}

/// The camera that frames the map plane: at pitch 0 the frame is exactly filled.
pub fn camera(tilt: Tilt) -> Camera {
    // Fits the flat map exactly; tilted, the camera comes in closer so the map still fills the
    // bottom of the frame (a broadcast low look) and the far side runs into haze.
    let d = 1.0 / (FOV / 2.0).tan() * (1.0 - 0.6 * tilt.pitch_deg.clamp(0.0, 89.0).to_radians().sin());
    Camera::orbit(v3(0.0, 0.0, 0.0), d, tilt.pitch_deg, tilt.bearing_deg, FOV)
}

/// Bilinear sample of a premultiplied RGBA frame at pixel coordinates (x, y).
fn sample(data: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let px = |xx: usize, yy: usize| {
        let o = (yy * w + xx) * 4;
        [data[o] as f32, data[o + 1] as f32, data[o + 2] as f32, data[o + 3] as f32]
    };
    let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
    let mut out = [0.0; 4];
    for i in 0..4 {
        out[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
    }
    out
}

/// The map frame `src` seen through the tilted camera, same size. `ground` is the colour past the
/// map's edges, `sky` the (top, horizon) colours above the horizon.
pub fn warp(src: &Pixmap, tilt: Tilt, ground: [u8; 3], sky: ([u8; 3], [u8; 3])) -> Pixmap {
    let tilt = tilt.clamped();
    let (w, h) = (src.width() as usize, src.height() as usize);
    let mut out = Pixmap::new(w as u32, h as u32).expect("frame");
    if tilt.is_flat() {
        out.data_mut().copy_from_slice(src.data());
        return out;
    }
    let aspect = w as f32 / h as f32;
    let cam = camera(tilt);
    let data = src.data();
    let mix = |a: [u8; 3], b: [u8; 3], t: f32| [0, 1, 2].map(|i| a[i] as f32 + (b[i] as f32 - a[i] as f32) * t.clamp(0.0, 1.0));
    // Within a row the (unnormalised) ray is linear in x: ray = a + b * ndc_x. The plane hit is
    // eye - ray * eye.z / ray.z, so each pixel costs a few multiplies and one divide.
    let (r, u, f) = cam.basis();
    let th = (cam.fov_y / 2.0).tan();
    let (tx, ty) = (th * aspect, th);
    let eye = cam.eye;
    out.data_mut().par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        let ndc_y = 1.0 - 2.0 * (y as f32 + 0.5) / h as f32;
        let a = f + u * (ndc_y * ty);
        let b = r * tx;
        for x in 0..w {
            let ndc_x = 2.0 * (x as f32 + 0.5) / w as f32 - 1.0;
            let ray = a + b * ndc_x;
            let px: [f32; 4] = if ray.z < -1e-5 {
                let t = -eye.z / ray.z;
                let (wx, wy) = (eye.x + ray.x * t, eye.y + ray.y * t);
                // Map plane: x in [-aspect, aspect] (west..east), y in [-1, 1] (south..north).
                let uu = (wx / aspect + 1.0) / 2.0 * w as f32 - 0.5;
                let vv = (1.0 - (wy + 1.0) / 2.0) * h as f32 - 0.5;
                let inside = uu >= -0.5 && vv >= -0.5 && uu <= w as f32 - 0.5 && vv <= h as f32 - 0.5;
                // Far ground fades into haze toward the horizon (distance in plane units).
                let dist = t * ray.length();
                let haze = ((dist - 2.0) / 6.0).clamp(0.0, 0.92);
                let base = if inside {
                    sample(data, w, h, uu, vv)
                } else {
                    let g = ground.map(|c| c as f32);
                    [g[0], g[1], g[2], 255.0]
                };
                let hz = sky.1.map(|c| c as f32);
                [base[0] + (hz[0] - base[0]) * haze, base[1] + (hz[1] - base[1]) * haze, base[2] + (hz[2] - base[2]) * haze, 255.0]
            } else {
                // Sky: horizon colour low, top colour high.
                let c = mix(sky.1, sky.0, ray.z / ray.length() * 4.0);
                [c[0], c[1], c[2], 255.0]
            };
            let o = x * 4;
            for i in 0..4 {
                row[o + i] = px[i].round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    out
}
