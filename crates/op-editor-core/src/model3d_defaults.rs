use super::{Model3d, Part, Solid, SWATCHES};

impl Default for Model3d {
    fn default() -> Self {
        Self {
            version: 1,
            parts: vec![Part::new("Box 1".into(), Solid::Box)],
            active: 0,
            yaw: 32.,
            pitch: 22.,
            light: -46.,
            zoom: 1.,
            spin: false,
            rig: None,
            shadows: false,
            softbox: false,
            clay: false,
            lens_capture: false,
            shadow_capture: false,
            ambient_radius: None,
            fov: 36.,
            orthographic_height: None,
            camera_target: None,
            fill_light: 0.65,
        }
    }
}

pub(super) fn default_repeat() -> f32 {
    12.
}
pub(super) fn opaque(value: &f32) -> bool {
    *value == 1.
}
pub(super) fn solid(value: &f32) -> bool {
    *value == 0.
}
pub(super) fn unit_default() -> f32 {
    1.
}
pub(super) fn default_size() -> [f32; 3] {
    [140.; 3]
}
pub(super) fn default_color() -> String {
    SWATCHES[0].into()
}

pub(super) fn coat_roughness() -> f32 {
    0.15
}
pub(super) fn sheen_roughness() -> f32 {
    0.45
}
pub(super) fn default_coat(v: &f32) -> bool {
    *v == coat_roughness()
}
pub(super) fn default_sheen(v: &f32) -> bool {
    *v == sheen_roughness()
}
pub(super) fn default_roughness() -> f32 {
    0.72
}
