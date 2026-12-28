//! Transport smooth normals across the part of a deformation which is
//! invisible to a pointwise normal matrix (for example a sliding eyelid).
use super::Job;
use jian_widgets::scene3d::{Mesh3d, Quat, Vec3};

fn planes(mesh: &Mesh3d) -> Vec<[f32; 3]> {
    let mut sum = vec![Vec3::ZERO; mesh.positions().len()];
    let position = |i: u32| Vec3::from(mesh.positions()[i as usize]);
    for ids in mesh.indices().chunks_exact(3) {
        let a = position(ids[0]);
        let area = (position(ids[1]) - a).cross(position(ids[2]) - a);
        for i in ids {
            sum[*i as usize] += area;
        }
    }
    sum.into_iter()
        .map(|v| v.normalize_or_zero().to_array())
        .collect()
}

pub(super) fn transport(job: &Job, current: &Mesh3d) -> Option<Mesh3d> {
    // A geometrically flat normal on the bind mesh follows the same skin
    // weights as an authored one. Compare its predicted direction against
    // the actual new plane, then rotate the smooth detail by that delta.
    let probe = job.source.clone().with_normals(planes(&job.source)).ok()?;
    let posed = match job.bind_frame {
        Some(frame) => probe.skinned_preserving_volume(&job.weights, &job.palette, frame),
        None => probe.skinned(&job.weights, &job.palette),
    }
    .ok()?;
    let actual = planes(current);
    let authored = current.normals()?;
    let mut normals = Vec::with_capacity(actual.len());
    for ((a, b), &smooth) in posed.normals()?.iter().zip(actual).zip(authored) {
        let from = Vec3::from(*a).try_normalize();
        let to = Vec3::from(b).try_normalize();
        let result = match (from, to) {
            (Some(src), Some(dst)) if src.dot(dst) > -0.9999 => (Quat::from_rotation_arc(src, dst)
                * Vec3::from(smooth))
            .normalize_or_zero()
            .to_array(),
            _ => smooth,
        };
        normals.push(result);
    }
    current.clone().with_normals(normals).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_widgets::scene3d::{Mat4, VertexWeights};

    #[test]
    fn translation_of_one_corner_tilts_the_actual_normal() {
        let mesh = Mesh3d::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        )
        .unwrap()
        .with_normals(vec![Vec3::Z.to_array(); 3])
        .unwrap();
        let rigid = |id: u8| VertexWeights {
            ids: [id, 0, 0, 0],
            weights: [1., 0., 0., 0.],
        };
        let job = Job {
            pose_normals: true,
            bind_frame: None,
            object: 0,
            source: mesh.clone(),
            weights: vec![rigid(0), rigid(0), rigid(1)].into(),
            palette: vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::Z)],
        };
        let posed = mesh.skinned(&job.weights, &job.palette).unwrap();
        let fixed = transport(&job, &posed).unwrap();
        let n = Vec3::from(fixed.normals().unwrap()[0]);
        assert!(n.dot((Vec3::Z - Vec3::Y).normalize()) > 0.99999);
        assert_eq!(posed.positions(), fixed.positions());
        assert_eq!(posed.indices(), fixed.indices());
        assert_eq!(Vec3::from(posed.normals().unwrap()[0]), Vec3::Z);
    }
}
