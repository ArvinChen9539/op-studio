//! Authored bind-pose UVs and lit maps, independent of the procedural tiling.
//! vt1: zlib over a 12-byte LE header, a vc1 body, UNORM16 UV pairs,
//! RGBA8 albedo and optional RGB8 tangent normals. Images start at top left.
//! Maps multiply vertex tints and follow the original vertices through posing.
use super::painted;
use base64::{engine::general_purpose::STANDARD, Engine};
use jian_widgets::scene3d::{Finish3d, Mesh3d, Texture3d, Wrap3d};
use serde::Deserialize;

pub(super) const PREFIX: &str = "vt1:";
const PIXELS: usize = 1 << 20;
const HEADER: usize = 12;
pub(super) const LIMIT: usize = HEADER + painted::LIMIT + 65536 * 4 + PIXELS * 7;
const BAD: &str = "invalid or oversized surface atlas";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Atlas {
    width: u16,
    height: u16,
    uv: Vec<[f32; 2]>,
    rgba: String,
    #[serde(default)]
    normal_rgb: Option<String>,
    #[serde(default)]
    cutoff: u8,
    #[serde(default)]
    repeat: bool,
}

fn area(w: u16, h: u16) -> Result<usize, &'static str> {
    if !(1..=2048).contains(&w) || !(1..=2048).contains(&h) {
        return Err(BAD);
    }
    let size = w as usize * h as usize;
    if size > PIXELS {
        return Err(BAD);
    }
    Ok(size)
}

impl Atlas {
    pub(super) fn encode(self, body: Vec<u8>) -> Result<Vec<u8>, &'static str> {
        let n = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
        if self.uv.len() != n || self.uv.iter().flatten().any(|x| !(0.0..=1.).contains(x)) {
            return Err("atlas needs one normalized UV per vertex");
        }
        let size = area(self.width, self.height)?;
        let flags = u8::from(self.normal_rgb.is_some()) | (u8::from(self.repeat) << 1);
        let mut out = Vec::with_capacity(HEADER + body.len() + n * 4 + size * 4);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(self.width.to_le_bytes());
        out.extend(self.height.to_le_bytes());
        out.extend([self.cutoff, flags, 0, 0]);
        out.extend(body);
        for value in self.uv.into_iter().flatten() {
            out.extend(((value * 65535.).round() as u16).to_le_bytes());
        }
        let mut append = |encoded: &str, count| {
            if encoded.len() != base64::encoded_len(count, true).ok_or(BAD)? {
                return Err(BAD);
            }
            let bytes = STANDARD.decode(encoded).map_err(|_| BAD)?;
            if bytes.len() != count {
                return Err(BAD);
            }
            out.extend(bytes);
            Ok(())
        };
        append(&self.rgba, size * 4)?;
        if let Some(normal) = self.normal_rgb {
            append(&normal, size * 3)?;
        }
        Ok(out)
    }
}

pub(super) fn decode(data: &str) -> Result<Mesh3d, &'static str> {
    let raw = STANDARD.decode(data).map_err(|_| BAD)?;
    let bytes =
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&raw, LIMIT).map_err(|_| BAD)?;
    decode_bytes(&bytes)
}

pub(super) fn decode_bytes(bytes: &[u8]) -> Result<Mesh3d, &'static str> {
    let header = bytes.get(..HEADER).ok_or(BAD)?;
    let block = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
    let w = u16::from_le_bytes([header[4], header[5]]);
    let h = u16::from_le_bytes([header[6], header[7]]);
    let size = area(w, h)?;
    let flags = header[9];
    if block > painted::LIMIT || flags > 3 || header[10..] != [0, 0] {
        return Err(BAD);
    }
    let start = HEADER + block;
    let mesh = painted::decode(bytes.get(HEADER..start).ok_or(BAD)?)?;
    let end = start + mesh.positions().len() * 4;
    let normal = flags & 1 != 0;
    if bytes.len() != end + size * if normal { 7 } else { 4 } {
        return Err(BAD);
    }
    let uv = bytes[start..end]
        .chunks_exact(4)
        .map(|v| [0, 2].map(|i| f32::from(u16::from_le_bytes([v[i], v[i + 1]])) / 65535.))
        .collect();
    attach(mesh.with_uvs(uv)?, &header[4..12], &bytes[end..])
}

/// A map table uses the same atlas metadata and byte layout as vt1.
/// The inline geometry and UVs can have distinct sizes for each part.
pub(super) fn attach(mesh: Mesh3d, header: &[u8], pixels: &[u8]) -> Result<Mesh3d, &'static str> {
    let header = header.get(..8).ok_or(BAD)?;
    let w = u16::from_le_bytes([header[0], header[1]]);
    let h = u16::from_le_bytes([header[2], header[3]]);
    let flags = header[5];
    let normal = flags & 1 != 0;
    let size = area(w, h)?;
    if flags > 3 || header[6..] != [0, 0] || pixels.len() != size * if normal { 7 } else { 4 } {
        return Err(BAD);
    }
    let map = |rgba| {
        let mut t = Texture3d::from_rgba8(w.into(), h.into(), rgba)?;
        if flags & 2 == 0 {
            t.wrap = [Wrap3d::Clamp; 2];
        }
        Ok::<_, &'static str>(t)
    };
    let mut color = map(pixels[..size * 4].to_vec())?;
    color.cutoff = f32::from(header[4]) / 255.;
    let mesh = mesh.with_texture(color)?;
    if !normal {
        return Ok(mesh);
    }
    let normal_pixels = pixels[size * 4..]
        .chunks_exact(3)
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    mesh.with_finish(Finish3d {
        opacity: 1.,
        metallic: 0.,
        roughness: 0.5,
        emission: 0.,
        normal_scale: 1.,
        normal_map: Some(map(normal_pixels)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::Model3d;
    use serde_json::json;

    fn tile() -> serde_json::Value {
        json!({"parts":[{"id":"tile","kind":"box","surface":{
          "vertices":[[-0.4,0,0],[0.4,0,0],[0,0.4,0]],"faces":[[0,1,2]],
          "colors":[[210,221,230],[210,221,230],[210,221,230]],
          "atlas":{"width":2,"height":1,"uv":[[0,0],[1,0],[0.5,1]],
                   "cutoff":64,"rgba":STANDARD.encode([1,2,3,0,4,5,6,255]),
                   "normal_rgb":STANDARD.encode([150,124,253,128,128,255])}}}]})
    }

    #[test]
    fn atlas_roundtrips_bind_coordinates_color_alpha_and_normals() {
        let model = Model3d::parse(&tile().to_string()).unwrap();
        let text = model.encode().unwrap();
        assert!(text.contains("vt1:"));
        let again = Model3d::parse(text.strip_prefix(crate::model3d::PREFIX).unwrap()).unwrap();
        assert_eq!(model, again);
        let m = &again.parts[0].surface.as_ref().unwrap().mesh;
        assert_eq!(m.uvs().unwrap()[1], [1., 0.]);
        assert!((m.uvs().unwrap()[2][0] - 0.5).abs() < 1e-5);
        let t = m.texture().unwrap();
        assert_eq!(t.wrap, [Wrap3d::Clamp; 2]);
        assert_eq!(t.cutoff, 64. / 255.);
        assert_eq!(t.pixels(), &[1, 2, 3, 0, 4, 5, 6, 255]);
        let n = m.finish().unwrap().normal_map.as_ref().unwrap();
        assert_eq!(n.pixels(), &[150, 124, 253, 255, 128, 128, 255, 255]);
    }

    #[test]
    fn textured_gain_is_bounded_and_keeps_the_base_pigment() {
        let m = Model3d::parse(&tile().to_string()).unwrap();
        let atlas = m.parts[0].surface.as_ref().unwrap();
        let body = STANDARD.decode(&atlas.payload()[PREFIX.len()..]).unwrap();
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&body).unwrap();
        let mut data = Vec::from((raw.len() as u32).to_le_bytes());
        data.extend([0., -42., 0.54_f32].into_iter().flat_map(f32::to_le_bytes));
        data.extend(raw);
        data.extend([128, 115, 142, 255].repeat(3 * 12));
        let packed = |d: &[u8]| {
            format!(
                "vt2:{}",
                STANDARD.encode(miniz_oxide::deflate::compress_to_vec_zlib(d, 4))
            )
        };
        let encoded = packed(&data);
        let surface: super::super::Surface = serde_json::from_value(json!(encoded)).unwrap();
        assert!(surface.mesh.radiance_gain());
        assert_eq!(atlas.gain_illuminant(), None);
        assert_eq!(surface.gain_illuminant(), Some([-42., 0.54]));
        assert_eq!(surface.mesh.texture(), atlas.mesh.texture());
        assert_eq!(surface.mesh.uvs(), atlas.mesh.uvs());
        let sample = surface.sampled_radiance(356., 0., -42., 0.54).unwrap();
        assert_eq!(sample, vec![[128, 115, 142, 255]; 3]);
        assert!(surface.sampled_radiance(1., 0., 34., 0.54).is_none());
        assert_eq!(serde_json::to_value(&surface).unwrap(), json!(encoded));
        data.pop();
        assert!(serde_json::from_value::<super::super::Surface>(json!(packed(&data))).is_err());
    }

    #[test]
    fn atlas_checks_both_input_and_packed_streams() {
        for (key, bad) in [
            ("uv", json!([[0, 0], [1, 1]])),
            ("uv", json!([[0, 0], [2, 0], [0, 1]])),
            ("rgba", json!("AAAA")),
            ("normal_rgb", json!("?")),
            ("width", json!(0)),
            ("height", json!(2049)),
        ] {
            let mut raw = tile();
            raw["parts"][0]["surface"]["atlas"][key] = bad;
            assert!(Model3d::parse(&raw.to_string()).is_err());
        }
        assert!(area(1024, 1025).is_err());
        let m = Model3d::parse(&tile().to_string()).unwrap();
        let p = m.parts[0]
            .surface
            .as_ref()
            .unwrap()
            .payload()
            .strip_prefix(PREFIX)
            .unwrap();
        let mut bytes =
            miniz_oxide::inflate::decompress_to_vec_zlib(&STANDARD.decode(p).unwrap()).unwrap();
        for len in 0..bytes.len() {
            assert!(decode_bytes(&bytes[..len]).is_err());
        }
        for i in [0, 1, 2, 3, 4, 5, 6, 7, 9, 10, 11] {
            let saved = bytes[i];
            bytes[i] = 255;
            assert!(decode_bytes(&bytes).is_err());
            bytes[i] = saved;
        }
        bytes.push(0);
        assert!(decode_bytes(&bytes).is_err());
    }
}
