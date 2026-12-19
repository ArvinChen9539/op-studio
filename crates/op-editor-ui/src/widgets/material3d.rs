//! Periodic procedural maps shared by the real-time renderer and GLB writer.
//! Detail stays in object space. Material edits do not rebuild the base surface.
use jian_widgets::scene3d::{Finish3d, Mesh3d, Texture3d, Vec3};
use op_editor_core::model3d::{Finish, Part};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::OnceLock,
};

const N: usize = 256;
fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x8da6b343) ^ (y as u32).wrapping_mul(0xd8163841);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    ((n ^ (n >> 16)) as f32) / (u32::MAX as f32) - 0.5
}
fn noise(x: f32, y: f32, n: i32, m: i32) -> f32 {
    let (x, y) = (x * n as f32, y * m as f32);
    let ease = |t: f32| t * t * (3. - 2. * t);
    let (dx, dy) = (ease(x - x.floor()), ease(y - y.floor()));
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let row = |j: i32| {
        hash(i.rem_euclid(n), j.rem_euclid(m)) * (1. - dx)
            + hash((i + 1).rem_euclid(n), j.rem_euclid(m)) * dx
    };
    row(j) * (1. - dy) + row(j + 1) * dy
}
fn pattern(f: Finish, x: f32, y: f32) -> (f32, f32) {
    let n = |a, b| noise(x, y, a, b);
    let stones = n(5, 5) * 0.32 + n(11, 11) * 0.29 + n(28, 28) * 0.26 + n(74, 74) * 0.21;
    let grit = n(167, 167);
    let pores = (grit - 0.29).max(0.);
    match f {
        Finish::Stone => {
            let vein = (n(6, 6) + 0.43 * n(12, 12) + 0.12 * n(55, 55)).abs();
            let crack = (1. - vein * 36.).max(0.) * 0.37;
            let h = stones * 0.72 + grit * 0.36 - pores * 1.75 - crack;
            (0.82 + 0.58 * h, h)
        }
        Finish::Gold => {
            let h = 0.27 * stones + n(9, 165) * 0.15 + grit * 0.08;
            let tarnish = (n(7, 7) + n(37, 37) * 0.48 - 0.23).max(0.);
            (0.96 + h * 0.64 - tarnish * 0.52, h - tarnish * 0.5)
        }
        Finish::Iron => {
            let pits = (stones + grit * 0.3 - 0.17).max(0.);
            (
                0.82 + 0.45 * stones + 0.1 * grit - pits,
                0.42 * stones + grit * 0.19 - pits,
            )
        }
        Finish::Timber => {
            let u = x + 0.09 * n(3, 2) + 0.021 * n(7, 3);
            let grain = (u * std::f32::consts::TAU * 17.).sin();
            let h = 0.35 * noise(u, y, 110, 4) + 0.16 * grain + 0.17 * grit + 0.32 * n(19, 4);
            (0.85 + h * 0.55, h)
        }
        Finish::Glaze => (
            0.91 + stones * 0.4 + grit * 0.05,
            stones * 0.35 + grit * 0.035,
        ),
        Finish::Snow => (
            0.977 + grit * 0.068 + stones * 0.092,
            stones * 0.4 + grit * 0.27,
        ),
        Finish::Silk => {
            let weave =
                (x * std::f32::consts::TAU * 91.).sin() * (y * std::f32::consts::TAU * 91.).sin();
            (
                0.93 + weave * 0.062 + stones * 0.2,
                weave * 0.14 + stones * 0.22,
            )
        }
        Finish::Plain => (1., 0.),
    }
}
fn maps(f: Finish) -> (Texture3d, Texture3d) {
    static MAPS: [OnceLock<(Texture3d, Texture3d)>; 8] = [const { OnceLock::new() }; 8];
    MAPS[f as usize]
        .get_or_init(|| {
            let mut rgb = Vec::with_capacity(N * N * 4);
            let mut height = Vec::with_capacity(N * N);
            let byte = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
            for j in 0..N {
                for i in 0..N {
                    let (value, h) = pattern(f, i as f32 / N as f32, j as f32 / N as f32);
                    let v = byte(value);
                    rgb.extend([v, v, v, 255]);
                    height.push(h);
                }
            }
            let mut detail = Vec::with_capacity(N * N * 4);
            let h = |i: usize, j: usize| height[(j % N) * N + i % N];
            for j in 0..N {
                for i in 0..N {
                    let dir = Vec3::new(
                        h(i + N - 1, j) - h(i + 1, j),
                        h(i, j + N - 1) - h(i, j + 1),
                        0.85,
                    )
                    .normalize();
                    detail.extend((dir * 0.5 + Vec3::splat(0.5)).to_array().map(byte));
                    detail.push(255);
                }
            }
            (
                Texture3d::from_rgba8(N as u32, N as u32, rgb).unwrap(),
                Texture3d::from_rgba8(N as u32, N as u32, detail).unwrap(),
            )
        })
        .clone()
}

// A hard crease remains sharp. Position buckets join duplicate corners from
// adjacent faces without welding the independent parts of the stage.
fn smooth_normals(mesh: &Mesh3d, size: Vec3, degrees: f32) -> Vec<[f32; 3]> {
    let keys = mesh
        .positions()
        .iter()
        .map(|&p| p.map(|v| (v * 100000.).round() as i32))
        .collect::<Vec<_>>();
    let mut buckets = HashMap::<[i32; 3], Vec<Vec3>>::new();
    let normals = mesh.normals().unwrap();
    for (&k, &n) in keys.iter().zip(normals) {
        let n = (Vec3::from(n) / size).normalize_or_zero();
        let bucket = buckets.entry(k).or_default();
        if bucket.len() < 48 && !bucket.iter().any(|a| a.dot(n) > 0.99998) {
            bucket.push(n);
        }
    }
    let threshold = degrees.to_radians().cos();
    keys.iter()
        .zip(normals)
        .map(|(k, &n)| {
            let world = (Vec3::from(n) / size).normalize_or_zero();
            let sum: Vec3 = buckets[k]
                .iter()
                .copied()
                .filter(|v| world.dot(*v) >= threshold)
                .sum();
            (sum * size).try_normalize().unwrap_or(n.into()).to_array()
        })
        .collect()
}

fn project_uv(mesh: &Mesh3d, size: Vec3, repeat: f32) -> Vec<[f32; 2]> {
    let mut uv = vec![[0.; 2]; mesh.positions().len()];
    for tri in mesh.indices().chunks_exact(3) {
        let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let pts = ids.map(|i| Vec3::from(mesh.positions()[i]) * size / repeat);
        let normal = (pts[1] - pts[0]).cross(pts[2] - pts[0]).abs();
        for (i, v) in ids.into_iter().zip(pts) {
            uv[i] = if normal.y > normal.x.max(normal.z) {
                [v.x, v.z]
            } else if normal.x > normal.z {
                [v.z, -v.y]
            } else {
                [v.x, -v.y]
            };
        }
    }
    uv
}

// Deduplicate corners *after* box projection and crease splitting. Normals,
// per-face UV seams and visibility discontinuities remain independent.
fn weld(source: &Mesh3d) -> Mesh3d {
    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut tex = Vec::new();
    let mut light = Vec::new();
    let mut indices = Vec::with_capacity(source.indices().len());
    let mut ids = HashMap::new();
    let mut normal_bins = Vec::new();
    let mut light_sum = Vec::new();
    for &old in source.indices() {
        let i = old as usize;
        let pos = source.positions()[i];
        let n = Vec3::from(source.normals().unwrap()[i]);
        let uv = source.uvs().map(|u| u[i]).unwrap_or_default();
        let ao = source.occlusion().map_or(1., |a| a[i]);
        let key = (
            pos.map(f32::to_bits),
            n.to_array().map(|x| (x * 10000.).round() as i32),
            uv.map(f32::to_bits),
            (ao * 12.).round() as u8,
        );
        let idx = *ids.entry(key).or_insert_with(|| {
            let next = vertices.len();
            vertices.push(pos);
            tex.push(uv);
            normal_bins.push(Vec3::ZERO);
            light_sum.push((0., 0.));
            next
        });
        normal_bins[idx] += n;
        light_sum[idx].0 += ao;
        light_sum[idx].1 += 1.;
        indices.push(idx as u32);
    }
    for (v, (total, count)) in normal_bins.into_iter().zip(light_sum) {
        normals.push(v.normalize_or_zero().to_array());
        light.push((total / count).clamp(0., 1.));
    }
    let mut m = Mesh3d::new(vertices, indices)
        .unwrap()
        .with_normals(normals)
        .unwrap();
    if source.uvs().is_some() {
        m = m.with_uvs(tex).unwrap();
    }
    if source.occlusion().is_some() {
        m = m.with_occlusion(light).unwrap();
    }
    m
}

#[derive(PartialEq)]
struct Key {
    source: usize,
    size: [f32; 3],
    tile: f32,
    smooth: f32,
    textured: bool,
}
struct Cached {
    key: Key,
    source: Mesh3d,
    result: Mesh3d,
}
thread_local! {static CACHE:RefCell<VecDeque<Cached>>=const{RefCell::new(VecDeque::new())};}
fn prepared(p: &Part, base: Mesh3d) -> Mesh3d {
    let textured = p.finish != Finish::Plain;
    if !textured && p.smooth == 0. {
        return base;
    }
    let key = Key {
        source: base.positions().as_ptr() as usize,
        size: p.size,
        tile: p.tile_size,
        smooth: p.smooth,
        textured,
    };
    CACHE.with(|cache| {
        let mut queue = cache.borrow_mut();
        if let Some(hit) = queue.iter().find(|r| r.key == key) {
            return hit.result.clone();
        }
        let mut mesh = base.clone();
        if textured {
            let uv = project_uv(&mesh, p.size.into(), p.tile_size);
            mesh = mesh.with_uvs(uv).unwrap();
        }
        if p.smooth > 0. && p.surface.is_some() {
            let normals = smooth_normals(&mesh, p.size.into(), p.smooth);
            mesh = mesh.with_normals(normals).unwrap();
        }
        mesh = weld(&mesh);
        let mut total = base.positions().len()
            + queue
                .iter()
                .map(|r| r.source.positions().len())
                .sum::<usize>();
        while total > 4_000_000 || queue.len() >= 300 {
            if let Some(old) = queue.pop_front() {
                total -= old.source.positions().len();
            } else {
                break;
            }
        }
        queue.push_back(Cached {
            key,
            source: base,
            result: mesh.clone(),
        });
        mesh
    })
}
pub(super) fn material_mesh(p: &Part) -> Mesh3d {
    let base = p
        .surface
        .as_ref()
        .map_or_else(|| super::model3d::mesh(p.kind), |s| s.mesh.clone());
    let mut mesh = prepared(p, base);
    let normal_map = if p.finish == Finish::Plain {
        None
    } else {
        let (albedo, normal) = maps(p.finish);
        mesh = mesh.with_texture(albedo).unwrap();
        Some(normal)
    };
    mesh.with_finish(Finish3d {
        metallic: p.metallic,
        roughness: p.roughness,
        emission: p.emission,
        normal_scale: p.bump,
        normal_map,
    })
    .unwrap()
}
