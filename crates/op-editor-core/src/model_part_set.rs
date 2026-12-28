//! Per-document atlas sharing for independently editable mesh regions.
//! The ordinary part array is unchanged. A pooled array stores immutable
//! color/normal pixels once, with each member retaining its own UVs, topology,
//! vertex response, skin and material in a small vt1/vt2 carrier.
//! Indices are local to this encoding. Reordering or removing parts is safe.
use super::{atlas, Arc, Surface};
use crate::model3d::{Part, MAX_PARTS};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{
    de::{
        value::MapAccessDeserializer, value::SeqAccessDeserializer, MapAccess, SeqAccess, Visitor,
    },
    Deserialize, Deserializer, Serialize, Serializer,
};
use std::{collections::HashSet, fmt};

const ERR: &str = "invalid shared 3D surface atlas";
const BUDGET: usize = 12 * 1024 * 1024;
const MAP_LIMIT: usize = 8 + 7 * 1024 * 1024;
const CARRIER: [u8; 8] = [1, 0, 1, 0, 0, 0, 0, 0];

#[derive(Default)]
pub(crate) struct MapBudget {
    ids: HashSet<*const u8>,
    count: usize,
}
impl MapBudget {
    pub(super) fn include(&mut self, surface: &Surface) -> Result<(), String> {
        if surface
            .shared
            .as_ref()
            .is_some_and(|key| !self.ids.insert(key.as_ptr()))
        {
            return Ok(());
        }
        self.count += surface.atlas_pixels();
        if self.count > BUDGET {
            return Err("3D stage exceeds 12 Mi texels of surface maps".into());
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Group<T> {
    members: Vec<usize>,
    atlas: T,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Collection<T> {
    items: Vec<Part>,
    maps: Vec<Group<T>>,
}

fn unpack(map: &str) -> Result<Vec<u8>, &'static str> {
    let body = map.strip_prefix("ta1:").ok_or(ERR)?;
    if body.len() > MAP_LIMIT * 2 {
        return Err(ERR);
    }
    let compressed = STANDARD.decode(body).map_err(|_| ERR)?;
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, MAP_LIMIT).map_err(|_| ERR)
}

impl Collection<String> {
    fn attach(mut self) -> Result<Vec<Part>, String> {
        if self.items.len() > MAX_PARTS || self.maps.len() > self.items.len() {
            return Err(ERR.into());
        }
        let mut budget = MapBudget::default();
        for group in self.maps {
            if group.members.is_empty() || group.members.len() > self.items.len() {
                return Err(ERR.into());
            }
            let bytes = unpack(&group.atlas)?;
            let (meta, pixels) = bytes.split_at_checked(8).ok_or(ERR)?;
            let shared: Arc<str> = group.atlas.into();
            let mut source: Option<super::Mesh3d> = None;
            for i in group.members {
                let part = self.items.get_mut(i).ok_or(ERR)?;
                let surface = part.surface.as_mut().ok_or(ERR)?;
                let tex = surface.mesh.texture().ok_or(ERR)?;
                if surface.shared.is_some()
                    || tex.size() != [1, 1]
                    || tex.pixels() != [255; 4]
                    || tex.cutoff != 0.
                    || surface
                        .mesh
                        .finish()
                        .is_some_and(|f| f.normal_map.is_some())
                    || surface.mesh.uvs().is_none()
                {
                    return Err(ERR.into());
                }
                let mut mesh = surface.mesh.clone();
                if let Some(first) = &source {
                    // Texture3d clones share the backing allocation on CPU
                    // and the same material key on the GPU.
                    mesh = mesh.with_texture(first.texture().ok_or(ERR)?.clone())?;
                    if let Some(finish) = first.finish() {
                        mesh = mesh.with_finish(finish.clone())?;
                    }
                } else {
                    mesh = atlas::attach(mesh, meta, pixels)?;
                    source = Some(mesh.clone());
                }
                surface.mesh = mesh;
                surface.shared = Some(Arc::clone(&shared));
                budget.include(surface)?;
            }
        }
        for part in &self.items {
            if let Some(surface) = &part.surface {
                budget.include(surface)?;
            }
        }
        Ok(self.items)
    }
}

pub(crate) fn serialize<S: Serializer>(parts: &[Part], s: S) -> Result<S::Ok, S::Error> {
    if !s.is_human_readable()
        || !parts
            .iter()
            .any(|p| p.surface.as_ref().is_some_and(|q| q.shared.is_some()))
    {
        return parts.serialize(s);
    }
    let mut items = parts.to_vec();
    let mut maps: Vec<Group<&str>> = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let Some(key) = part.surface.as_ref().and_then(|p| p.shared.as_deref()) else {
            continue;
        };
        let target = items[index].surface.as_mut().expect("cloned mesh");
        target.shared = None;
        if let Some(g) = maps.iter_mut().find(|a| std::ptr::eq(a.atlas, key)) {
            g.members.push(index);
        } else {
            maps.push(Group {
                members: vec![index],
                atlas: key,
            });
        }
    }
    Collection { items, maps }.serialize(s)
}

struct Parts;
impl<'de> Visitor<'de> for Parts {
    type Value = Vec<Part>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a part array or a collection of parts with shared texture maps")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, a: A) -> Result<Self::Value, A::Error> {
        Vec::deserialize(SeqAccessDeserializer::new(a))
    }
    fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<Self::Value, A::Error> {
        Collection::<String>::deserialize(MapAccessDeserializer::new(a))?
            .attach()
            .map_err(serde::de::Error::custom)
    }
}
pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Part>, D::Error> {
    if d.is_human_readable() {
        d.deserialize_any(Parts)
    } else {
        Vec::deserialize(d)
    }
}

/// A copied part outside the scene table must still load independently.
pub(super) fn inline(payload: &str, map: &str) -> Result<String, &'static str> {
    let pixels = unpack(map)?;
    let (meta, texels) = pixels.split_at_checked(8).ok_or(ERR)?;
    let (prefix, body) = payload.split_at_checked(4).ok_or(ERR)?;
    let off = match prefix {
        "vt1:" => 0,
        "vt2:" => 16,
        _ => return Err(ERR),
    };
    let buffer = STANDARD.decode(body).map_err(|_| ERR)?;
    let mut raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
        &buffer,
        atlas::LIMIT + 16 + 65536 * 48,
    )
    .map_err(|_| ERR)?;
    let size = if off == 0 {
        raw.len()
    } else {
        u32::from_le_bytes(*raw.first_chunk().ok_or(ERR)?) as usize
    };
    if size < 16
        || off + size > raw.len()
        || raw[off + 4..off + 12] != CARRIER
        || raw[off + size - 4..off + size] != [255; 4]
    {
        return Err(ERR);
    }
    raw[off + 4..off + 12].copy_from_slice(meta);
    raw.splice(off + size - 4..off + size, texels.iter().copied());
    if off != 0 {
        let new_len = u32::try_from(size + texels.len() - 4).map_err(|_| ERR)?;
        raw[..4].copy_from_slice(&new_len.to_le_bytes());
    }
    Ok(format!(
        "{}{}",
        prefix,
        STANDARD.encode(miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::Model3d;
    use serde_json::{json, Value};

    fn carrier(name: &str) -> Value {
        json!({"id":name,"kind":"box","surface":{
            "vertices":[[-0.4,0,0],[0.4,0,0],[0.,0.4,0]],
            "faces":[[0,1,2]],"colors":[[210,221,230],[210,221,230],[210,221,230]],
            "atlas":{"width":1,"height":1,"uv":[[0,0],[1,0],[0.5,1]],
            "rgba":STANDARD.encode([255;4])}
        }})
    }
    fn map(data: &[u8]) -> String {
        format!(
            "ta1:{}",
            STANDARD.encode(miniz_oxide::deflate::compress_to_vec_zlib(data, 4))
        )
    }
    fn fixture() -> Value {
        let pixels = [
            2, 0, 1, 0, 64, 1, 0, 0, 11, 22, 33, 44, 55, 66, 77, 88, 121, 133, 239, 144, 108, 251,
        ];
        json!({"parts":{"items":[carrier("near"),carrier("far")],"maps":[{"members":[0,1],"atlas":map(&pixels)}]}})
    }
    #[test]
    fn pooled_atlas_survives_removal_reorder_and_standalone_copy() {
        let mut scene = Model3d::parse(&fixture().to_string()).unwrap();
        let get = |i: usize| scene.parts[i].surface.as_ref().unwrap();
        let texture = get(0).mesh.texture().unwrap();
        assert_eq!(texture.size(), [2, 1]);
        assert_eq!(texture.pixels(), &[11, 22, 33, 44, 55, 66, 77, 88]);
        assert_eq!(
            texture.allocation_id(),
            get(1).mesh.texture().unwrap().allocation_id()
        );
        let mut budget = MapBudget::default();
        budget.include(get(0)).unwrap();
        budget.include(get(1)).unwrap();
        assert_eq!(budget.count, 4);
        let single: Part =
            serde_json::from_str(&serde_json::to_string(&scene.parts[1]).unwrap()).unwrap();
        let copy = single.surface.unwrap();
        assert_eq!(copy.mesh.texture(), get(0).mesh.texture());
        assert_eq!(copy.mesh.finish(), get(0).mesh.finish());
        scene.parts.reverse();
        let swap = scene.encode().unwrap();
        assert_eq!(Model3d::parse(&swap[6..]).unwrap(), scene);
        scene.parts.truncate(1);
        let small = scene.encode().unwrap();
        assert_eq!(Model3d::parse(&small[6..]).unwrap(), scene);
        assert!(small.contains("ta1:"));
    }
    #[test]
    fn detached_or_duplicate_members_and_invalid_maps_are_rejected() {
        for members in [json!([]), json!([0, 0]), json!([0, 2]), json!([-1])] {
            let mut v = fixture();
            v["parts"]["maps"][0]["members"] = members;
            assert!(Model3d::parse(&v.to_string()).is_err());
        }
        for data in [
            vec![],
            vec![255; 12],
            vec![1, 0, 1, 0, 1, 1, 0, 0, 255, 255, 255, 255],
        ] {
            let mut v = fixture();
            v["parts"]["maps"][0]["atlas"] = json!(map(&data));
            assert!(Model3d::parse(&v.to_string()).is_err());
        }
        let mut v = fixture();
        v["parts"]["items"][0]["surface"]["atlas"]["rgba"] = json!(STANDARD.encode([12; 4]));
        assert!(Model3d::parse(&v.to_string()).is_err());
    }
    #[test]
    fn cached_carrier_does_not_share_mutations_between_documents() {
        let mut v = fixture();
        let first = Model3d::parse(&v.to_string()).unwrap();
        v["parts"]["maps"][0]["atlas"] = json!(map(&[1, 0, 1, 0, 0, 0, 0, 0, 9, 8, 7, 6]));
        let second = Model3d::parse(&v.to_string()).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            first.parts[0]
                .surface
                .as_ref()
                .unwrap()
                .mesh
                .texture()
                .unwrap()
                .size(),
            [2, 1]
        );
        assert_eq!(
            second.parts[0]
                .surface
                .as_ref()
                .unwrap()
                .mesh
                .texture()
                .unwrap()
                .pixels(),
            &[9, 8, 7, 6]
        );
        let mut plain = first;
        plain.parts.clear();
        plain
            .parts
            .push(serde_json::from_value(carrier("plain")).unwrap());
        let text = plain.encode().unwrap();
        assert!(text.contains("\"parts\":["));
        assert!(!text.contains("ta1:"));
    }
}
