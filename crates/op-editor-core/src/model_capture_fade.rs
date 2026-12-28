//! Blend calibrated surface lighting back toward the relightable material as
//! a rig moves. A folded lid or fabric seam can lose its contact shadow without
//! storing another texture, changing its silhouette or animating transparency.
use super::Rig;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureFade {
    /// Joint index and local translation channel (X, Y, Z are 0, 1, 2).
    pub bone: usize,
    pub axis: u8,
    /// Translation at full response and at the minimum. Either sign is valid.
    pub start: f32,
    pub end: f32,
    /// Remaining response at the end of travel.
    #[serde(default)]
    pub minimum: f32,
    /// When present, use painted joint weights as the local support. At or
    /// above this value apply the full fade. Unbound vertices keep their light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub painted_peak: Option<f32>,
    /// Optional second painted region driven by the same motion. This lets
    /// both sides of a closing fold share a light source without giving the
    /// opposite side false skin weights or changing its geometry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<CaptureSupport>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureSupport {
    pub bone: usize,
    pub painted_peak: f32,
    pub strength: f32,
    /// Additional contact attenuation of the diffuse material at full
    /// travel, restricted to the companion weights. Never changes opacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_shadow: Option<f32>,
}

impl CaptureFade {
    pub(super) fn validate(&self, rig: Option<&Rig>) -> Result<(), String> {
        if rig.is_none_or(|r| self.bone >= r.bones.len()) || self.axis >= 3 {
            return Err("capture_fade requires a valid joint and local translation axis".into());
        }
        if let Some(extra) = self.companion {
            if self.painted_peak.is_none()
                || extra.bone == self.bone
                || rig.is_none_or(|r| extra.bone >= r.bones.len())
                || !(1. / 255. ..=1.).contains(&extra.painted_peak)
                || !(0. ..=1.).contains(&extra.strength)
                || extra
                    .contact_shadow
                    .is_some_and(|v| !(0. ..=1.).contains(&v))
            {
                return Err("invalid companion region for capture_fade".into());
            }
        }
        if ![self.start, self.end].iter().all(|v| v.abs() <= 100_000.)
            || (self.end - self.start).abs() < 1e-6
            || !(0.0..=1.).contains(&self.minimum)
            || self
                .painted_peak
                .is_some_and(|v| !(1. / 255. ..=1.).contains(&v))
        {
            return Err("invalid capture_fade interval or minimum".into());
        }
        Ok(())
    }

    pub(super) fn validate_part(
        &self,
        rig: Option<&Rig>,
        part: &super::Part,
    ) -> Result<(), String> {
        self.validate(rig)?;
        if self.painted_peak.is_some()
            && part
                .skin
                .as_ref()
                .and_then(|s| s.painted.as_ref())
                .is_none()
        {
            return Err("painted capture fade requires vertex weights".into());
        }
        Ok(())
    }

    /// Sum repeated influences rather than relying on slot order. The smooth
    /// falloff keeps the gradient continuous at the boundary of the painted area.
    pub fn local_weight(&self, binding: super::VertexWeights, response: f32) -> f32 {
        let Some(peak) = self.painted_peak else {
            return response;
        };
        let mut mask = Self::influence(binding, self.bone, peak);
        // The same light should not be subtracted twice at the overlap.
        if let Some(extra) = self.companion {
            mask =
                mask.max(extra.strength * Self::influence(binding, extra.bone, extra.painted_peak));
        }
        1. - (1. - response) * mask
    }

    fn influence(binding: super::VertexWeights, bone: usize, peak: f32) -> f32 {
        let amount: f32 = binding
            .ids
            .into_iter()
            .zip(binding.weights)
            .filter(|(id, _)| usize::from(*id) == bone)
            .map(|(_, w)| w)
            .sum();
        let t = (amount / peak.max(1. / 255.)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    /// Derive contact from the same eased cursor as the primary fold. The
    /// fraction is relative to rest; a partial fade never subtracts twice.
    pub fn contact_visibility(&self, binding: super::VertexWeights, response: f32) -> f32 {
        let Some(region) = self.companion else {
            return 1.;
        };
        let Some(loss) = region.contact_shadow else {
            return 1.;
        };
        if self.minimum >= 1. {
            return 1.;
        }
        let travel = ((1. - response) / (1. - self.minimum)).clamp(0., 1.);
        let mask = Self::influence(binding, region.bone, region.painted_peak);
        1. - loss * mask * travel
    }

    /// The viewport passes its own clip and time, including isolated previews.
    /// A joint without a track is at rest, independent of its parent's motion.
    pub fn weight(&self, rig: &Rig, clip: usize, time: f32) -> f32 {
        let Some(animation) = rig.clips.get(clip) else {
            return 1.;
        };
        if self.validate(Some(rig)).is_err() || !time.is_finite() {
            return 1.;
        }
        let distance = animation
            .tracks
            .iter()
            .find(|v| v.bone == self.bone)
            .filter(|v| !v.keys.is_empty())
            .map_or(0., |v| v.sample(time).0[self.axis as usize]);
        let t = ((distance - self.start) / (self.end - self.start)).clamp(0., 1.);
        let eased = t * t * (3. - 2. * t);
        1. - (1. - self.minimum) * eased
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::Model3d;

    fn rig() -> Rig {
        serde_json::from_str(
            r#"{
          "bones":[{"name":"Head","pivot":[0,2,1]},{"name":"Slide","parent":0,"pivot":[1,2,1]}],
          "clips":[{"name":"Slide","duration":1,"tracks":[
            {"bone":0,"keys":[{"time":0},{"time":1,"translation":[10,40,4]}]},
            {"bone":1,"keys":[{"time":0},{"time":1,"translation":[0,-4,0]}]}]},
            {"name":"Other","duration":1,"tracks":[{"bone":0,"keys":[
            {"time":0},{"time":1,"translation":[0,-4,0]}]}]}]
        }"#,
        )
        .unwrap()
    }

    fn driver() -> CaptureFade {
        CaptureFade {
            bone: 1,
            axis: 1,
            start: -1.,
            end: -3.,
            minimum: 0.2,
            painted_peak: None,
            companion: None,
        }
    }

    #[test]
    fn capture_fade_handles_reversed_range_clamp_and_parent_movement() {
        let r = rig();
        let d = driver();
        r.validate().unwrap();
        assert_eq!(d.weight(&r, 0, 0.2), 1.);
        assert!((d.weight(&r, 0, 0.5) - 0.6).abs() < 1e-6);
        assert!((d.weight(&r, 0, 0.75) - 0.2).abs() < 1e-6);
        assert_eq!(d.weight(&r, 1, 0.75), 1.);
        assert_eq!(d.weight(&r, 10, 0.2), 1.);
        assert_eq!(d.weight(&r, 0, f32::NAN), 1.);
        let u = CaptureFade {
            bone: 0,
            axis: 0,
            start: 0.,
            end: 10.,
            minimum: 0.,
            painted_peak: None,
            companion: None,
        };
        assert_eq!(u.weight(&r, 0, 0.5), 0.5);
        assert_eq!(u.weight(&r, 0, 1.), 0.);
    }

    #[test]
    fn capture_fade_rejects_invalid_references_and_nonfinite_limits() {
        let r = rig();
        let d = driver();
        assert!(d.validate(None).is_err());
        for q in [
            CaptureFade { bone: 2, ..d },
            CaptureFade { axis: 3, ..d },
            CaptureFade { start: -3., ..d },
            CaptureFade { end: f32::NAN, ..d },
            CaptureFade {
                start: f32::INFINITY,
                ..d
            },
            CaptureFade {
                painted_peak: Some(0.),
                ..d
            },
            CaptureFade {
                painted_peak: Some(f32::NAN),
                ..d
            },
            CaptureFade {
                painted_peak: Some(1.1),
                ..d
            },
            CaptureFade { minimum: -0.1, ..d },
            CaptureFade { minimum: 1.1, ..d },
        ] {
            assert!(q.validate(Some(&r)).is_err());
            assert_eq!(q.weight(&r, 0, 1.), 1.);
        }
    }

    #[test]
    fn capture_fade_uses_local_coverage_and_rejects_a_missing_binding() {
        use super::super::VertexWeights;
        let d = CaptureFade {
            painted_peak: Some(0.25),
            ..driver()
        };
        let point = VertexWeights {
            ids: [1, 0, 1, 0],
            weights: [0.03125, 0.875, 0.09375, 0.],
        };
        assert_eq!(driver().local_weight(point, 0.25), 0.25);
        assert_eq!(d.local_weight(VertexWeights::single(0), 0.), 1.);
        assert_eq!(d.local_weight(VertexWeights::single(1), 0.25), 0.25);
        assert_eq!(d.local_weight(point, 0.25), 0.625);
        assert_eq!(d.local_weight(point, 1.), 1.);
        let mut spec = Model3d {
            rig: Some(rig()),
            ..Default::default()
        };
        spec.parts[0].capture_fade = Some(d);
        assert!(spec.validate().unwrap_err().contains("vertex weights"));
    }

    #[test]
    fn capture_fade_is_optional_and_persists_in_scenes() {
        let mut spec = Model3d::default();
        assert!(!spec.encode().unwrap().contains("capture_fade"));
        spec.parts[0].capture_fade = Some(driver());
        assert!(spec.validate().is_err());
        spec.rig = Some(rig());
        let encoded = spec.encode().unwrap();
        let loaded = Model3d::parse(encoded.strip_prefix(super::super::PREFIX).unwrap()).unwrap();
        assert_eq!(loaded.parts[0].capture_fade, Some(driver()));
        assert_eq!(spec.parts[0].clone().capture_fade, Some(driver()));
    }

    #[test]
    fn paired_support_follows_one_driver_without_double_darkening() {
        use super::super::VertexWeights;
        let support = CaptureSupport {
            bone: 0,
            painted_peak: 0.5,
            strength: 0.75,
            contact_shadow: None,
        };
        let fold = CaptureFade {
            painted_peak: Some(0.75),
            companion: Some(support),
            ..driver()
        };
        let r = rig();
        assert!(fold.validate(Some(&r)).is_ok());
        let back = VertexWeights::single(0);
        assert_eq!(fold.local_weight(back, 1.), 1.);
        assert_eq!(fold.local_weight(back, 0.), 0.25);
        assert_eq!(fold.local_weight(back, 0.5), 0.625);
        let both = VertexWeights {
            ids: [1, 0, 1, 0],
            weights: [0.25, 0.25, 0.25, 0.25],
        };
        assert_eq!(fold.local_weight(both, 0.), 0.25);
        let data = serde_json::to_string(&fold).unwrap();
        assert_eq!(serde_json::from_str::<CaptureFade>(&data).unwrap(), fold);
        let legacy = serde_json::to_string(&driver()).unwrap();
        assert!(!legacy.contains("companion"));
    }

    #[test]
    fn paired_support_rejects_invalid_regions_and_bad_weights() {
        let r = rig();
        let support = CaptureSupport {
            bone: 0,
            painted_peak: 0.35,
            strength: 0.76,
            contact_shadow: None,
        };
        let incomplete = CaptureFade {
            companion: Some(support),
            ..driver()
        };
        assert!(incomplete.validate(Some(&r)).is_err());
        for q in [
            CaptureSupport {
                contact_shadow: Some(-0.01),
                ..support
            },
            CaptureSupport {
                contact_shadow: Some(f32::NAN),
                ..support
            },
            CaptureSupport {
                contact_shadow: Some(1.01),
                ..support
            },
            CaptureSupport { bone: 1, ..support },
            CaptureSupport { bone: 2, ..support },
            CaptureSupport {
                painted_peak: 0.,
                ..support
            },
            CaptureSupport {
                painted_peak: f32::NAN,
                ..support
            },
            CaptureSupport {
                strength: -0.001,
                ..support
            },
            CaptureSupport {
                strength: 1.1,
                ..support
            },
            CaptureSupport {
                strength: f32::NAN,
                ..support
            },
        ] {
            let d = CaptureFade {
                painted_peak: Some(0.1),
                companion: Some(q),
                ..driver()
            };
            assert!(d.validate(Some(&r)).is_err());
            assert_eq!(d.weight(&r, 0, 0.75), 1.);
        }
    }

    #[test]
    fn companion_contact_is_bounded_and_sums_duplicate_influences() {
        use super::super::VertexWeights;
        let f = CaptureFade {
            companion: Some(CaptureSupport {
                bone: 0,
                painted_peak: 0.5,
                strength: 0.7,
                contact_shadow: Some(0.4),
            }),
            painted_peak: Some(0.35),
            ..driver()
        };
        assert!(f.validate(Some(&rig())).is_ok());
        let on = VertexWeights::single(0);
        let off = VertexWeights::single(1);
        let half = VertexWeights {
            ids: [0, 1, 0, 1],
            weights: [0.125, 0.375, 0.125, 0.375],
        };
        assert_eq!(f.contact_visibility(on, 1.), 1.);
        assert_eq!(f.contact_visibility(off, 0.), 1.);
        assert_eq!(f.contact_visibility(on, f.minimum), 0.6);
        assert_eq!(f.contact_visibility(half, f.minimum), 0.8);
        assert_eq!(f.contact_visibility(on, 0.6), 0.8);
        assert_eq!(
            CaptureFade { minimum: 1., ..f }.contact_visibility(half, 0.),
            1.
        );
        assert_eq!(driver().contact_visibility(on, 0.), 1.);
        let data = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<CaptureFade>(&data).unwrap(), f);
        let old = r#"{"bone":0,"painted_peak":0.4,"strength":0.7}"#;
        let legacy: CaptureSupport = serde_json::from_str(old).unwrap();
        assert!(legacy.contact_shadow.is_none());
        assert!(!serde_json::to_string(&legacy)
            .unwrap()
            .contains("contact_shadow"));
    }
}
