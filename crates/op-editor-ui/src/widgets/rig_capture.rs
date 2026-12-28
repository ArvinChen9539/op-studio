//! A turntable records light relative to a camera circling an upright subject.
//! Evaluate the camera in the posed part's local frame. As the surface bends
//! or rolls away from a single upright frame, defer to the material shader.
use jian_widgets::scene3d::{Object3d, Vec3};
use op_editor_core::model3d::{Palette, Rig, Skin};

/// Central viewing ray of the posed surface. The scatter of the sampled
/// rays bounds how well a single direction represents a perspective draw.
/// In particular a long lens approaches the parallel projection smoothly.
pub(super) fn perspective(
    eye: Vec3,
    object: &Object3d,
    pose: Option<(&Rig, &Palette, &Skin)>,
) -> Option<(f32, f32, f32)> {
    let vertices = object.mesh.positions();
    let count = vertices.len().min(48);
    let mut rays = [Vec3::ZERO; 48];
    let mut axis = Vec3::ZERO;
    for (j, ray) in rays[..count].iter_mut().enumerate() {
        let i = (2 * j + 1) * vertices.len() / (2 * count);
        let p = object.transform.transform_point3(vertices[i].into());
        let at = if let Some((rig, palette, skin)) = pose {
            let binding = skin.vertex_weights(rig, i, p);
            binding
                .weighted(&palette.matrices)
                .ok()?
                .transform_point3(p)
        } else {
            p
        };
        *ray = (eye - at).try_normalize()?;
        axis += *ray;
    }
    let dir = axis.try_normalize()?;
    let spread = rays[..count]
        .iter()
        .map(|ray| ray.distance(dir))
        .fold(0.0_f32, f32::max);
    // The measured ring is spaced at 30 degrees. Begin to fall back at
    // ~4 degrees of divergence, reaching pure material shading by ~15.
    let u = ((0.261 - spread) / 0.191).clamp(0., 1.);
    if u == 0. {
        return None;
    }
    Some((
        dir.x.atan2(dir.z).to_degrees(),
        dir.y.clamp(-1., 1.).asin().to_degrees(),
        u * u * (3. - 2. * u),
    ))
}

/// An explicitly joint-anchored capture has one optical origin. Taking a
/// mean over each fragment's vertices gives different perspective rays
/// after a mesh cut, even when all the world-space points are unchanged.
/// Use the same pivot for the ray in both the bind and the posed viewport.
pub(super) fn joint_ray(
    eye: Vec3,
    rig: &Rig,
    pose: Option<&Palette>,
    bone: usize,
) -> Option<(f32, f32, f32)> {
    let origin = match pose {
        Some(palette) => *palette.joints.get(bone)?,
        None => rig.bones.get(bone)?.pivot.into(),
    };
    let dir = (eye - origin).try_normalize()?;
    Some((
        dir.x.atan2(dir.z).to_degrees(),
        dir.y.clamp(-1., 1.).asin().to_degrees(),
        1.,
    ))
}

/// For a cut using a shared capture frame, derive orientation from the
/// authored joint, independent of the vertex order or the visible subset.
pub(super) fn at_joint(
    pose: &Palette,
    bone: usize,
    yaw: f32,
    pitch: f32,
) -> Option<(f32, f32, f32)> {
    let m = pose.matrices.get(bone)?;
    frame(
        m.x_axis.truncate().try_normalize()?,
        m.z_axis.truncate().try_normalize()?,
        yaw,
        pitch,
    )
}

pub(super) fn reproject(
    rig: &Rig,
    pose: &Palette,
    skin: &Skin,
    object: &Object3d,
    yaw: f32,
    pitch: f32,
) -> Option<(f32, f32, f32)> {
    let mut right = Vec3::ZERO;
    let mut front = Vec3::ZERO;
    let vertices = object.mesh.positions();
    let samples = if skin.rigid() {
        1
    } else {
        vertices.len().min(48)
    };
    // Sample the binding on the surface, not at the pivot: small end joints
    // should have little effect on a much larger parent surface.
    for j in 0..samples {
        let i = (2 * j + 1) * vertices.len() / (2 * samples);
        let p = object.transform.transform_point3(vertices[i].into());
        let v = skin.vertex_weights(rig, i, p);
        for (id, w) in v.ids.into_iter().zip(v.weights) {
            if w <= 0. {
                continue;
            }
            let m = pose.matrices.get(id as usize)?;
            right += m.x_axis.truncate().try_normalize()? * w;
            front += m.z_axis.truncate().try_normalize()? * w;
        }
    }
    frame(right / samples as f32, front / samples as f32, yaw, pitch)
}

fn frame(right: Vec3, front: Vec3, yaw: f32, pitch: f32) -> Option<(f32, f32, f32)> {
    // Length loss of the averaged axes measures angular scatter. The Y
    // component of the cross product also discounts pitch and roll.
    let coherence = front.cross(right).y;
    if !coherence.is_finite() || coherence <= 0.84 {
        return None;
    }
    let t = ((coherence - 0.84) / 0.16).min(1.);
    let confidence = t * t * (3. - 2. * t);
    let up = front.cross(right).try_normalize()?;
    let f = front.try_normalize()?;
    let r = up.cross(f);
    let (s, c) = yaw.to_radians().sin_cos();
    let (v, h) = pitch.to_radians().sin_cos();
    let eye = Vec3::new(s * h, v, c * h);
    let azimuth = eye.dot(r).atan2(eye.dot(f)).to_degrees();
    let elevation = eye.dot(up).clamp(-1., 1.).asin().to_degrees();
    Some((azimuth, elevation, confidence))
}

/// Keep the resident ring for still surfaces. During an active painted
/// deformation only the affected part needs a local, per-vertex blend.
/// The alpha of the radiance sample controls lighting, never visibility.
pub(super) fn viewport_lighting(
    part: &op_editor_core::model3d::Part,
    mesh: &jian_widgets::scene3d::Mesh3d,
    [azimuth, pitch, key, fill]: [f32; 4],
    ray_offset: f32,
    confidence: f32,
    response: f32,
) -> Option<jian_widgets::scene3d::Mesh3d> {
    let surface = part.surface.as_ref()?;
    // Joint-anchored skin tiles share a local pigment calibration across
    // their seams. Its gain multiplies the live BRDF. Changing the studio
    // lamp must not switch it off and expose raw, mismatched tile colours.
    // Preserve lens parallax, pose confidence, and the painted blink fade.
    let [key, fill] = if part.capture_at_joint
        && part.skin.is_some()
        && part.finish == op_editor_core::model3d::Finish::Skin
        && key.is_finite()
        && fill.is_finite()
    {
        surface.gain_illuminant().unwrap_or([key, fill])
    } else {
        [key, fill]
    };
    let light = key + ray_offset;
    let driver = part
        .capture_fade
        .filter(|f| f.painted_peak.is_some() && response < 1.);
    if let Some(fade) = driver {
        let paint = part.skin.as_ref()?.painted.as_ref()?;
        if mesh.positions().len() != paint.vertex_count() {
            return None;
        }
        // Material occlusion survives a lighting change even if the measured
        // turntable contributes no radiance at the new camera orientation.
        let mut active = mesh.clone();
        let contact = fade
            .companion
            .and_then(|region| region.contact_shadow)
            .unwrap_or_default()
            > 0.;
        if contact {
            let mut values = Vec::with_capacity(paint.vertex_count());
            for i in 0..paint.vertex_count() {
                let base = mesh.occlusion().map_or(1., |x| x[i]);
                values.push(base * fade.contact_visibility(paint.get(i)?, response));
            }
            active = active.with_occlusion(values).ok()?;
        }
        let Some(mut samples) = surface.sampled_radiance(azimuth, pitch, light, fill) else {
            return contact.then_some(active);
        };
        for (index, sample) in samples.iter_mut().enumerate() {
            let strength = fade.local_weight(paint.get(index)?, response);
            sample[3] = (f32::from(sample[3]) * confidence * strength).round() as u8;
        }
        active.with_radiance(samples).ok()
    } else {
        surface.weighted_viewport_radiance(mesh, azimuth, pitch, light, fill, confidence * response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_widgets::scene3d::{Mat4, Quat};

    #[test]
    fn model3d_joint_skin_gain_survives_relighting_but_respects_the_capture_cone() {
        use op_editor_core::model3d::{Finish, Part};
        // One opaque texel and a triangle with twelve relative samples.
        let mut p: Part = serde_json::from_str(
            r#"{"id":"tile","kind":"box","skin":{"bone":0},"surface":"vt2:eNoLZIABjUOFtlz2pkAWIxCCADOYDQT/GRnqG4AUA0M9AxL4j4TAgJGBCSLxH0K+Orz4f3v/lEGFAfRDcPk="}"#,
        ).unwrap();
        let sample = |p: &Part, pitch, key, fill, offset| {
            let mesh = &p.surface.as_ref().unwrap().mesh;
            viewport_lighting(p, mesh, [0., pitch, key, fill], offset, 0.8, 0.5)
                .and_then(|m| m.radiance_views().map(|v| v.blend()[1]))
        };
        p.finish = Finish::Skin;
        assert_eq!(sample(&p, 0., 48., 0.9, 0.), None);
        p.capture_at_joint = true;
        let reference = sample(&p, 0., -42., 0.54, 0.);
        assert_eq!(reference, Some(0.4));
        assert_eq!(sample(&p, 0., 48., 0.9, 0.), reference);
        assert_eq!(sample(&p, 0., 48., 0.9, 34.), None);
        assert_eq!(sample(&p, 20., 48., 0.9, 0.), None);
        assert_eq!(sample(&p, 0., f32::NAN, 0.9, 0.), None);
        p.finish = Finish::Hair;
        assert_eq!(sample(&p, 0., 48., 0.9, 0.), None);
        p.finish = Finish::Skin;
        p.skin = None;
        assert_eq!(sample(&p, 0., 48., 0.9, 0.), None);
    }

    #[test]
    fn joint_frame_is_independent_of_the_region_and_ignores_translation() {
        let mut pose = Palette {
            matrices: vec![Mat4::from_rotation_y(0.73)],
            joints: vec![Vec3::ZERO],
        };
        let (angle, pitch, confidence) = at_joint(&pose, 0, 75., 4.).unwrap();
        assert!((angle - (75.0 - 0.73_f32.to_degrees())).abs() < 1e-4);
        assert!((pitch - 4.).abs() < 1e-4 && confidence > 0.999);
        pose.matrices[0] = Mat4::from_translation(Vec3::new(4., -18., 3.)) * pose.matrices[0];
        assert_eq!(
            at_joint(&pose, 0, 75., 4.),
            Some((angle, pitch, confidence))
        );
        assert!(at_joint(&pose, 1, 75., 4.).is_none());
    }

    #[test]
    fn perspective_joint_ray_tracks_the_same_anchor_in_bind_and_motion() {
        let rig: Rig = serde_json::from_str(
            r#"{"bones":[{"name":"head","pivot":[2,1,0]}],"clips":[{"name":"shift","duration":1,"tracks":[{"bone":0,"keys":[{"time":0},{"time":1,"translation":[3,4,0]}]}]}]}"#,
        )
        .unwrap();
        let at_rest = rig.sample(0, 0.);
        let moved = rig.sample(0, 1.);
        let eye = Vec3::new(2., 1., 25.);
        let rest = joint_ray(eye, &rig, None, 0).unwrap();
        assert_eq!(rest, (0., 0., 1.));
        assert_eq!(Some(rest), joint_ray(eye, &rig, Some(&at_rest), 0));
        let offset = Vec3::new(3., 4., 0.);
        assert_eq!(Some(rest), joint_ray(eye + offset, &rig, Some(&moved), 0));
        let view = joint_ray(eye, &rig, Some(&moved), 0).unwrap();
        assert!(view.0 < -6. && view.1 < -8.);
        assert!(joint_ray(moved.joints[0], &rig, Some(&moved), 0).is_none());
        assert!(joint_ray(eye, &rig, None, 1).is_none());
    }

    #[test]
    fn perspective_capture_measures_parallax_and_rejects_a_close_camera() {
        use jian_widgets::scene3d::{Mat4, Mesh3d};
        let object = Object3d::new(
            0,
            Mesh3d::new(
                vec![[-1., 0., 0.], [1., 0., 0.], [0., 0.1, 0.]],
                vec![0, 1, 2],
            )
            .unwrap(),
            Mat4::from_translation([2., 0., 0.].into()),
            super::super::Color::rgb_u8(255, 255, 255),
        );
        let (a, _, weight) = perspective(Vec3::new(0., 0., 100.), &object, None).unwrap();
        assert!(a < -1. && a > -1.2 && weight > 0.999);
        let (_, _, weight) = perspective(Vec3::new(2., 0., 6.), &object, None).unwrap();
        assert!(weight > 0. && weight < 1.);
        assert!(perspective(Vec3::new(2., 0., 1.), &object, None).is_none());
    }

    #[test]
    fn rig_capture_tracks_yaw_across_the_seam() {
        let q = Quat::from_rotation_y(28_f32.to_radians());
        let (y, p, w) = frame(q * Vec3::X, q * Vec3::Z, 14., 3.).unwrap();
        assert!((y + 14.).abs() < 1e-4 && (p - 3.).abs() < 1e-4 && w > 0.9999);
    }

    #[test]
    fn rig_capture_fades_on_roll_bending_and_degenerate_frames() {
        let q = Quat::from_rotation_z(20_f32.to_radians());
        let (_, _, w) = frame(q * Vec3::X, Vec3::Z, 0., 0.).unwrap();
        assert!(w > 0. && w < 1.);
        assert!(frame(Vec3::X * 0.72, Vec3::Z, 0., 0.).is_none());
        assert!(frame(Vec3::ZERO, Vec3::ZERO, 0., 0.).is_none());
        assert!(frame(Vec3::X, -Vec3::Z, 0., 0.).is_none());
    }

    #[test]
    fn rig_capture_follows_preview_clock_and_preserves_export_material() {
        use super::super::{render_scene, scene};
        use op_editor_core::model3d::Model3d;
        // One triangle, twelve samples at zero elevation, zero light offset and no fill.
        let mut spec = Model3d {
            orthographic_height: Some(100.),
            softbox: true,
            shadows: false,
            spin: false,
            yaw: 0.,
            pitch: 0.,
            light: 0.,
            fill_light: 0.,
            parts: serde_json::from_str(r#"[{"id":"cap","kind":"box","skin":{"bone":0},"surface":"vr1:eJwzZUAFzEDMCGL8Z2SobwBSDAz1yPL/kRAYMDIwMUyrkPs/mDAAPbxVwg=="}]"#).unwrap(),
            rig: serde_json::from_str(r#"{"bones":[{"name":"joint","pivot":[0,0,0]}],"playing":true,"clips":[{"name":"turn","duration":1,"tracks":[{"bone":0,"keys":[{"time":0},{"time":1,"rotation":[0,30,0]}]}]}]}"#).unwrap(),
            ..Default::default()
        };
        let rest = render_scene(&spec, 1., 0.);
        let moved = render_scene(&spec, 1., 0.5);
        let view = moved.objects[0].mesh.radiance_views().unwrap();
        assert_eq!(
            rest.objects[0].mesh.radiance_views().unwrap().offsets(),
            [0, 12]
        );
        assert_eq!(view.offsets(), [132, 0]);
        assert!((view.blend()[0] - 0.5).abs() < 1e-5);
        assert!(scene(&spec, 1., 0.5).objects[0]
            .mesh
            .radiance_views()
            .is_none());
        spec.orthographic_height = None;
        spec.fov = 9.;
        let legacy = render_scene(&spec, 1., 0.5);
        assert!(legacy.objects[0].mesh.radiance_views().is_none());
        assert!(!spec.encode().unwrap().contains("lens_capture"));
        spec.lens_capture = true;
        let saved = spec.encode().unwrap();
        assert!(Model3d::parse(&saved[6..]).unwrap().lens_capture);
        let lens = render_scene(&spec, 1., 0.5);
        assert!(lens.objects[0].mesh.radiance_views().is_some());
        spec.shadows = true;
        assert!(render_scene(&spec, 1., 0.5).objects[0]
            .mesh
            .radiance_views()
            .is_none());
        assert!(!spec.encode().unwrap().contains("shadow_capture"));
        spec.shadow_capture = true;
        let saved = Model3d::parse(&spec.encode().unwrap()[6..]).unwrap();
        assert!(saved.shadow_capture);
        for height in [None, Some(100.)] {
            let mut active = saved.clone();
            active.orthographic_height = height;
            let shaded = render_scene(&active, 1., 0.5);
            assert!(shaded.shadow.is_some());
            assert!(shaded.objects[0].mesh.radiance_views().is_some());
            let exported = scene(&active, 1., 0.5);
            assert!(exported.objects[0].mesh.radiance_views().is_none());
            active.softbox = false;
            assert!(render_scene(&active, 1., 0.5).objects[0]
                .mesh
                .radiance_views()
                .is_none());
        }
    }

    #[test]
    fn model3d_fade_tracks_the_sampled_joint_and_does_not_affect_other_parts() {
        use super::super::{render_scene, scene};
        use op_editor_core::model3d::{CaptureFade, Model3d};
        let mut m=Model3d{
            softbox:true,shadows:false,spin:false,yaw:0.,pitch:0.,light:0.,fill_light:0.,
            orthographic_height:Some(100.),
            parts:serde_json::from_str(r#"[{"id":"first","kind":"box","skin":{"bone":0},"surface":"vr1:eJwzZUAFzEDMCGL8Z2SobwBSDAz1yPL/kRAYMDIwMUyrkPs/mDAAPbxVwg=="}]"#).unwrap(),
            rig:serde_json::from_str(r#"{"bones":[{"name":"hinge","pivot":[0,0,0]}],"playing":true,"clips":[{"name":"moving","duration":1,"tracks":[{"bone":0,"keys":[{"time":0},{"time":1,"translation":[0,-4,0]}]}]}]}"#).unwrap(),
            ..Default::default()
        };
        let mut second = m.parts[0].clone();
        second.id = "other".into();
        m.parts.push(second);
        m.parts[0].capture_fade = Some(CaptureFade {
            bone: 0,
            axis: 1,
            start: 0.,
            end: -3.,
            minimum: 0.,
            painted_peak: None,
            companion: None,
        });
        let checked = Model3d::parse(&m.encode().unwrap()[6..]).unwrap();
        for (time, amount) in [(0., 1.), (0.375, 0.5), (0.75, 0.)] {
            let stage = render_scene(&checked, 1., time);
            let strength = |i: usize| stage.objects[i].mesh.radiance_views().unwrap().blend()[1];
            assert!((strength(0) - amount).abs() < 1e-5);
            assert!((strength(1) - 1.).abs() < 1e-5);
            assert!(scene(&checked, 1., time).objects[0]
                .mesh
                .radiance_views()
                .is_none());
        }
        let rig = m.rig.as_mut().unwrap();
        rig.playing = false;
        rig.time = 0.375;
        let held = render_scene(&m, 1., 0.75);
        assert!((held.objects[0].mesh.radiance_views().unwrap().blend()[1] - 0.5).abs() < 1e-5);
        m.clay = true;
        assert!(render_scene(&m, 1., 0.75).objects[0]
            .mesh
            .radiance_views()
            .is_none());
    }

    #[test]
    fn model3d_painted_fade_changes_only_bound_vertices_and_restores_a_resident_view() {
        use super::super::render_scene;
        use op_editor_core::model3d::Model3d;
        // Weight of bone 1 at the three test vertices is 0, 64 and 255.
        let m=Model3d{
            softbox:true,shadows:false,spin:false,yaw:0.,pitch:0.,light:0.,fill_light:0.,
            orthographic_height:Some(100.),
            parts:serde_json::from_str(r#"[{"id":"bound","kind":"box","skin":{"bone":0,"painted":"sw1:AAEAAP8AAAAAAQAAv0AAAAABAAAA/wAA"},"capture_fade":{"bone":1,"axis":1,"start":0,"end":-3,"painted_peak":0.5},"surface":"vr1:eJwzZUAFzEDMCGL8Z2SobwBSDAz1yPL/kRAYMDIwMUyrkPs/mDAAPbxVwg=="}]"#).unwrap(),
            rig:serde_json::from_str(r#"{"bones":[{"name":"still","pivot":[0,0,0]},{"name":"move","parent":0,"pivot":[0,1,0]}],"playing":true,"clips":[{"name":"moving","duration":1,"tracks":[{"bone":1,"keys":[{"time":0},{"time":1,"translation":[0,-4,0]}]}]}]}"#).unwrap(),
            ..Default::default()
        };
        let scene = Model3d::parse(&m.encode().unwrap()[6..]).unwrap();
        let active = render_scene(&scene, 1., 0.75);
        let light = active.objects[0].mesh.radiance().unwrap();
        assert_eq!(light[0][3], 255);
        assert!((126..=129).contains(&light[1][3]));
        assert_eq!(light[2][3], 0);
        let rest = render_scene(&scene, 1., 0.);
        assert!(rest.objects[0].mesh.radiance_views().is_some());
        assert!(rest.objects[0].mesh.radiance().is_none());
    }

    #[test]
    fn model3d_companion_occlusion_tracks_the_solved_fold_and_clears_on_rewind() {
        use super::super::render_scene;
        use op_editor_core::model3d::Model3d;
        let m=Model3d{
            softbox:true,shadows:false,spin:false,yaw:0.,pitch:0.,light:0.,fill_light:0.,
            orthographic_height:Some(100.),
            parts:serde_json::from_str(r#"[{"id":"bound","kind":"box","skin":{"bone":0,"painted":"sw1:AAEAAP8AAAAAAQAAv0AAAAABAAAA/wAA"},"capture_fade":{"bone":1,"axis":1,"start":0,"end":-3,"painted_peak":0.5,"companion":{"bone":0,"strength":0.6,"painted_peak":1,"contact_shadow":0.4}},"surface":"vr1:eJwzZUAFzEDMCGL8Z2SobwBSDAz1yPL/kRAYMDIwMUyrkPs/mDAAPbxVwg=="}]"#).unwrap(),
            rig:serde_json::from_str(r#"{"bones":[{"name":"still","pivot":[0,0,0]},{"name":"move","parent":0,"pivot":[0,1,0]}],"playing":true,"clips":[{"name":"moving","duration":1,"tracks":[{"bone":1,"keys":[{"time":0},{"time":1,"translation":[0,-4,0]}]}]}]}"#).unwrap(),
            ..Default::default()
        };

        let scene = Model3d::parse(&m.encode().unwrap()[6..]).unwrap();
        let original = render_scene(&scene, 1., 0.);
        let saved = &original.objects[0].mesh;
        let base = saved
            .occlusion()
            .map_or_else(|| vec![1.; 3], |v| v.to_vec());
        let closed = render_scene(&scene, 1., 0.75);
        let obj = &closed.objects[0].mesh;
        let ambient = obj.occlusion().unwrap();
        assert!((ambient[0] - base[0] * 0.6).abs() < 1e-5_f32);
        assert!(ambient[1] < base[1] && ambient[1] > base[1] * 0.6);
        assert_eq!(ambient[2], base[2]);
        assert_eq!(obj.positions(), saved.positions());
        let again = render_scene(&scene, 1., 0.);
        assert_eq!(again.objects[0].mesh.occlusion(), saved.occlusion());
    }
}
