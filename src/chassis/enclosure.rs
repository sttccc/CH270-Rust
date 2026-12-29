//! Close-range machining and trim. Keep all faces on the owning part so
//! exploded views, hit testing and material overrides use the same transform.
use super::{BLACK, DARK, EDGE, MINT, Mesh, PSU_CENTER, SILVER, TAU, V, WHITE, X, Y, Z};

const NICKEL: u32 = 0xb6c7ce;

impl Mesh {
    // A countersunk head with a bevel, dark driver recess and seating ring.
    // Local +normal reaches 0.50 mm above p.
    pub(super) fn fastener(&mut self, p: V, u: V, v: V, r: f32) {
        let n = u.cross(v);
        let ring = |i| {
            let (s, c) = (TAU * (i % 12) as f32 / 12.).sin_cos();
            let radial = (u * c + v * s) * r;
            (p + radial, p + radial * 0.79 + n * 0.44)
        };
        let face = p + n * 0.44;
        for i in 0..12 {
            let ((a, b), (c, d)) = (ring(i), ring(i + 1));
            self.quad(NICKEL, a, c, d, b);
            self.quad(EDGE, face, b, d, face);
        }
        self.plane(BLACK, p + n * 0.49, u * (r * 0.55), v * (r * 0.15));
        self.plane(BLACK, p + n * 0.50, v * (r * 0.55), u * (r * 0.15));
    }

    pub(super) fn front_ports(&mut self) {
        let key = V(118., 192., 110.95);
        for (c, w, z, r) in [
            (EDGE, 22.0, 0., 3.1),
            (DARK, 20.8, 0.28, 2.7),
            (MINT, 19.5, 0.56, 2.3),
            (DARK, 15.9, 0.84, 1.5),
            (0x536f82, 14.6, 1.08, 1.2),
        ] {
            self.shell(c, key + Z * z, V(w, w, 0.65), r);
        }
        for y in [165., 150.] {
            let p = V(118., y, 110.92);
            self.shell(EDGE, p, V(18., 8., 0.9), 0.85);
            self.shell(NICKEL, p + Z * 0.37, V(16.4, 7., 0.6), 0.65);
            self.shell(BLACK, p + Z * 0.62, V(15.4, 6.2, 0.4), 0.5);
            self.block(0x2cb5b4, p + V(0., 0.82, 1.), V(12.8, 1.45, 0.66));
            for x in [-4., -1., 1., 4.] {
                self.plane(0xd8ad65, p + V(x, 0.55, 1.38), X * 0.34, Y * 0.33);
            }
        }
        let jack = V(118., 132., 111.12);
        let rim = |i| {
            let (s, c) = (TAU * (i % 20) as f32 / 20.).sin_cos();
            let r = X * c + Y * s;
            (
                jack + r * 3.65,
                jack + r * 2.95 + Z * 0.78,
                jack + r * 1.85 + Z * 0.70,
            )
        };
        for i in 0..20 {
            let ((a, b, c), (d, e, f)) = (rim(i), rim(i + 1));
            self.quad(NICKEL, a, d, e, b);
            self.quad(DARK, b, e, f, c);
            self.quad(BLACK, jack, c, f, jack);
        }
        self.shell(NICKEL, V(118., 117., 111.), V(12., 5., 1.), 1.9);
        self.shell(BLACK, V(118., 117., 111.52), V(10.8, 4.1, 0.6), 1.55);
        self.shell(EDGE, V(118., 117., 111.89), V(7.6, 0.93, 0.45), 0.37);
        // Glass edge seal and the narrow fold of the I/O strip.
        for x in [-139., 95., 139.] {
            self.block(EDGE, V(x, 29., 110.7), V(1.4, 410., 1.2));
        }
        for y in [-176., 234.] {
            self.block(SILVER, V(-22., y, 110.7), V(232., 1.7, 1.2));
        }
    }

    pub(super) fn bezel(&mut self) {
        // Leave the light-emitting plane at z=111.8 and its hit mask clear.
        for s in [-1., 1.] {
            self.block(NICKEL, V(0., -200. + s * 11.6, 111.25), V(197., 0.6, 0.42));
            self.block(NICKEL, V(s * 100.6, -200., 111.25), V(0.55, 19., 0.42));
            for i in 0..8 {
                self.shell(
                    SILVER,
                    V(s * (109. + 3.6 * i as f32), -200., 110.65),
                    V(1.24, 14., 0.43),
                    0.48,
                );
            }
        }
    }

    pub(super) fn tread(&mut self, foot: V) {
        self.block(EDGE, foot - Y * 11.7, V(34., 0.4, 26.));
        self.block(DARK, foot - Y * 12.1, V(31., 0.4, 24.));
        for i in -4..=4 {
            self.block(
                BLACK,
                foot + V(3.25 * i as f32, -12.4, 0.),
                V(2.3, 0.2, 21.5),
            );
        }
    }

    pub(super) fn supply_trim(&mut self) {
        // The stamped vents, heads and the rocker stay within the 150 x 140
        // x 86 mm envelope. The grid has an unobstructed 120 mm aperture.
        let p = PSU_CENTER + Z * 43.;
        for sign in [-1., 1.] {
            self.block(NICKEL, p + V(60.8 * sign, 0., -0.10), V(1.6, 123.2, 0.2));
            self.block(NICKEL, p + V(0., 60.8 * sign, -0.10), V(120., 1.6, 0.2));
        }
        for i in -5..=5 {
            let t = i as f32 * 120. / 11.;
            self.shell(WHITE, p + V(t, 0., -1.2), V(2.35, 120., 2.), 0.5);
            self.shell(WHITE, p + V(0., t, -1.), V(120., 2.35, 2.), 0.5);
        }
        let top = PSU_CENTER + Y * 70.;
        for i in -5..=5 {
            for x in [-49., -20., 9.] {
                let a = top + V(x, 0., i as f32 * 4.75 - 14.);
                self.plane(DARK, a - Y * 0.19, X * 13.4, Z * 1.48);
                self.plane(BLACK, a - Y * 0.07, X * 12.8, Z * 1.);
            }
        }
        let socket = top + V(48., 0., -24.);
        self.plane(DARK, socket - Y * 0.2, X * 16., Z * 12.);
        self.plane(BLACK, socket - Y * 0.08, X * 13., Z * 9.);
        for (x, z) in [(-7., 3.), (7., 3.), (0., -3.)] {
            self.plane(NICKEL, socket + V(x, 0., z), X * 1.1, Z * 2.4);
        }
        let switch = top + V(48., 0., 5.);
        self.plane(BLACK, switch - Y * 0.2, X * 10., Z * 8.);
        self.plane(DARK, switch - Y * 0.07, X * 8.3, Z * 6.55);
        self.plane(WHITE, switch - X * 3.9, X * 0.4, Z * 2.);
    }

    pub(super) fn heatpipe(&mut self, x: f32) {
        // Sweep the circular cross-section continuously around the U-bend
        // through the contact plate, with straight legs inside the fin stack.
        let section = |i: i32, j| {
            let (s, c) = (TAU * i.clamp(0, 12) as f32 / 24.).sin_cos();
            let z = if (0..=12).contains(&i) {
                -47. - 16. * s
            } else {
                80.
            };
            let center = V(x, -53. + 16. * c, z);
            let (a, b) = (TAU * (j % 10) as f32 / 10.).sin_cos();
            let normal = X * a + V(0., c, -s) * b;
            (center + normal * 3.2, normal)
        };
        for i in -1..13 {
            for j in 0..10 {
                self.smooth_quad(
                    NICKEL,
                    [
                        section(i, j),
                        section(i, j + 1),
                        section(i + 1, j + 1),
                        section(i + 1, j),
                    ],
                );
            }
        }
    }

    pub(super) fn cooler_trim(&mut self) {
        self.shell(EDGE, V(-26., -50., 82.), V(120., 64., 3.6), 3.);
        self.shell(NICKEL, V(-26., -50., 87.4), V(126., 70., 0.6), 2.6);
        for s in [-1., 1.] {
            for y in [-81., -20.] {
                self.fastener(V(-26. + s * 59., y, 90.56), X, Y, 1.6);
            }
            // Folded tabs along the fin edges keep the pitch legible at an angle.
            for x in [-64., 12.] {
                self.block(NICKEL, V(x, -50. + s * 33.3, 16.), V(3., 0.74, 129.));
            }
        }
    }

    pub(super) fn vent_dot(&mut self, p: V) {
        // Six triangles per octagon. Precomputed corners avoid a trig loop
        // for all 273 stamped holes on the cooler face.
        const R: f32 = 0.69;
        const D: f32 = 0.286;
        let edge = [
            (-D, -R),
            (D, -R),
            (R, -D),
            (R, D),
            (D, R),
            (-D, R),
            (-R, D),
            (-R, -D),
        ]
        .map(|(x, y)| p + V(x, y, 0.));
        for i in 1..7 {
            self.quad(EDGE, edge[0], edge[i], edge[i + 1], edge[0]);
        }
    }
}
