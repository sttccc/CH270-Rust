//! Shared bake, coordinates and BRDF with scene.hlsl. Software mode shades
//! flat triangles once and interpolates the normals' colours on curved faces.
use super::{Projection, V};
use ch270::chassis::{FRONT_GLASS, Finish};

pub(super) const SIZE: usize = 48;
pub(super) const PROBE: &[u8; SIZE * SIZE * 6 * 4] =
    include_bytes!(concat!(env!("OUT_DIR"), "/studio.rgba"));

fn environment(V(x, y, z): V, layer: u8) -> [f32; 3] {
    let k = (x.abs() + y.abs() + z.abs()).max(1e-6).recip();
    let oct = |a: f32, b: f32| {
        let p = if z >= 0. {
            a * k
        } else {
            (1. - b.abs() * k) * if a < 0. { -1. } else { 1. }
        };
        (p * 0.5 + 0.5).clamp(0., 1.) * (SIZE - 1) as f32
    };
    let (u, v) = (oct(x, y), oct(y, x));
    let (i, j) = ((u as usize).min(SIZE - 2), (v as usize).min(SIZE - 2));
    let (s, t) = (u - i as f32, v - j as f32);
    let base = ((layer as usize * SIZE + j) * SIZE + i) * 4;
    let texels = &PROBE[base..base + 4 * SIZE + 8];
    std::array::from_fn(|ch| {
        let row = |n: usize| {
            let left = f32::from(texels[n + ch]);
            left + (f32::from(texels[n + ch + 4]) - left) * s
        };
        let a = row(0);
        (a + (row(SIZE * 4) - a) * t) * (6. / 255.)
    })
}

impl Projection {
    pub(super) fn opacity(&self, color: u32, finish: Finish) -> u32 {
        if color == FRONT_GLASS {
            (finish.base >> 24) + (63. * (1. - self.eye.2.abs()).powi(5)) as u32
        } else {
            finish.base >> 24
        }
    }
    pub(super) fn illuminate(&self, f: Finish, n: V, view: V, p: V) -> u32 {
        let metal = f32::from(f.metal) / 255.;
        let ndv = n.dot(view).clamp(0., 1.);
        let irradiance = environment(n, 5);
        let reflected = n * (2. * ndv) - view;
        let reflect = environment(reflected, f.layer);
        let ray = reflected + p * (1. / 750.);
        let strip = |axis: V, center: f32, width: f32| {
            let t = ((ray.dot(axis) - center).abs() / width).min(1.);
            1. - t * t * (3. - 2. * t)
        };
        let strips = 0.18 * strip(V(0.75, 0.15, 0.64), 0.56, 0.17)
            + 0.13 * strip(V(-0.27, 0.92, 0.28), 0.19, 0.09);
        let fill = 0.17
            + 0.44 * n.dot(V(-0.4, 0.75, 0.52)).max(0.)
            + self.isolation() * ndv * ndv * (0.22 - 0.12 * n.2);
        let rough = f.roughness();
        let grazing = (1. - ndv).powi(5);
        let spec_strength = (1. - 0.46 * rough) * (0.44 + 0.56 * metal);
        let sheen = if f.metal > 0 {
            let t = (p.0 + 0.31 * p.1 + 0.32 * p.2) * 0.006 + self.eye.0 * 0.46;
            let key = (1. - (t + 0.52).abs() * 1.5).max(0.).powi(2);
            let edge = (1. - (t - 0.63).abs() * 5.).max(0.).powi(2);
            (0.22 * key + 0.13 * edge) * metal * (1. - 0.16 * f32::from(f.layer))
        } else {
            0.
        };
        let channel = |i: usize, shift: u32, white: f32| {
            let albedo = (((f.base >> shift) & 255) as f32 / 255.).powi(2);
            let f0 = 0.04 + (albedo - 0.04) * metal;
            let spec = f0 + (1. - rough - f0).max(0.) * grazing;
            let lit = albedo * (irradiance[i] * 0.78 + fill) * (1. - spec) * (1. - metal)
                + spec * reflect[i] * spec_strength;
            let high = (lit - 0.78).max(0.);
            let mapped = (lit.min(0.78) + high * 0.22 / (0.22 + high)).sqrt();
            let c = mapped + (white - mapped) * sheen;
            let highlight = strips * (0.4 + 0.6 * ((c - 0.52) * 2.5).clamp(0., 1.) + 0.9 * metal)
                + 0.25 * (1. - ndv).powi(3);
            ((c + (white - c * 0.80) * highlight).min(1.) * 255.).round() as u32
        };
        channel(0, 16, 0.96) << 16 | channel(1, 8, 0.99) << 8 | channel(2, 0, 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_has_finite_distinct_lobes_and_matching_pole_corners() {
        for layer in 0..6 {
            let mut back = None;
            for x in [-0.0, 0.0, 0.000001, -0.000001] {
                let b = environment(V(x, x, -1.), layer);
                let reference = back.get_or_insert(b);
                for i in 0..3 {
                    assert!((b[i] - reference[i]).abs() < 0.001);
                    assert!(b[i] > 0. && b[i] <= 6.);
                }
            }
        }
        let key = V(-0.45, 0.58, 0.61).unit();
        assert!(environment(key, 0)[0] > environment(key, 4)[0] + 1.);
    }
}
