//! Tileable, softly warped value noise for all fan apertures. Build once on
//! first use and sample with two different drift speeds, without frame state.
use super::ease;
use std::sync::OnceLock;

const SIZE: usize = 256;
const MASK: usize = SIZE - 1;

pub(super) struct Mist(Vec<f32>);

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Mist {
    pub fn shared() -> &'static Self {
        static TILE: OnceLock<Mist> = OnceLock::new();
        TILE.get_or_init(Self::new)
    }

    fn new() -> Self {
        let mut seed = 572128u32;
        let mut field = Self(vec![0.; SIZE * SIZE]);
        let mut weight = 0.85;
        for step in [64usize, 32, 16, 8, 4, 2] {
            let edge = SIZE / step;
            let grid: Vec<_> = (0..edge * edge)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed as f32 / 2147483648. - 1.
                })
                .collect();
            let at = |x: usize, y: usize| grid[(y % edge) * edge + x % edge];
            for y in 0..SIZE {
                let j = y / step;
                let v = ease((y % step) as f32 / step as f32);
                for x in 0..SIZE {
                    let i = x / step;
                    let u = ease((x % step) as f32 / step as f32);
                    let a = lerp(at(i, j), at(i + 1, j), u);
                    let b = lerp(at(i, j + 1), at(i + 1, j + 1), u);
                    field.0[y * SIZE + x] += weight * lerp(a, b, v);
                }
            }
            weight *= 0.58;
        }
        // Domain warping breaks up the square grid into curled wisps.
        let mut tile = Vec::with_capacity(SIZE * SIZE);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let (x, y) = (x as f32, y as f32);
                let a = field.sample(x, y);
                let b = field.sample(x + 93. + 18. * a, y + 45. + 13. * a);
                tile.push(field.sample(x + 16. * b, y + 21. * a) * 0.78 + b * 0.42);
            }
        }
        Self(tile)
    }

    #[inline]
    fn sample(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x + 2048., y + 2048.);
        let (i, j) = (x as usize, y as usize);
        let p = |x: usize, y: usize| self.0[(y & MASK) * SIZE + (x & MASK)];
        lerp(
            lerp(p(i, j), p(i + 1, j), x.fract()),
            lerp(p(i, j + 1), p(i + 1, j + 1), x.fract()),
            y.fract(),
        )
    }

    // Eight clock turns translate the layers by four and six tiles.
    #[inline]
    pub fn density(&self, along: f32, across: f32, time: f32, offset: f32) -> f32 {
        let a = self.sample(along - time, across);
        let b = self.sample(1.75 * along - 1.5 * time + 18. * a, 2. * across + 15. * a);
        // A diffuse cloud with a narrower, wandering core. Break up both
        // sides with the advected texture so the fade has no fixed rim.
        let q = offset - 0.55 * a - 0.34 * b;
        let cloud = (0.43 + 0.68 * a + 0.51 * b).clamp(0., 1.2);
        let wisp = (1. - 6. * q * q).max(0.).powi(2);
        (cloud * (1. - 0.68 * q * q).max(0.) + 0.34 * wisp).min(1.25)
    }
}
