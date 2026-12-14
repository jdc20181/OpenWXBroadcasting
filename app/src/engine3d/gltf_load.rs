//! Meshes from glTF 2.0 binary files (.glb), via the `gltf` crate (MIT / Apache-2.0). Positions,
//! normals (computed when missing), indices and each material's base colour; node transforms are
//! applied so the meshes come out in model space. Textures are not used in this milestone.

use std::sync::Arc;

use anyhow::{anyhow, Context, Result};

use super::math::{v3, Mat4};
use super::scene::{Mesh, Node};

/// Load every mesh of a .glb into one scene node (children keep the file's node transforms).
pub fn load_glb(bytes: &[u8]) -> Result<Node> {
    let gltf = gltf::Gltf::from_slice(bytes).context("not a glTF binary")?;
    let blob = gltf.blob.as_deref();
    let doc = &gltf.document;
    let scene = doc.default_scene().or_else(|| doc.scenes().next()).ok_or_else(|| anyhow!("glTF has no scene"))?;
    let mut root = Node { name: "glTF".into(), ..Node::default() };
    for n in scene.nodes() {
        root.children.push(load_node(&n, blob)?);
    }
    Ok(root)
}

/// External buffer files are not read: a .glb is self-contained (its BIN chunk is `blob`).
fn load_node(n: &gltf::Node, blob: Option<&[u8]>) -> Result<Node> {
    let m = n.transform().matrix();
    let transform = Mat4 { m };
    let mut node = Node { name: n.name().unwrap_or("node").to_string(), transform, ..Node::default() };
    if let Some(mesh) = n.mesh() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| match b.source() {
                gltf::buffer::Source::Bin => blob,
                gltf::buffer::Source::Uri(_) => None,
            });
            let Some(pos) = reader.read_positions() else { continue };
            let positions: Vec<_> = pos.map(|p| v3(p[0], p[1], p[2])).collect();
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            let normals: Option<Vec<_>> = reader.read_normals().map(|n| n.map(|n| v3(n[0], n[1], n[2])).collect());
            let color = prim.material().pbr_metallic_roughness().base_color_factor();
            let mut m = Mesh { positions, normals: normals.unwrap_or_default(), indices, color };
            if m.normals.len() != m.positions.len() {
                m.compute_normals();
            }
            node.children.push(Node::mesh(mesh.name().unwrap_or("mesh"), Arc::new(m), Mat4::IDENTITY));
        }
    }
    for c in n.children() {
        node.children.push(load_node(&c, blob)?);
    }
    Ok(node)
}

/// A minimal glTF binary for a coloured box (our own procedural, CC0 model): used by tests and as
/// a placeholder object. Size `(sx, sy, sz)`, centred on the origin, z up.
pub fn box_glb(sx: f32, sy: f32, sz: f32, color: [f32; 4]) -> Vec<u8> {
    let (hx, hy, hz) = (sx / 2.0, sy / 2.0, sz / 2.0);
    // 6 faces x 4 corners, each with its face normal.
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]]),
        ([0.0, 0.0, -1.0], [[-hx, hy, -hz], [hx, hy, -hz], [hx, -hy, -hz], [-hx, -hy, -hz]]),
        ([1.0, 0.0, 0.0], [[hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz], [hx, -hy, hz]]),
        ([-1.0, 0.0, 0.0], [[-hx, hy, -hz], [-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz]]),
        ([0.0, 1.0, 0.0], [[hx, hy, -hz], [-hx, hy, -hz], [-hx, hy, hz], [hx, hy, hz]]),
        ([0.0, -1.0, 0.0], [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]]),
    ];
    let mut bin = Vec::new();
    for (_, corners) in &faces {
        for c in corners {
            for v in c {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let normals_at = bin.len();
    for (n, _) in &faces {
        for _ in 0..4 {
            for v in n {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let indices_at = bin.len();
    for f in 0..6u16 {
        for i in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&(f * 4 + i).to_le_bytes());
        }
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"CrowdedWX engine3d"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"box"}}],
"meshes":[{{"name":"box","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"material":0}}]}}],
"materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},{}]}}}}],
"buffers":[{{"byteLength":{}}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{normals_at}}},{{"buffer":0,"byteOffset":{normals_at},"byteLength":{}}},{{"buffer":0,"byteOffset":{indices_at},"byteLength":72}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},{{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},{{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}}]}}"#,
        color[0], color[1], color[2], color[3], bin.len(), indices_at - normals_at, -hx, -hy, -hz, hx, hy, hz
    );
    let mut json = json.into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}
