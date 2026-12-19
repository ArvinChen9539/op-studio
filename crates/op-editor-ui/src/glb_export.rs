//! Static GLB 2.0 export of the visible parts of a native stage. Geometry
//! comes from the same meshes used for display and picking. Scene cameras,
//! selection and editor guides never become model geometry.
use crate::widgets::model3d::scene;
use jian_widgets::scene3d::{EulerRot, Mesh3d, Quat, Vec3};
use op_editor_core::{model3d::Model3d, EditorState};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const MIME: &str = "model/gltf-binary";
pub fn file_name(state: &EditorState) -> String {
    format!(
        "{}.glb",
        op_editor_core::export_name::selected_export_node_stem(state)
            .unwrap_or_else(|| op_editor_core::export_name::document_export_stem(state))
    )
}
pub fn selected(state: &EditorState) -> Result<Vec<u8>, String> {
    let model = state
        .selected_node()
        .filter(|_| state.selection_count() == 1)
        .and_then(Model3d::read)
        .ok_or("select a single native 3D layer")?;
    encode(&model)
}

#[derive(Default)]
struct Binary {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}
impl Binary {
    fn append(&mut self, data: impl Iterator<Item = u8>, count: usize, vector: bool) -> usize {
        let offset = self.bytes.len();
        self.bytes.extend(data);
        let index = self.views.len();
        self.views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":self.bytes.len()-offset,"target":if vector {34962}else{34963}}));
        self.accessors.push(json!({"bufferView":index,"componentType":if vector{5126}else{5125},"count":count,"type":if vector{"VEC3"}else{"SCALAR"}}));
        index
    }
    fn vectors(&mut self, points: &[[f32; 3]]) -> usize {
        self.append(
            points.iter().flatten().flat_map(|v| v.to_le_bytes()),
            points.len(),
            true,
        )
    }
    fn geometry(&mut self, mesh: &Mesh3d) -> Result<Value, String> {
        let vertices = mesh.positions();
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        for &p in vertices {
            low = low.min(Vec3::from(p));
            high = high.max(Vec3::from(p));
        }
        let pos = self.vectors(vertices);
        self.accessors[pos]["min"] = json!(low.to_array());
        self.accessors[pos]["max"] = json!(high.to_array());
        let normals = mesh.normals().ok_or("missing normals")?;
        let normal = self.vectors(normals);
        let mut triangles = Vec::with_capacity(mesh.indices().len());
        for tri in mesh.indices().chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]];
            let [p, q, r] = [a, b, c].map(|i| Vec3::from(vertices[i as usize]));
            let face = (q - p).cross(r - p);
            if face.length_squared() <= 1e-20 {
                continue;
            }
            if face.dot(Vec3::from(normals[a as usize])) < 0. {
                triangles.extend([a, c, b]);
            } else {
                triangles.extend([a, b, c]);
            }
        }
        if triangles.is_empty() {
            return Err("empty surface".into());
        }
        let index = self.append(
            triangles.iter().flat_map(|i| i.to_le_bytes()),
            triangles.len(),
            false,
        );
        let mut primitive = json!({"attributes":{"POSITION":pos,"NORMAL":normal},"indices":index});
        if let Some(uv) = mesh
            .uvs()
            .filter(|_| mesh.texture().is_some_and(|t| !t.unlit))
        {
            let visibility: Vec<_> = uv
                .iter()
                .map(|v| [((v[0] * 256. - 0.5) / 255.).clamp(0., 1.); 3])
                .collect();
            primitive["attributes"]["COLOR_0"] = json!(self.vectors(&visibility));
        }
        Ok(primitive)
    }
    fn finish(self, mut doc: Value) -> Vec<u8> {
        doc["bufferViews"] = Value::Array(self.views);
        doc["accessors"] = Value::Array(self.accessors);
        doc["buffers"] = json!([{"byteLength":self.bytes.len()}]);
        let mut header = doc.to_string().into_bytes();
        header.resize(header.len().next_multiple_of(4), b' ');
        let length = 28 + header.len() + self.bytes.len();
        let mut out = Vec::with_capacity(length);
        out.extend(b"glTF");
        out.extend(2u32.to_le_bytes());
        out.extend((length as u32).to_le_bytes());
        for (tag, chunk) in [(b"JSON", header), (b"BIN\0", self.bytes)] {
            out.extend((chunk.len() as u32).to_le_bytes());
            out.extend(tag);
            out.extend(chunk);
        }
        out
    }
}

fn linear(c: u8) -> f32 {
    let c = c as f32 / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
pub fn encode(model: &Model3d) -> Result<Vec<u8>, String> {
    model.validate()?;
    let stage = scene(model, 1., 0.);
    if stage.objects.is_empty() {
        return Err("no visible 3D parts".into());
    }
    let mut bin = Binary::default();
    let mut roots = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    let mut groups = HashMap::<&str, usize>::new();
    let mut geometry = HashMap::<*const [f32; 3], Value>::new();
    for obj in &stage.objects {
        let p = &model.parts[obj.id as usize];
        let key = obj.mesh.positions().as_ptr();
        let mut prim = match geometry.get(&key) {
            Some(g) => g.clone(),
            None => {
                let g = bin.geometry(&obj.mesh)?;
                geometry.insert(key, g.clone());
                g
            }
        };
        let [r, g, b] = p.rgb().ok_or("invalid color")?.map(linear);
        prim["material"] = json!(materials.len());
        materials.push(json!({"name":p.id,"doubleSided":true,"emissiveFactor":[r*p.emission,g*p.emission,b*p.emission],"pbrMetallicRoughness":{"baseColorFactor":[r,g,b,1.0],"roughnessFactor":p.roughness,"metallicFactor":p.metallic}}));
        let [x, y, z] = p.rotate.map(f32::to_radians);
        let q = Quat::from_euler(EulerRot::XYZ, x, y, z).normalize();
        let node = nodes.len();
        nodes.push(json!({"name":p.id,"mesh":meshes.len(),"translation":p.at.map(|v|v/100.0),"scale":p.size.map(|v|v/100.0),"rotation":q.to_array()}));
        meshes.push(json!({"name":p.id,"primitives":[prim]}));
        if p.group.is_empty() {
            roots.push(node);
        } else {
            let group = *groups.entry(&p.group).or_insert_with(|| {
                let id = nodes.len();
                nodes.push(json!({"name":p.group,"children":[]}));
                roots.push(id);
                id
            });
            nodes[group]["children"]
                .as_array_mut()
                .unwrap()
                .push(json!(node));
        }
    }
    Ok(bin.finish(
        json!({"asset":{"version":"2.0","generator":"OpenPencil"},"scene":0,
      "scenes":[{"nodes":roots}],"nodes":nodes,"meshes":meshes,"materials":materials}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use op_editor_core::model3d::Control3d;
    #[test]
    fn model3d_glb_has_independent_mesh_nodes_and_no_editor_guides() {
        let mut m = Model3d::default();
        m.parts[0].id = "塔身".into();
        m.parts[0].group = "一层".into();
        m.change(Control3d::Add);
        m.change(Control3d::Duplicate);
        m.parts[2].hidden = true;
        let bytes = encode(&m).unwrap();
        let u = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(u(4), 2);
        assert_eq!(u(8), bytes.len());
        let end = 20 + u(12);
        let doc: Value = serde_json::from_slice(&bytes[20..end]).unwrap();
        assert_eq!(doc["nodes"][0]["name"], "塔身");
        assert_eq!(doc["nodes"][1]["children"], json!([0]));
        assert_eq!(doc["meshes"].as_array().unwrap().len(), 2);
        assert_eq!(&bytes[end + 4..end + 8], b"BIN\0");
        assert_eq!(end + 8 + u(end), bytes.len());
        for part in &mut m.parts {
            part.hidden = true;
        }
        assert!(encode(&m).is_err());
    }
}
