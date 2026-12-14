//! Perspective camera: orbit placement (around a target, by pitch, bearing and distance) and fly
//! moves between two cameras.

use super::math::{v3, Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// Vertical field of view, radians.
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { eye: v3(0.0, -4.0, 3.0), target: Vec3::default(), up: v3(0.0, 0.0, 1.0), fov_y: 40f32.to_radians(), near: 0.05, far: 200.0 }
    }
}

impl Camera {
    /// Orbit `target` at `distance`: `pitch_deg` 0 looks straight down, 90 looks at the horizon;
    /// `bearing_deg` 0 has north (+y) at the top of the frame, 90 turns the view to face east.
    pub fn orbit(target: Vec3, distance: f32, pitch_deg: f32, bearing_deg: f32, fov_y: f32) -> Camera {
        let (p, b) = (pitch_deg.clamp(0.0, 89.0).to_radians(), bearing_deg.to_radians());
        // Straight down needs an "up" on the ground: the direction the top of the frame faces.
        let forward_ground = v3(b.sin(), b.cos(), 0.0);
        let eye = target + v3(-forward_ground.x * p.sin(), -forward_ground.y * p.sin(), p.cos()) * distance;
        let up = if p < 1e-4 { forward_ground } else { v3(0.0, 0.0, 1.0) };
        Camera { eye, target, up, fov_y, ..Camera::default() }
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_at(self.eye, self.target, self.up)
    }

    pub fn proj(&self, aspect: f32) -> Mat4 {
        Mat4::perspective(self.fov_y, aspect, self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj(aspect) * self.view()
    }

    /// The camera's (right, up, forward) unit axes.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let f = (self.target - self.eye).normalize();
        let r = f.cross(self.up).normalize();
        let u = r.cross(f);
        (r, u, f)
    }

    /// The world-space ray through normalised device coordinates (-1..1, y up).
    pub fn ray(&self, ndc_x: f32, ndc_y: f32, aspect: f32) -> Vec3 {
        let (r, u, f) = self.basis();
        let t = (self.fov_y / 2.0).tan();
        (f + r * (ndc_x * t * aspect) + u * (ndc_y * t)).normalize()
    }

    /// A camera part way from `self` to `to` (eye and target move together; t in 0..1).
    pub fn fly(&self, to: &Camera, t: f32) -> Camera {
        Camera {
            eye: self.eye.lerp(to.eye, t),
            target: self.target.lerp(to.target, t),
            up: self.up.lerp(to.up, t).normalize(),
            fov_y: self.fov_y + (to.fov_y - self.fov_y) * t,
            near: self.near,
            far: self.far,
        }
    }
}
