//! Property inputs shared by the two editor hosts. A field can only write to
//! the active 3D part or its own camera, never to the outer 2D rectangle.
use super::{EditorState, Model3d};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field3d {
    Name,
    Color,
    Position(usize),
    Size(usize),
    Rotation(usize),
    Orbit,
    Tilt,
    Zoom,
    Light,
}
impl Field3d {
    pub fn is_view(self) -> bool {
        matches!(self, Self::Orbit | Self::Tilt | Self::Zoom | Self::Light)
    }
    pub fn seed(self, m: &Model3d) -> String {
        let p = &m.parts[m.active];
        match self {
            Self::Color => p.color.clone(),
            Self::Name => p.id.clone(),
            Self::Position(i) => p.at.get(i).map(ToString::to_string).unwrap_or_default(),
            Self::Size(i) => p.size.get(i).map(ToString::to_string).unwrap_or_default(),
            Self::Rotation(i) => p.rotate.get(i).map(ToString::to_string).unwrap_or_default(),
            Self::Orbit => m.yaw.to_string(),
            Self::Tilt => m.pitch.to_string(),
            Self::Light => m.light.to_string(),
            Self::Zoom => (m.zoom * 100.).to_string(),
        }
    }
}

impl EditorState {
    pub fn edit_stage_field(&mut self, field: Field3d, value: &str) -> bool {
        let Some(mut m) = self.stage_spec() else {
            return false;
        };
        let id = self.selection.anchor.clone();
        if !self.model_editable(&id) || (m.parts[m.active].locked && !field.is_view()) {
            return false;
        }
        let input = value.trim();
        if input == field.seed(&m) {
            return false;
        }
        let p = &mut m.parts[m.active];
        match field {
            Field3d::Name => p.id = input.to_owned(),
            Field3d::Color => {
                p.color = format!("#{}", input.trim_start_matches('#').to_ascii_uppercase())
            }
            _ => {
                let Ok(v) = input.parse::<f32>() else {
                    return false;
                };
                if !v.is_finite() {
                    return false;
                }
                match field {
                    Field3d::Position(i) if i < 3 => p.at[i] = v,
                    Field3d::Size(i) if i < 3 => p.size[i] = v,
                    Field3d::Rotation(i) if i < 3 => p.rotate[i] = v,
                    Field3d::Orbit => {
                        m.yaw = v;
                        m.spin = false;
                    }
                    Field3d::Tilt => m.pitch = v,
                    Field3d::Zoom => m.zoom = v / 100.,
                    Field3d::Light => m.light = v,
                    _ => return false,
                }
            }
        }
        self.set_model_3d(&id, &m)
    }
}
