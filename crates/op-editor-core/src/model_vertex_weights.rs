//! Imported weights on the undeformed, indexed surface. Each vertex has four
//! joint IDs followed by four UNORM8 weights summing to 255. No decompression
//! or floating point parsing is needed on pose edits.
use super::{Skin, VertexWeights};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct PaintedWeights(Arc<[u8]>, Option<Arc<str>>);

// sw1 is raw bytes, sw2 is the same buffer in a zlib stream. Decode sw2
// exactly once on import, keeping the validated wire format for autosave.
// Mesh-local indices are u16, independent of the scene byte budget.
const MAX_BYTES: usize = (u16::MAX as usize + 1) * 8;

impl PartialEq for PaintedWeights {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Serialize for PaintedWeights {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.1 {
            Some(packed) => s.serialize_str(packed),
            None => s.serialize_str(&format!("sw1:{}", STANDARD.encode(&self.0))),
        }
    }
}

impl<'de> Deserialize<'de> for PaintedWeights {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let source = String::deserialize(d)?;
        let error = || serde::de::Error::custom("expected four normalized skin weights per vertex");
        let (bytes, wire) = if let Some(payload) = source.strip_prefix("sw1:") {
            if payload.len() > 699_052 {
                return Err(error());
            }
            (STANDARD.decode(payload).map_err(|_| error())?, None)
        } else if let Some(payload) = source.strip_prefix("sw2:") {
            // Check both the incoming and expanded sizes, including zlib overhead.
            if payload.len() > 704 * 1024 {
                return Err(error());
            }
            let compressed = STANDARD.decode(payload).map_err(|_| error())?;
            let bytes =
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, MAX_BYTES)
                    .map_err(|_| error())?;
            (bytes, Some(Arc::<str>::from(source)))
        } else {
            return Err(error());
        };
        if bytes.is_empty()
            || bytes.len() > MAX_BYTES
            || !bytes.len().is_multiple_of(8)
            || bytes
                .chunks_exact(8)
                .any(|v| v[4..].iter().map(|&x| u16::from(x)).sum::<u16>() != 255)
        {
            return Err(error());
        }
        Ok(Self(bytes.into(), wire))
    }
}
impl PaintedWeights {
    pub fn vertex_count(&self) -> usize {
        self.0.len() / 8
    }
    pub fn get(&self, index: usize) -> Option<VertexWeights> {
        if index >= self.vertex_count() {
            return None;
        }
        let v = &self.0[index * 8..];
        Some(VertexWeights {
            ids: v[..4].try_into().ok()?,
            weights: std::array::from_fn(|i| f32::from(v[4 + i]) / 255.),
        })
    }
    pub(super) fn validate(&self, bones: usize) -> Result<(), String> {
        // glTF validates zero-weight slots, too.
        if self
            .0
            .chunks_exact(8)
            .any(|v| v[..4].iter().any(|&id| usize::from(id) >= bones))
        {
            return Err("painted weights reference a missing bone".into());
        }
        Ok(())
    }
}

impl Skin {
    pub(crate) fn check_surface(&self, part: &super::super::Part) -> Result<(), String> {
        let Some(paint) = &self.painted else {
            return Ok(());
        };
        let Some(s) = &part.surface else {
            return Err("painted weights require an indexed surface".into());
        };
        if s.mesh.colors().is_none()
            || s.mesh.positions().len() != paint.vertex_count()
            || (part.finish == super::super::Finish::Fur && part.bump > 0.)
        {
            return Err("painted weights must match the final indexed surface".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::Model3d;
    use serde_json::json;

    fn spec() -> serde_json::Value {
        let payload = STANDARD.encode([
            0, 1, 0, 0, 255, 0, 0, 0, 1, 0, 0, 0, 255, 0, 0, 0, 0, 1, 0, 0, 85, 170, 0, 0,
        ]);
        json!({"parts":[{"id":"sheet","kind":"box","skin":{"bone":0,"painted":format!("sw1:{payload}")},
            "surface":{"vertices":[[0.1,0.1,0],[0.1,0.1,0],[0.2,0.3,0]],"faces":[[0,1,2]],
               "colors":[[255,255,255],[255,255,255],[255,255,255]]}}],
            "rig":{"bones":[{"name":"base","pivot":[0,0,0]},{"name":"tip","parent":0,"pivot":[0,1,0]}],
                   "clips":[{"name":"test","duration":1,"tracks":[{"bone":1,"keys":[{"time":0},{"time":1}]}]}]}})
    }
    #[test]
    fn model3d_painted_weights_match_vertex_order_and_round_trip() {
        let m = Model3d::parse(&spec().to_string()).unwrap();
        let p = &m.parts[0];
        let r = m.rig.as_ref().unwrap();
        let skin = p.skin.as_ref().unwrap();
        assert!(!skin.rigid());
        let at = super::super::Vec3::ZERO;
        assert_eq!(skin.vertex_weights(r, 0, at).ids[0], 0);
        assert_eq!(skin.vertex_weights(r, 1, at).ids[0], 1);
        assert!((skin.vertex_weights(r, 2, at).weights[1] - 2. / 3.).abs() < 1e-5);
        assert_eq!(Model3d::parse(&m.encode().unwrap()[6..]).unwrap(), m);
        let mut broken = spec();
        broken["parts"][0]["skin"]["painted"] = json!(format!(
            "sw1:{}",
            STANDARD.encode([0, 0, 0, 0, 255, 0, 0, 0])
        ));
        assert!(Model3d::parse(&broken.to_string()).is_err());
    }
    fn packed(raw: &[u8]) -> serde_json::Value {
        let payload = STANDARD.encode(miniz_oxide::deflate::compress_to_vec_zlib(raw, 5));
        json!(format!("sw2:{payload}"))
    }

    #[test]
    fn compressed_weights_have_identical_pose_and_persist_losslessly() {
        let raw = spec();
        let input = raw["parts"][0]["skin"]["painted"].as_str().unwrap();
        let decoded = STANDARD.decode(&input[4..]).unwrap();
        let mut encoded = raw.clone();
        encoded["parts"][0]["skin"]["painted"] = packed(&decoded);
        let original = Model3d::parse(&raw.to_string()).unwrap();
        let model = Model3d::parse(&encoded.to_string()).unwrap();
        assert_eq!(model, original);
        let text = model.encode().unwrap();
        let payload: serde_json::Value = serde_json::from_str(&text[6..]).unwrap();
        assert_eq!(
            payload["parts"][0]["skin"]["painted"],
            encoded["parts"][0]["skin"]["painted"]
        );
        assert_eq!(model, Model3d::parse(&text[6..]).unwrap());
    }

    #[test]
    fn compressed_weights_enforce_size_shape_sum_and_joint_bounds() {
        let w = [1, 0, 0, 0, 255, 0, 0, 0];
        let valid = w.repeat(65_536);
        let a: PaintedWeights = serde_json::from_value(packed(&valid)).unwrap();
        assert_eq!(a.vertex_count(), 65_536);
        assert_eq!(a.get(65_535).unwrap().ids[0], 1);
        assert!(a.get(65_536).is_none());
        for invalid in [
            json!("sw2:AA=="),
            json!("sw2:###"),
            json!(format!("sw2:{}", "A".repeat(704 * 1024 + 4))),
            packed(&[]),
            packed(&[0; 7]),
            packed(&[0; 24]),
            packed(&w.repeat(65_537)),
        ] {
            assert!(serde_json::from_value::<PaintedWeights>(invalid).is_err());
        }
        for invalid in [packed(&w), packed(&[0, 7, 0, 0, 255, 0, 0, 0].repeat(3))] {
            let mut model = spec();
            model["parts"][0]["skin"]["painted"] = invalid;
            assert!(Model3d::parse(&model.to_string()).is_err());
        }
    }

    #[test]
    fn model3d_invalid_painted_weights_cannot_reach_the_viewport() {
        for bad in [
            vec![],
            vec![1; 7],
            vec![1; 24],
            [0, 9, 0, 0, 255, 0, 0, 0].repeat(3),
        ] {
            let mut m = spec();
            m["parts"][0]["skin"]["painted"] = json!(format!("sw1:{}", STANDARD.encode(bad)));
            assert!(Model3d::parse(&m.to_string()).is_err());
        }
        let mut m = spec();
        m["parts"][0]["skin"]["chain"] = json!([0, 1]);
        assert!(Model3d::parse(&m.to_string()).is_err());
        m["parts"][0]["skin"]["chain"] = json!([]);
        m["parts"][0]["surface"] = json!(null);
        assert!(Model3d::parse(&m.to_string()).is_err());
    }
}
