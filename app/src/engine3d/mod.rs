//! Our own lightweight 3D engine (CWXB-163, plan item 22; decided Dec 9: custom, no game engine).
//!
//! First milestone:
//! - `math`: vectors and 4x4 matrices (no maths crate needed for this much).
//! - `camera`: perspective camera with orbit / fly placement.
//! - `scene`: a scene graph of meshes with transforms, plus directional + ambient light.
//! - `anim`: one keyframe / easing system that 2D graphics can use too.
//! - `gltf_load`: meshes from glTF binary (.glb) files (CC0 models or our own procedural ones).
//! - `raster`: an off-screen renderer into a tiny-skia `Pixmap`, which Program composites like
//!   every other layer. It is a CPU renderer for now (headless, same everywhere, no GPU device
//!   needed in the on-air process); a wgpu backend can take the same scene later.
//! - `tilt`: the tilted map (map plane in 3D with pitch and bearing, radar and overlays draped).

pub mod anim;
pub mod camera;
pub mod clouds;
pub mod gltf_load;
pub mod math;
pub mod objects;
pub mod raster;
pub mod scene;
pub mod tilt;

#[cfg(test)]
mod tests;
