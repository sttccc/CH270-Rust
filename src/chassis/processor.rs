//! Ryzen 9 9950X visual reference, in millimetres. The dies are drawn in
//! conventional package orientation, then rotated with the I/O-down board.
//! Geometry within each die is illustrative. Its tint has ONE sensor input.
use super::{Mesh, Part, V, X, Y, Z, Zone, board};

const GREEN: u32 = 0x175047;
const GOLD: u32 = 0xd4ac63;
const DARK: u32 = 0x132934;
const SILVER: u32 = 0xb6c7ce;
const IOD: V = V(0., 4.0, 1.66);
const CCD: [V; 2] = [V(-6.25, -5.15, 1.66), V(6.25, -5.15, 1.66)];
pub const CENTER: V = V(board::SOCKET.0, board::SOCKET.1, board::SOCKET.2 + 7.8);

fn installed(v: V) -> V {
    V(-v.1, v.0, v.2)
}

pub fn contacts() -> [V; 4] {
    [V(-12., 11., 0.81), IOD + X * 2.7, CCD[0], CCD[1]].map(|p| CENTER + installed(p))
}

impl Mesh {
    pub(super) fn processor(&mut self) {
        let start = self.faces.len();
        self.part = Part::CpuPackage;
        self.substrate();
        self.io_die();
        for (p, zone) in CCD.into_iter().zip([Zone::Ccd1, Zone::Ccd2]) {
            self.compute_die(p, zone);
        }
        self.part = Part::CpuLid;
        self.spreader();
        for f in &mut self.faces[start..] {
            f.vertices = f.vertices.map(|v| CENTER + installed(v));
            f.normal = installed(f.normal);
        }
    }

    fn substrate(&mut self) {
        self.shell(0x112e2f, V::default(), V(40., 40., 1.54), 0.72);
        self.shell(GREEN, Z * 0.772, V(39.8, 39.8, 0.076), 0.75);
        self.shell(0x214b45, Z * -0.78, V(39.8, 39.8, 0.04), 0.75);
        for (u, v) in [(X, Y), (Y, X)] {
            for sign in [-1., 1.] {
                let side = u * sign;
                self.plane(0x62927a, side * 19.38 + Z * 0.82, side * 0.065, v * 18.9);
                self.plane(0x386e5a, side * 14.42 + Z * 0.82, side * 0.07, v * 14.5);
                for i in -6..=6 {
                    let x = i as f32 * 1.95;
                    let a = side * 14.5 + v * x + Z * 0.823;
                    self.plane(0x417963, a + side * 1.29, side * 1.29, v * 0.064);
                }
                // Passive components in the spaces between the IHS feet.
                for center in [-13.5, 0., 13.5] {
                    for i in -2..=2 {
                        let p = side * 17.25 + v * (center + i as f32 * 0.88) + Z * 0.93;
                        self.plane(GOLD, p - Z * 0.10, side * 1.13, v * 0.33);
                        self.block(
                            0x8d9ca7,
                            p,
                            V(0., 0., 0.26)
                                + V(u.0 * 1.86 + v.0 * 0.52, u.1 * 1.86 + v.1 * 0.52, 0.),
                        );
                        self.plane(DARK, p + Z * 0.15, side * 0.57, v * 0.27);
                    }
                }
            }
        }
        // Orientation key and gold inspection marks.
        let a = V(-18.7, 18.7, 0.84);
        self.quad(GOLD, a, a + X * 2.25, a - Y * 2.25, a);
        for y in [-18.2, 18.2] {
            for x in [-8.1, -6.7, 6.7, 8.1] {
                self.plane(GOLD, V(x, y, 0.83), X * 0.42, Y * 0.42);
            }
        }
        for row in [-11.8, 10.6] {
            for i in -10..=10 {
                let p = V(i as f32 * 1.06, row, 0.84);
                self.plane(GOLD, p, X * 0.29, Y * 0.55);
                self.plane(0x1d3033, p + Z * 0.02, X * 0.3, Y * 0.28);
            }
        }
        // Underside land pattern. Keep the central keep-out free of contacts.
        for i in -21i32..=21 {
            for j in -21i32..=21 {
                if (i.abs() <= 5 && j.abs() <= 5) || i.abs() + j.abs() > 40 {
                    continue;
                }
                self.plane(
                    GOLD,
                    V(i as f32 * 0.87, j as f32 * 0.87, -0.822),
                    X * 0.296,
                    Y * 0.296,
                );
            }
        }
        for row in -3..=3 {
            for col in -2..=2 {
                let p = V(col as f32 * 1.68, row as f32 * 1.22, -0.828);
                self.plane(SILVER, p, X * 0.63, Y * 0.37);
                self.plane(DARK, p - Z * 0.02, X * 0.38, Y * 0.39);
            }
        }
    }

    fn silicon(&mut self, p: V, w: f32, h: f32, zone: Zone) {
        self.shell(DARK, p - Z * 0.59, V(w + 0.48, h + 0.48, 0.51), 0.25);
        self.shell(SILVER, p - Z * 0.26, V(w + 0.18, h + 0.18, 0.49), 0.18);
        self.zone = Some(zone);
        self.shell(0x233b56, p, V(w, h, 0.06), 0.16);
        for sign in [-1., 1.] {
            self.plane(
                0x92b2bc,
                p + Y * (sign * (h * 0.5 - 0.11)) + Z * 0.04,
                X * (w * 0.5 - 0.24),
                Y * 0.039,
            );
            self.plane(
                0x7895ae,
                p + X * (sign * (w * 0.5 - 0.11)) + Z * 0.04,
                X * 0.04,
                Y * (h * 0.5 - 0.22),
            );
        }
    }

    fn io_die(&mut self) {
        self.silicon(IOD, 13.2, 9.4, Zone::Iod);
        for i in -3..=3 {
            let x = i as f32 * 1.78;
            for s in [-1., 1.] {
                self.plane(0x52738a, IOD + V(x, s * 3.36, 0.05), X * 0.79, Y * 0.91);
                for k in -2..=2 {
                    self.plane(
                        0x8199a8,
                        IOD + V(x + k as f32 * 0.27, s * 3.36, 0.066),
                        X * 0.048,
                        Y * 0.76,
                    );
                }
            }
        }
        for (x, w) in [(-5.05, 1.13), (-2.13, 1.59), (1.08, 1.39), (4.48, 1.71)] {
            self.plane(0x496381, IOD + V(x, 0., 0.05), X * w, Y * 2.05);
            for i in -4..=4 {
                self.plane(
                    0x7393a3,
                    IOD + V(x, i as f32 * 0.431, 0.07),
                    X * (w - 0.14),
                    Y * 0.06,
                );
            }
        }
        self.zone = None;
    }

    fn compute_die(&mut self, p: V, zone: Zone) {
        self.silicon(p, 11.45, 6.15, zone);
        // Four mirrored pairs of core tiles and a central cache strip.
        for x in [-3.99, -1.33, 1.33, 3.99] {
            for sign in [-1., 1.] {
                let t = p + V(x, sign * 1.82, 0.047);
                self.plane(0x6c8ca1, t, X * 1.21, Y * 0.90);
                self.plane(0x374f6d, t + V(-0.42, 0., 0.018), X * 0.61, Y * 0.72);
                for i in 0..3 {
                    self.plane(
                        0x385876,
                        t + V(0.42 + i as f32 * 0.28, 0., 0.019),
                        X * 0.075,
                        Y * 0.71,
                    );
                }
            }
            self.plane(0x53718a, p + V(x, 0., 0.055), X * 1.24, Y * 0.71);
            for i in -2..=2 {
                self.plane(0x87a7b7, p + V(x, i as f32 * 0.24, 0.07), X * 1.1, Y * 0.05);
            }
        }
        self.zone = None;
    }

    fn spreader(&mut self) {
        // Central nickel-plated cap and two feet on each of the four edges.
        self.shell(0x8d9ea9, Z * 2.49, V(30.2, 30.2, 1.48), 1.05);
        self.shell(0xc0cbd1, Z * 3.33, V(29.6, 29.6, 0.54), 0.92);
        for (u, v) in [(X, Y), (Y, X)] {
            for s in [-1., 1.] {
                for t in [-1., 1.] {
                    let p = u * (s * 16.91) + v * (t * 7.64);
                    self.shell(0xa8b7c0, p + Z * 2.02, V(5.0, 5.0, 2.38), 0.55);
                    self.shell(0xc0cbd1, p + Z * 3.32, V(4.57, 4.57, 0.53), 0.46);
                }
            }
        }
        // Etched lettering made from strokes in the model's own plane.
        let word = [
            [30, 17, 17, 30, 20, 18, 17],
            [17, 17, 10, 4, 4, 4, 4],
            [31, 1, 2, 4, 8, 16, 31],
            [31, 16, 16, 30, 16, 16, 31],
            [17, 25, 25, 21, 19, 19, 17],
            [14, 17, 17, 15, 1, 2, 28],
            [14, 17, 17, 15, 1, 2, 28],
            [31, 16, 30, 1, 1, 17, 14],
            [14, 17, 17, 17, 17, 17, 14],
            [17, 17, 10, 4, 10, 17, 17],
        ];
        for (n, letter) in word.iter().enumerate() {
            let size = if n < 5 { 0.72 } else { 0.45 };
            for (i, row) in letter.iter().enumerate() {
                for j in 0..5 {
                    if row & (16 >> j) == 0 {
                        continue;
                    }
                    let x = ((n % 5 * 6 + j) as f32 - 14.) * size;
                    let y = (if n < 5 { 2.8 } else { -3.3 }) + (3. - i as f32) * size;
                    self.plane(
                        0x485763,
                        V(x, y, 3.615),
                        X * (size * 0.51),
                        Y * (size * 0.51),
                    );
                }
            }
        }
    }
}
