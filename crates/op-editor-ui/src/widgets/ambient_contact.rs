//! A short-range, soft ambient field constructed from the actual posed
//! triangles. Triangle area, opacity and cutout coverage matter, not the
//! number of vertices or how a contiguous mesh was divided for editing.
//! No camera, image-space blur or temporal history is involved.
use super::{rig_skin::Target, Mesh3d, Model3d, Object3d, Scene3d, Vec3};
use op_editor_core::model3d::AmbientContact::{Cast, Receive};

const PAD: f32 = 6.;
const MAX_AXIS: usize = 80;
// 36 fractional bits per cell area leave 28 whole bits for overlapping
// layers. Saturation is deterministic even for pathological geometry.
const AREA_SCALE: f64 = 68_719_476_736.;

struct Volume {
    origin: Vec3,
    step: f32,
    size: [usize; 3],
    units: f64,
    area_bins: Vec<u64>,
    density: Vec<f32>,
}

impl Volume {
    fn new(low: Vec3, high: Vec3, radius: f32) -> Option<Self> {
        if !radius.is_finite() || radius <= 0. || !low.is_finite() || !high.is_finite() {
            return None;
        }
        let span = high - low;
        if !span.is_finite() || span.min_element() < 0. {
            return None;
        }
        // Bound memory even for malformed, microscopic or widely separated
        // surfaces. Position the lattice relative to the visible sources so
        // pure translations do not animate the interpolation weights.
        let step = (0.818 * radius)
            .max(span.max_element() / (MAX_AXIS as f32 - 2. * PAD - 2.))
            .max(1e-5);
        let origin = low - Vec3::splat(PAD * step);
        let size = span
            .to_array()
            .map(|length| ((length / step).ceil() as usize + 2 * PAD as usize + 2).min(MAX_AXIS));
        let count = size.iter().product();
        Some(Self {
            origin,
            step,
            size,
            units: AREA_SCALE / f64::from(step).powi(2),
            area_bins: vec![0; count],
            density: Vec::new(),
        })
    }

    #[inline]
    fn corners(&self, p: Vec3) -> Option<[(usize, f32); 8]> {
        let cell = (p - self.origin) / self.step;
        let [w, h, d] = self.size;
        if !cell.is_finite()
            || cell.min_element() < 0.
            || cell.x >= (w - 1) as f32
            || cell.y >= (h - 1) as f32
            || cell.z >= (d - 1) as f32
        {
            return None;
        }
        let start = cell.x as usize + w * (cell.y as usize + h * cell.z as usize);
        let [x, y, z] = (cell - cell.floor()).to_array();
        let plane = w * h;
        let u = 1. - x;
        let a = (1. - y) * (1. - z);
        let b = y * (1. - z);
        let c = (1. - y) * z;
        let e = y * z;
        Some([
            (start, u * a),
            (start + 1, x * a),
            (start + w, u * b),
            (start + w + 1, x * b),
            (start + plane, u * c),
            (start + plane + 1, x * c),
            (start + plane + w, u * e),
            (start + plane + w + 1, x * e),
        ])
    }

    fn add(&mut self, p: Vec3, area: f32) {
        if !area.is_finite() || area <= 0. {
            return;
        }
        if let Some(points) = self.corners(p) {
            for (index, w) in points {
                // A partition may submit the same triangles in a different
                // order. Accumulate area in fixed point before filtering.
                let units = f64::from(area) * self.units * f64::from(w);
                self.area_bins[index] = self.area_bins[index].saturating_add(units.round() as u64);
            }
        }
    }

    fn blur(&mut self, radius: f32) {
        let [w, h, d] = self.size;
        let mut kernel = [0.; 9];
        for (j, v) in kernel.iter_mut().enumerate() {
            let z = (j as f32 - 4.) * 0.891;
            *v = (-0.5 * z * z).exp();
        }
        let norm: f32 = kernel.iter().sum();
        // Gaussian surface density on the 3D lattice integrates a unit
        // opaque plane to approximately one at its centre. Do not amplify
        // the response if the safety limit forced a coarser grid.
        // Normalize to cell area before returning to floats. Release the
        // integral grid before allocating the convolution scratch buffer.
        self.density = std::mem::take(&mut self.area_bins)
            .into_iter()
            .map(|s| (s as f64 / AREA_SCALE) as f32)
            .collect();
        let gain = 2.506_628 * (radius / self.step);
        let mut tmp = vec![0.; self.density.len()];
        for (axis, pitch) in [1, w, w * h].into_iter().enumerate() {
            tmp.fill(0.);
            let length = self.size[axis];
            // Convolve contiguous slices; never let a scanline wrap.
            for index in (0..self.density.len()).step_by(length * pitch) {
                for (tap, weight) in kernel.iter().enumerate() {
                    let offset = tap as isize - 4;
                    let n = (length - offset.unsigned_abs()) * pitch;
                    let a = index + (-offset).max(0) as usize * pitch;
                    let b = index + offset.max(0) as usize * pitch;
                    let scale = *weight / norm;
                    let dst = &mut tmp[a..a + n];
                    let src = &self.density[b..b + n];
                    for (out, signal) in dst.iter_mut().zip(src) {
                        *out += scale * signal;
                    }
                }
            }
            std::mem::swap(&mut self.density, &mut tmp);
        }
        for x in &mut self.density {
            *x = (*x * gain).clamp(0., 1e6);
        }
        debug_assert_eq!(self.density.len(), w * h * d);
    }

    fn sample(&self, p: Vec3) -> f32 {
        let Some(points) = self.corners(p) else {
            return 0.;
        };
        let mass: f32 = points.into_iter().map(|(i, k)| k * self.density[i]).sum();
        mass / (1. + mass)
    }
}

fn points(obj: &Object3d) -> Option<Vec<Vec3>> {
    let posed;
    let mesh = if let Some((joints, palette)) = obj.mesh.joints() {
        posed = obj.mesh.skinned(joints, palette).ok()?;
        &posed
    } else {
        &obj.mesh
    };
    Some(
        mesh.positions()
            .iter()
            .map(|v| obj.transform.transform_point3((*v).into()))
            .collect(),
    )
}

fn cover(mesh: &Mesh3d, indices: [usize; 3]) -> f32 {
    let Some(tex) = mesh.texture().filter(|v| v.cutoff > 0.) else {
        return 1.;
    };
    let Some(uv) = mesh.uvs() else { return 1. };
    let sz = tex.size();
    if sz.contains(&0) {
        return 0.;
    }
    let [a, b, c] = indices;
    let pixels = tex.pixels();
    let coord = |d: usize| {
        let x = (uv[a][d] + uv[b][d] + uv[c][d]) / 3.;
        let z = match tex.wrap[d] {
            jian_widgets::scene3d::Wrap3d::Repeat => x.rem_euclid(1.),
            jian_widgets::scene3d::Wrap3d::Mirror => 1. - (x.rem_euclid(2.) - 1.).abs(),
            jian_widgets::scene3d::Wrap3d::Clamp => x.clamp(0., 1.),
        };
        ((z * sz[d] as f32) as usize).min(sz[d] as usize - 1)
    };
    let index = 4 * (coord(1) * sz[0] as usize + coord(0)) + 3;
    let alpha = f32::from(pixels[index]) / 255.;
    if mesh.opacity() < 1. {
        alpha
    } else if alpha < tex.cutoff {
        0.
    } else {
        1.
    }
}

fn deposit(grid: &mut Volume, mesh: &Mesh3d, pos: &[Vec3], density: f32) {
    let alpha = density * mesh.opacity();
    for tri in mesh.indices().chunks_exact(3) {
        let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let [a, b, c] = ids.map(|i| pos[i]);
        let area = 0.5 * (b - a).cross(c - a).length() * alpha * cover(mesh, ids);
        // A large planar face should not collapse into one very dark point.
        if area > grid.step * grid.step * 0.5 {
            let mid = (a + b + c) / 3.;
            for v in [a, b, c] {
                grid.add(mid.lerp(v, 0.5), area / 3.);
            }
        } else {
            grid.add((a + b + c) / 3., area);
        }
    }
}

/// The allocation shortcut must be bit-exact. A per-object epsilon would
/// drop the dim tail of a contact field on a separately edited face piece,
/// but retain the same values when that piece belongs to a larger mesh.
fn visibility(base: f32, loss: f32, changed: &mut bool) -> f32 {
    let value = (base * (1. - loss)).clamp(0., 1.);
    *changed |= value.to_bits() != base.to_bits();
    value
}

pub(super) fn apply(spec: &Model3d, stage: &mut Scene3d, target: Target) {
    let Some(radius) = spec.ambient_radius else {
        return;
    };
    if spec.clay || !spec.softbox || target != Target::Viewport {
        return;
    }
    let sources = stage
        .objects
        .iter()
        .enumerate()
        .filter_map(|(id, o)| {
            let part = spec.parts.get(o.id as usize)?;
            if part.hidden || o.mesh.opacity() <= 0. {
                return None;
            }
            if let Some(Cast(density)) = part.ambient_contact {
                if density > 0. {
                    return Some((id, density, points(o)?));
                }
            }
            None
        })
        .collect::<Vec<_>>();
    if sources.is_empty() {
        return;
    }
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = -lo;
    for (_, _, pos) in &sources {
        for &v in pos {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    let Some(mut grid) = Volume::new(lo, hi, radius) else {
        return;
    };
    for (id, density, pos) in sources {
        deposit(&mut grid, &stage.objects[id].mesh, &pos, density);
    }
    grid.blur(radius);
    for obj in &mut stage.objects {
        let Some(Receive(strength)) = spec.parts[obj.id as usize].ambient_contact else {
            continue;
        };
        if strength <= 0. {
            continue;
        }
        let Some(pos) = points(obj) else {
            continue;
        };
        let ambient = obj.mesh.occlusion();
        let mut changed = false;
        let values = pos
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let base = ambient.map_or(1., |a| a[i]);
                let loss = strength * grid.sample(p);
                visibility(base, loss, &mut changed)
            })
            .collect();
        if changed {
            if let Ok(shaded) = obj.mesh.clone().with_occlusion(values) {
                obj.mesh = shaded;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{render_scene, scene};
    use super::*;

    #[test]
    fn model3d_local_contact_does_not_skip_dim_parts() {
        let mut isolated = false;
        let mut whole = true;
        let expected = visibility(0.91, 2e-7, &mut whole);
        let actual = visibility(0.91, 2e-7, &mut isolated);
        assert!(isolated && whole);
        assert_eq!(actual, expected);
        assert!(actual < 0.91);
        let mut none = false;
        assert_eq!(visibility(0.8, 0., &mut none), 0.8);
        assert_eq!(visibility(0., 0.5, &mut none), 0.);
        assert!(!none);
    }

    #[test]
    fn model3d_local_density_is_finite_and_budgeted() {
        let mut vol = Volume::new(Vec3::ZERO, Vec3::splat(8.), 1.).unwrap();
        vol.add(Vec3::splat(4.), 1.);
        vol.blur(1.);
        let hit = vol.sample(Vec3::splat(4.));
        assert!(hit > 0. && hit < 1.);
        assert!(vol.sample(Vec3::splat(5.)) < hit);
        assert_eq!(vol.sample(Vec3::splat(500.)), 0.);
        assert_eq!(vol.sample(Vec3::splat(f32::NAN)), 0.);
        let wide = Volume::new(Vec3::splat(-5e4), Vec3::splat(5e4), 0.0001).unwrap();
        assert!(wide.area_bins.len() <= MAX_AXIS.pow(3));
    }

    #[test]
    fn model3d_local_density_respects_cutouts_and_triangle_partition() {
        use jian_widgets::scene3d::Texture3d;
        let verts = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]];
        let points: Vec<Vec3> = verts.iter().copied().map(Vec3::from).collect();
        let make = |indices| Mesh3d::new(verts.clone(), indices).unwrap();
        let whole = make(vec![0, 1, 2, 2, 1, 3]);
        let grid = || Volume::new(Vec3::ZERO, Vec3::ONE, 1.).unwrap();
        let mut a = grid();
        let mut b = grid();
        deposit(&mut a, &whole, &points, 1.);
        deposit(&mut b, &make(vec![0, 1, 2]), &points, 1.);
        deposit(&mut b, &make(vec![2, 1, 3]), &points, 1.);
        assert_eq!(a.area_bins, b.area_bins);
        assert!((a.area_bins.iter().sum::<u64>() as f64 / a.units - 1.).abs() < 1e-5);
        let mut tex = Texture3d::from_rgba8(1, 1, vec![255, 255, 255, 0]).unwrap();
        tex.cutoff = 0.33;
        let cut = whole
            .with_uvs(vec![[0.5, 0.5]; 4])
            .unwrap()
            .with_texture(tex)
            .unwrap();
        let mut empty = grid();
        deposit(&mut empty, &cut, &points, 1.);
        assert_eq!(empty.area_bins.iter().sum::<u64>(), 0);
    }

    #[test]
    fn model3d_local_density_is_invariant_to_strand_order_and_units() {
        for step in [0.001f32, 1., 1000.] {
            let init = || Volume::new(Vec3::ZERO, Vec3::splat(3. * step), step).unwrap();
            let mut forward = init();
            let mut reverse = init();
            let p = Vec3::new(0.61, 1.21, 0.336) * step;
            let big = 0.266 * step * step;
            forward.add(p, big);
            for i in 0..4096 {
                let small = big * 5e-9 * (1. + (i % 4) as f32);
                forward.add(p, small);
                reverse.add(p, small);
            }
            let fine = reverse.area_bins.iter().sum::<u64>();
            assert!(fine > 0);
            reverse.add(p, big);
            assert_eq!(forward.area_bins, reverse.area_bins);
            forward.blur(step);
            reverse.blur(step);
            assert_eq!(forward.density, reverse.density);
            assert!(forward.sample(p) > 0.);
        }
    }

    #[test]
    fn model3d_local_contact_follows_sources_and_respects_export() {
        use op_editor_core::model3d::{Part, Solid};
        let mut s = Model3d {
            softbox: true,
            clay: false,
            spin: false,
            ambient_radius: Some(1.5),
            ..Default::default()
        };
        s.parts[0].ambient_contact = Some(Receive(0.4));
        s.parts[0].size = [2.; 3];
        s.parts[0].at = [0.; 3];
        let mut p = Part::new("shade".into(), Solid::Box);
        p.ambient_contact = Some(Cast(1.));
        p.size = [2.; 3];
        p.at = [0., 0., 1.];
        s.parts.push(p);
        let colors = |stage: Scene3d| stage.objects[0].mesh.occlusion().map(|v| v.to_vec());
        let control = colors(scene(&s, 1., 0.));
        let local = colors(render_scene(&s, 1., 0.)).unwrap();
        assert!(local.iter().all(|v| *v >= 0. && *v <= 1.));
        assert!(local.iter().any(|v| *v < 0.999));
        s.parts[1].at[2] = 90.;
        assert_eq!(colors(render_scene(&s, 1., 0.)), control);
        s.parts[1].at[2] = 1.;
        s.parts[1].hidden = true;
        assert_eq!(colors(render_scene(&s, 1., 0.)), control);
        s.parts[1].hidden = false;
        s.ambient_radius = None;
        assert_eq!(colors(render_scene(&s, 1., 0.)), control);
    }
}
