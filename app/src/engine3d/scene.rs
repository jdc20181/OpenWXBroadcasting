//! Scene graph: nodes with a transform, an optional mesh and children; one directional light
//! plus ambient.

use std::sync::Arc;

use super::math::{v3, Mat4, Vec3};

/// Triangle mesh: positions, normals (one per position) and triangle indices; a base colour.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub indices: Vec<u32>,
    /// Linear RGBA 0..1.
    pub color: [f32; 4],
}

impl Mesh {
    /// Face normals averaged onto each vertex (for meshes that come without normals).
    pub fn compute_normals(&mut self) {
        let mut n = vec![Vec3::default(); self.positions.len()];
        for t in self.indices.chunks_exact(3) {
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            if a.max(b).max(c) >= self.positions.len() {
                continue;
            }
            let face = (self.positions[b] - self.positions[a]).cross(self.positions[c] - self.positions[a]);
            for i in [a, b, c] {
                n[i] = n[i] + face;
            }
        }
        self.normals = n.into_iter().map(Vec3::normalize).collect();
    }

    /// Axis-aligned bounds (min, max).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = v3(f32::MAX, f32::MAX, f32::MAX);
        let mut hi = v3(f32::MIN, f32::MIN, f32::MIN);
        for p in &self.positions {
            lo = v3(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = v3(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        (lo, hi)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub transform: Mat4,
    pub mesh: Option<Arc<Mesh>>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn mesh(name: &str, mesh: Arc<Mesh>, transform: Mat4) -> Node {
        Node { name: name.into(), transform, mesh: Some(mesh), children: Vec::new() }
    }

    /// Every mesh in the tree with its world transform.
    pub fn flatten<'a>(&'a self, parent: Mat4, out: &mut Vec<(Mat4, &'a Mesh)>) {
        let world = parent * self.transform;
        if let Some(m) = &self.mesh {
            out.push((world, m));
        }
        for c in &self.children {
            c.flatten(world, out);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// Direction the light travels (towards the scene).
    pub direction: Vec3,
    pub color: [f32; 3],
    pub ambient: f32,
}

impl Default for Light {
    fn default() -> Self {
        Light { direction: v3(-0.4, 0.5, -1.0).normalize(), color: [1.0, 0.97, 0.92], ambient: 0.28 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub root: Node,
    pub light: Light,
}
