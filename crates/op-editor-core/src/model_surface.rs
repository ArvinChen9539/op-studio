//! Optional local triangle surfaces. A model author can supply normalized
//! triangles as JSON. Persist a bounded compressed stream per part, so changing
//! a transform never has to parse or rewrite tens of thousands of vertices.
use base64::{engine::general_purpose::STANDARD, Engine};
use jian_widgets::scene3d::{Mesh3d, Vec3};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{cell::RefCell, collections::VecDeque, sync::Arc};

#[derive(Clone, Debug)]
pub struct Surface {
    packed: Arc<str>,
    pub mesh: Mesh3d,
}
impl PartialEq for Surface {
    fn eq(&self, other: &Self) -> bool {
        self.packed == other.packed
    }
}
impl Serialize for Surface {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.packed)
    }
}
type Triangle = [[f32; 3]; 3];
#[derive(Deserialize)]
#[serde(untagged)]
enum Source {
    Packed(String),
    Faces(Vec<Triangle>),
}
thread_local! {static CACHE:RefCell<VecDeque<Surface>>=const{RefCell::new(VecDeque::new())};}
impl<'de> Deserialize<'de> for Surface {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let source = Source::deserialize(d)?;
        Self::load(source).map_err(serde::de::Error::custom)
    }
}
impl Surface {
    fn load(src: Source) -> Result<Self, &'static str> {
        const LIMIT: usize = 32_768 * 39;
        let packed = match src {
            Source::Packed(s) => s,
            Source::Faces(tris) => {
                if tris.len() > 32_768 {
                    return Err("too many triangles");
                }
                let raw: Vec<_> = tris
                    .into_iter()
                    .flatten()
                    .flatten()
                    .flat_map(f32::to_le_bytes)
                    .collect();
                STANDARD.encode(miniz_oxide::deflate::compress_to_vec_zlib(&raw, 4))
            }
        };
        if let Some(item) = CACHE.with(|c| {
            c.borrow()
                .iter()
                .find(|s| s.packed.as_ref() == packed)
                .cloned()
        }) {
            return Ok(item);
        }
        // v1 shades store three linear ambient-visibility bytes after each face.
        let shaded = packed.starts_with("ao1:");
        let stride = if shaded { 39 } else { 36 };
        let data = STANDARD
            .decode(packed.strip_prefix("ao1:").unwrap_or(&packed))
            .map_err(|_| "invalid surface encoding")?;
        let bytes = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, LIMIT)
            .map_err(|_| "invalid or oversized surface")?;
        if bytes.is_empty() || bytes.len() > stride * 32_768 || !bytes.len().is_multiple_of(stride)
        {
            return Err("expected complete triangles");
        }
        let mut positions = Vec::with_capacity(bytes.len() / 12);
        let mut normals = Vec::with_capacity(bytes.len() / 12);
        let mut uvs = Vec::new();
        for tri in bytes.chunks_exact(stride) {
            let mut values = tri
                .chunks_exact(4)
                .map(|v| f32::from_le_bytes(v.try_into().unwrap()));
            let pts: [Vec3; 3] = std::array::from_fn(|_| {
                Vec3::from_array(std::array::from_fn(|_| values.next().unwrap()))
            });
            if pts
                .iter()
                .any(|p| !p.is_finite() || p.abs().max_element() > 0.501)
            {
                return Err("surface coordinates must lie inside a centered unit cube");
            }
            let Some(n) = (pts[1] - pts[0]).cross(pts[2] - pts[0]).try_normalize() else {
                continue;
            };
            positions.extend(pts.map(|p| p.to_array()));
            normals.extend([n.to_array(); 3]);
            if shaded {
                uvs.extend(
                    tri[36..39]
                        .iter()
                        .map(|a| [(f32::from(*a) + 0.5) / 256., 0.5]),
                );
            }
        }
        let indices = (0..positions.len() as u32).collect();
        let mut mesh = Mesh3d::new(positions, indices)?.with_normals(normals)?;
        if shaded {
            use jian_widgets::scene3d::{Texture3d, Wrap3d};
            static RAMP: std::sync::OnceLock<Texture3d> = std::sync::OnceLock::new();
            let map = RAMP.get_or_init(|| {
                let mut t =
                    Texture3d::from_rgba8(256, 1, (0..=255).flat_map(|i| [i, i, i, 255]).collect())
                        .unwrap();
                t.wrap = [Wrap3d::Clamp; 2];
                t
            });
            mesh = mesh.with_uvs(uvs)?.with_texture(map.clone())?;
        }
        let item = Self {
            packed: packed.into(),
            mesh,
        };
        CACHE.with(|c| {
            let mut queue = c.borrow_mut();
            let mut total = item.mesh.indices().len();
            for entry in queue.iter().rev() {
                total += entry.mesh.indices().len();
            }
            while queue.len() >= 256 || total > 1_500_000 {
                if let Some(old) = queue.pop_front() {
                    total -= old.mesh.indices().len();
                } else {
                    break;
                }
            }
            queue.push_back(item.clone());
        });
        Ok(item)
    }
}
