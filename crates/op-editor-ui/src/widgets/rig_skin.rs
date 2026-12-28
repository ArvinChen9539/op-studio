//! Skin the prepared (welded and materialized) mesh. The bind weights are
//! reusable across clips, seeks, undo, and camera changes. Export calls the
//! same weight function on the same bind vertices.
use jian_widgets::scene3d::{Mat4, Mesh3d, Object3d};
use op_editor_core::model3d::{Bone, Model3d, Palette, Rig, Skin, VertexWeights};
use std::{cell::RefCell, collections::VecDeque, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::widgets) enum Target {
    Geometry,
    Viewport,
}

struct Cached {
    mesh: Mesh3d,
    world: Mat4,
    bones: Vec<Bone>,
    binding: Skin,
    weights: Arc<[VertexWeights]>,
    posed: Option<Posed>,
}
/// The latest deformation. A paused rig is painted again for every hover and
/// camera move; reusing its meshes also spares uploading them to the GPU.
struct Posed {
    pose_normals: bool,
    bind_frame: Option<Mat4>,
    normals: Option<usize>,
    palette: Vec<Mat4>,
    mesh: Mesh3d,
}
/// One object waiting to be deformed.
struct Job {
    pose_normals: bool,
    bind_frame: Option<Mat4>,
    object: usize,
    source: Mesh3d,
    weights: Arc<[VertexWeights]>,
    palette: Vec<Mat4>,
}
thread_local! {
    static CACHE:RefCell<VecDeque<Cached>>=const{RefCell::new(VecDeque::new())};
}
fn normals_key(mesh: &Mesh3d) -> Option<usize> {
    mesh.normals().map(|n| n.as_ptr() as usize)
}
fn weights(obj: &Object3d, skin: &Skin, rig: &Rig) -> (Arc<[VertexWeights]>, Mesh3d) {
    CACHE.with(|cell| {
        let mut q = cell.borrow_mut();
        if let Some(h) = q.iter().find(|h| {
            h.mesh.positions().as_ptr() == obj.mesh.positions().as_ptr()
                && h.world == obj.transform
                && h.binding == *skin
                && h.bones == rig.bones
        }) {
            return (h.weights.clone(), h.mesh.clone());
        }
        let values: Arc<[_]> = obj
            .mesh
            .positions()
            .iter()
            .enumerate()
            .map(|(index, v)| {
                skin.vertex_weights(rig, index, obj.transform.transform_point3((*v).into()))
            })
            .collect();
        let mut total = values.len() + q.iter().map(|h| h.weights.len()).sum::<usize>();
        while q.len() >= 256 || total > 3_800_000 {
            let Some(old) = q.pop_front() else { break };
            total -= old.weights.len();
        }
        // Validate once per binding. The viewport reuses this binding with
        // the current material and updates just the matrices on each frame.
        let mesh = obj
            .mesh
            .clone()
            .bind_skin(values.clone(), rig.bones.len())
            .unwrap_or_else(|_| obj.mesh.clone());
        q.push_back(Cached {
            mesh: mesh.clone(),
            world: obj.transform,
            weights: values.clone(),
            bones: rig.bones.clone(),
            binding: skin.clone(),
            posed: None,
        });
        (values, mesh)
    })
}
pub(super) fn apply_pose(
    spec: &Model3d,
    objects: &mut [Object3d],
    rig: &Rig,
    pose: &Palette,
    target: Target,
) {
    let mut jobs = Vec::new();
    for (index, obj) in objects.iter_mut().enumerate() {
        if let Some(skin) = &spec.parts[obj.id as usize].skin {
            if skin.rigid() {
                obj.transform = pose.matrices[skin.bone] * obj.transform;
            } else {
                let adjusted = spec.parts[obj.id as usize].pose_normals;
                jobs.extend(prepare(index, obj, skin, rig, pose, target, adjusted));
            }
        }
    }
    for (job, mesh) in deform(jobs) {
        let obj = &mut objects[job.object];
        obj.mesh = mesh.clone();
        CACHE.with(|cell| {
            if let Some(entry) = cell
                .borrow_mut()
                .iter_mut()
                .find(|h| Arc::ptr_eq(&h.weights, &job.weights))
            {
                entry.posed = Some(Posed {
                    pose_normals: job.pose_normals,
                    bind_frame: job.bind_frame,
                    normals: normals_key(&job.source),
                    palette: job.palette,
                    mesh,
                });
            }
        });
    }
}
/// Reuse the object's last deformation when the pose has not moved, otherwise
/// describe the work left to do.
fn prepare(
    object: usize,
    obj: &mut Object3d,
    skin: &Skin,
    rig: &Rig,
    pose: &Palette,
    target: Target,
    pose_normals: bool,
) -> Option<Job> {
    let (weights, binding) = weights(obj, skin, rig);
    // Blend rigid poses before applying the often nonuniform part size.
    let bind_frame = rig.preserve_volume.then_some(obj.transform);
    let palette: Vec<_> = if rig.preserve_volume {
        pose.matrices.clone()
    } else {
        let inv = obj.transform.inverse();
        pose.matrices
            .iter()
            .map(|&m| inv * m * obj.transform)
            .collect()
    };
    // The viewport shader blends matrices; preserve-volume poses use the CPU.
    if target == Target::Viewport && !rig.preserve_volume && !pose_normals {
        let mut preview = obj.mesh.clone();
        if preview.reuse_skin(&binding).is_ok() && preview.pose_skin(&palette).is_ok() {
            obj.mesh = preview;
            return None;
        }
    }
    let reused = CACHE.with(|cell| {
        let cache = cell.borrow();
        let entry = cache.iter().find(|h| Arc::ptr_eq(&h.weights, &weights))?;
        let posed = entry.posed.as_ref()?;
        (posed.pose_normals == pose_normals
            && posed.bind_frame == bind_frame
            && posed.normals == normals_key(&obj.mesh)
            && posed.palette == palette)
            .then(|| obj.mesh.in_pose_of(&posed.mesh))
    });
    if let Some(mesh) = reused {
        obj.mesh = mesh;
        return None;
    }
    Some(Job {
        pose_normals,
        bind_frame,
        object,
        source: obj.mesh.clone(),
        weights,
        palette,
    })
}
#[path = "surface_normals.rs"]
mod surface_normals;
fn skin_all(jobs: Vec<Job>) -> Vec<(Job, Mesh3d)> {
    jobs.into_iter()
        .filter_map(|job| {
            let mesh = match job.bind_frame {
                Some(frame) => {
                    job.source
                        .skinned_preserving_volume(&job.weights, &job.palette, frame)
                }
                None => job.source.skinned(&job.weights, &job.palette),
            }
            .ok()?;
            let mesh = if job.pose_normals {
                surface_normals::transport(&job, &mesh).unwrap_or(mesh)
            } else {
                mesh
            };
            Some((job, mesh))
        })
        .collect()
}
/// A character of a few hundred thousand vertices takes most of a frame on one
/// core, so share large poses between a few.
fn deform(jobs: Vec<Job>) -> Vec<(Job, Mesh3d)> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        const WORKERS: usize = 4;
        const MIN_VERTICES: usize = 20_000;
        let total: usize = jobs.iter().map(|job| job.weights.len()).sum();
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(WORKERS));
        if workers > 1 && jobs.len() > 1 && total >= MIN_VERTICES {
            return deform_shared(jobs, workers);
        }
    }
    skin_all(jobs)
}
#[cfg(not(target_arch = "wasm32"))]
fn deform_shared(mut jobs: Vec<Job>, workers: usize) -> Vec<(Job, Mesh3d)> {
    // Largest first into the emptiest share keeps the shares even.
    jobs.sort_by_key(|job| std::cmp::Reverse(job.weights.len()));
    let mut shares: Vec<(usize, Vec<Job>)> = (0..workers).map(|_| (0, Vec::new())).collect();
    for job in jobs {
        if let Some(share) = shares.iter_mut().min_by_key(|share| share.0) {
            share.0 += job.weights.len();
            share.1.push(job);
        }
    }
    let own = shares.pop().map(|share| share.1).unwrap_or_default();
    std::thread::scope(|scope| {
        let others: Vec<_> = shares
            .into_iter()
            .filter(|share| !share.1.is_empty())
            .map(|(_, jobs)| scope.spawn(move || skin_all(jobs)))
            .collect();
        let mut done = skin_all(own);
        for other in others {
            match other.join() {
                Ok(part) => done.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    })
}
#[cfg(test)]
#[path = "rig_skin_tests.rs"]
mod tests;
