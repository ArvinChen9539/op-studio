//! Resource bounds for the native 3D stage. Existing byte, atlas, per-surface,
//! triangle and procedural primitive limits are independent of part granularity.
use super::Model3d;

pub const MAX_PARTS: usize = 384;
const MAX_PRIMITIVES: usize = 256;
/// Count every surface instance, including hidden parts, before constructing a stage.
pub const MAX_CUSTOM_TRIANGLES: usize = 2_000_000;
/// Only compact indexed stages may use the additional index budget.
/// At 12 bytes per triangle the extra 400k faces cost at most 4.8 MB
/// of u32 indices. Vertex-heavy scenes keep the previous face limit.
pub(super) const BASE_CUSTOM_TRIANGLES: usize = 1_600_000;
const COMPACT_VERTEX_BUDGET: usize = 1_600_000;
pub(super) fn triangle_budget(vertices: usize) -> usize {
    if vertices <= COMPACT_VERTEX_BUDGET {
        MAX_CUSTOM_TRIANGLES
    } else {
        BASE_CUSTOM_TRIANGLES
    }
}

impl Model3d {
    pub fn primitive_slots_full(&self) -> bool {
        self.parts.len() >= MAX_PRIMITIVES
            && self.parts.iter().filter(|p| p.surface.is_none()).count() >= MAX_PRIMITIVES
    }

    pub(super) fn validate_part_budget(&self) -> Result<(), String> {
        if self.version != 1
            || self.parts.is_empty()
            || self.parts.len() > MAX_PARTS
            || self.active >= self.parts.len()
        {
            return Err(format!(
                "3D v1 requires 1..{MAX_PARTS} parts and a valid active index"
            ));
        }
        let mut primitive_count = 0;
        let mut vertices = 0;
        if self.parts.len() > MAX_PRIMITIVES {
            for part in &self.parts {
                if let Some(surface) = &part.surface {
                    vertices += surface.mesh.positions().len();
                } else {
                    primitive_count += 1;
                }
            }
            if primitive_count > MAX_PRIMITIVES || vertices > COMPACT_VERTEX_BUDGET {
                return Err("large part sets require compact indexed surfaces and at most 256 procedural primitives".into());
            }
        }
        Ok(())
    }
}
