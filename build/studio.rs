//! Bake an original HDR studio probe into five reflection maps and one
//! diffuse irradiance map. No network, HDR files or runtime convolution.
use std::f32::consts::TAU;

const SIZE: usize = 48;
const SAMPLES: usize = 192;
#[derive(Clone, Copy)]
struct Dir(f32, f32, f32);
impl Dir {
    fn cross(self, b: Self) -> Self {
        let Self(x, y, z) = self;
        Self(y * b.2 - z * b.1, z * b.0 - x * b.2, x * b.1 - y * b.0)
    }
    fn unit(self) -> Self {
        let Self(x, y, z) = self;
        let s = (x * x + y * y + z * z).sqrt().recip();
        Self(x * s, y * s, z * s)
    }
    fn from_oct(x: usize, y: usize) -> Self {
        let decode = |i| i as f32 * 2. / (SIZE - 1) as f32 - 1.;
        let (x, y) = (decode(x), decode(y));
        let z = 1. - x.abs() - y.abs();
        if z >= 0. {
            Self(x, y, z).unit()
        } else {
            Self((1. - y.abs()) * x.signum(), (1. - x.abs()) * y.signum(), z).unit()
        }
    }
}

// Large softbox above the glass, a cool strip behind the right shoulder
// and a narrow reflector on the left. Dark flags separate the reflections.
fn studio(Dir(x, y, z): Dir) -> [f32; 3] {
    let soft = |v: f32, width: f32| ((width - v.abs()) * 14. + 0.5).clamp(0., 1.);
    let key = soft(0.80 * x + 0.60 * z, 0.51)
        * soft(0.56 * x + y - 0.56 * z, 0.53)
        * ((z - x + y) * 3.).clamp(0., 1.);
    let strip = soft(0.53 * x + z, 0.17) * soft(y - 0.12, 0.64) * (x * 4.).clamp(0., 1.);
    let edge = soft(x + 0.86, 0.10) * soft(y, 0.55) * (z * 6.).clamp(0., 1.);
    let light = 0.39 + 0.19 * y + 0.22 * y * y - 0.19 * soft(y + 0.26, 0.12);
    [
        light + key * 4.2 + strip * 2.65 + edge * 1.84,
        light * 1.035 + key * 4.05 + strip * 3.17 + edge * 1.96,
        light * 1.08 + key * 3.88 + strip * 3.74 + edge * 2.1,
    ]
}

// Integrate about the reflection direction, with V=N. GGX half-vector
// sampling for rough specular layers, cosine sampling for diffuse.
fn kernel(layer: usize) -> Vec<Dir> {
    let alpha = (0.18 + 0.16 * layer as f32).powi(2);
    (0..SAMPLES as u32)
        .filter_map(|i| {
            let u = (i as f32 + 0.5) / SAMPLES as f32;
            let (s, c) = (TAU * (i.reverse_bits() as f32 / 4294967296.)).sin_cos();
            let z = if layer == 5 {
                (1. - u).sqrt()
            } else {
                2. * (1. - u) / (1. + (alpha * alpha - 1.) * u) - 1.
            };
            if z <= 0. {
                return None;
            }
            let r = (1. - z * z).sqrt();
            Some(Dir(c * r, s * r, z))
        })
        .collect()
}

pub fn bake() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(SIZE * SIZE * 6 * 4);
    for layer in 0..6 {
        let samples = kernel(layer);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let n = Dir::from_oct(x, y);
                let up = if n.1.abs() < 0.99 {
                    Dir(0., 1., 0.)
                } else {
                    Dir(1., 0., 0.)
                };
                let t = up.cross(n).unit();
                let b = n.cross(t);
                let mut rgb = [0.; 3];
                let mut weight = 0.;
                for &Dir(i, j, k) in &samples {
                    let dir = Dir(
                        t.0 * i + b.0 * j + n.0 * k,
                        t.1 * i + b.1 * j + n.1 * k,
                        t.2 * i + b.2 * j + n.2 * k,
                    );
                    let w = if layer == 5 { 1. } else { k };
                    let c = studio(dir);
                    for ch in 0..3 {
                        rgb[ch] += c[ch] * w;
                    }
                    weight += w;
                }
                // Linear radiance in [0, 6], one immutable RGBA8 texture.
                for value in rgb {
                    bytes.push((value / weight * (255. / 6.)).round() as u8);
                }
                bytes.push(255);
            }
        }
    }
    bytes
}
