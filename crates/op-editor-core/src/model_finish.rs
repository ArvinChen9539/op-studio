use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Finish {
    #[default]
    Plain,
    Stone,
    Gold,
    Iron,
    Timber,
    Glaze,
    Snow,
    Silk,
    Fur,
    Satin,
    Pearl,
    Lace,
    Skin,
    Hair,
    Sheer,
    Patent,
}
impl Finish {
    pub const ALL: [Self; 16] = [
        Self::Plain,
        Self::Stone,
        Self::Gold,
        Self::Iron,
        Self::Timber,
        Self::Glaze,
        Self::Snow,
        Self::Silk,
        Self::Fur,
        Self::Satin,
        Self::Pearl,
        Self::Lace,
        Self::Skin,
        Self::Hair,
        Self::Sheer,
        Self::Patent,
    ];
    /// Locale key of the finish's name.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Plain => "model3d.finish.plain",
            Self::Stone => "model3d.finish.stone",
            Self::Gold => "model3d.finish.gold",
            Self::Iron => "model3d.finish.iron",
            Self::Timber => "model3d.finish.timber",
            Self::Glaze => "model3d.finish.glaze",
            Self::Snow => "model3d.finish.snow",
            Self::Silk => "model3d.finish.silk",
            Self::Fur => "model3d.finish.fur",
            Self::Satin => "model3d.finish.satin",
            Self::Pearl => "model3d.finish.pearl",
            Self::Lace => "model3d.finish.lace",
            Self::Skin => "model3d.finish.skin",
            Self::Hair => "model3d.finish.hair",
            Self::Sheer => "model3d.finish.sheer",
            Self::Patent => "model3d.finish.patent",
        }
    }
    pub fn preset(self) -> [f32; 4] {
        match self {
            Self::Plain => [0., 0.72, 0., 12.],
            Self::Stone => [0., 0.87, 1.2, 11.],
            Self::Gold => [0.86, 0.28, 0.48, 5.],
            Self::Iron => [0.72, 0.38, 0.83, 7.],
            Self::Timber => [0., 0.58, 0.7, 14.],
            Self::Glaze => [0.08, 0.24, 0.48, 7.],
            Self::Snow => [0., 0.84, 0.62, 12.],
            Self::Fur => [0., 0.83, 1., 8.],
            Self::Satin => [0.12, 0.235, 0.28, 13.],
            Self::Pearl => [0.15, 0.18, 0.05, 12.],
            Self::Lace => [0., 0.61, 0.67, 6.],
            Self::Skin => [0., 0.62, 0.65, 4.6],
            Self::Silk => [0., 0.49, 0.28, 4.],
            Self::Hair => [0., 0.39, 0., 9.],
            Self::Sheer => [0., 0.55, 0., 7.],
            Self::Patent => [0., 0.15, 0., 7.],
        }
    }
}

impl super::Part {
    /// Select a complete finish while keeping geometry, base color and opacity.
    pub fn apply_finish(&mut self, f: Finish) {
        self.finish = f;
        [self.metallic, self.roughness, self.bump, self.tile_size] = f.preset();
        self.specular = match f {
            Finish::Skin => 0.18,
            Finish::Hair => 0.105,
            Finish::Sheer => 0.128,
            Finish::Patent => 0.51,
            _ => 1.,
        };
        [
            self.clearcoat,
            self.coat_roughness,
            self.sheen,
            self.sheen_roughness,
            self.anisotropy,
        ] = match f {
            Finish::Glaze => [0.78, 0.13, 0., 0.45, 0.],
            Finish::Pearl => [0.61, 0.20, 0.24, 0.28, 0.],
            Finish::Satin => [0., 0.15, 0.41, 0.24, 0.80],
            Finish::Silk => [0., 0.15, 0.32, 0.38, 0.52],
            Finish::Lace => [0., 0.15, 0.29, 0.66, 0.12],
            Finish::Fur => [0., 0.15, 0.37, 0.74, 0.],
            Finish::Iron => [0., 0.15, 0., 0.45, 0.46],
            Finish::Hair => [0., 0.15, 0.21, 0.48, 0.84],
            Finish::Sheer => [0., 0.15, 0.15, 0.36, 0.29],
            Finish::Patent => [0.91, 0.15, 0., 0.45, 0.],
            _ => [0., 0.15, 0., 0.45, 0.],
        };
    }
}
