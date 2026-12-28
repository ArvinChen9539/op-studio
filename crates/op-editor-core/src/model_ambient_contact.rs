//! Local, geometry-driven ambient occlusion between selected parts.
//! Source density scales physical surface area; receivers specify the maximum
//! fraction of ambient visibility they may lose. Both use a stage-space radius.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientContact {
    Cast(f32),
    Receive(f32),
}

pub(super) fn validate(spec: &super::Model3d) -> Result<(), String> {
    if spec
        .ambient_radius
        .is_some_and(|v| !v.is_finite() || v <= 0. || v > 100_000.)
    {
        return Err("ambient_radius must be positive and at most 100000 stage units".into());
    }
    for part in &spec.parts {
        let valid = match part.ambient_contact {
            Some(AmbientContact::Cast(density)) => (0.0..=16.).contains(&density),
            Some(AmbientContact::Receive(strength)) => (0.0..=1.).contains(&strength),
            None => true,
        };
        if !valid {
            return Err(
                "ambient_contact requires cast density in 0..16 or receiver strength in 0..1"
                    .into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{super::Model3d, AmbientContact as Role};

    #[test]
    fn ambient_contact_is_optional_bounded_and_round_trips() {
        let mut spec = Model3d::default();
        let old = spec.encode().unwrap();
        assert!(!old.contains("ambient_contact"));
        assert!(!old.contains("ambient_radius"));
        for x in [-1., 0., 100_001., f32::INFINITY, f32::NAN] {
            spec.ambient_radius = Some(x);
            assert!(spec.validate().is_err());
        }
        spec.ambient_radius = Some(1.75);
        for r in [
            Role::Cast(-0.1),
            Role::Cast(f32::NAN),
            Role::Cast(17.),
            Role::Receive(1.1),
            Role::Receive(f32::NEG_INFINITY),
            Role::Receive(-1.),
        ] {
            spec.parts[0].ambient_contact = Some(r);
            assert!(spec.validate().is_err());
        }
        for role in [Role::Cast(0.65), Role::Receive(0.23)] {
            spec.parts[0].ambient_contact = Some(role);
            let file = spec.encode().unwrap();
            let restored =
                Model3d::parse(file.strip_prefix(super::super::PREFIX).unwrap()).unwrap();
            assert_eq!(restored.ambient_radius, spec.ambient_radius);
            assert_eq!(restored.parts[0].ambient_contact, Some(role));
        }
    }
}
