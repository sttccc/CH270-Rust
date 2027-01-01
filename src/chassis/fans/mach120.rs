//! White MACH120 case fan. The 120 x 120 x 30 mm envelope and twelve
//! stator slots follow the specification. Internal profiles approximate the
//! visible components, not a manufacturing drawing. All coordinates are mm.
use super::{DARK, EDGE, Mesh, SILVER, TAU, V, WHITE};

pub(in crate::chassis) const LENS: u32 = 0x28d2f3ff;
pub(in crate::chassis) const COPPER: u32 = 0xd5763b;
pub(in crate::chassis) const BLADE: u32 = 0xe8ecf3;
const WINDING: u32 = 0xffc188;
const LIGHT: u32 = 0xfff6fcff;

impl Mesh {
    pub(super) fn mach_motor(&mut self, center: V, u: V, v: V, detail: bool) {
        let n = u.cross(v);
        let ray = |t: f32| u * t.cos() + v * t.sin();
        let point = |d: V, radius: f32, z: f32| center + d * radius + n * z;
        // A turned section around a recessed motor well. Keep the shaft and
        // windings behind the lens instead of texturing a solid hub.
        let segments = if detail { 48 } else { 20 };
        for i in 0..segments {
            let a = ray(TAU * i as f32 / segments as f32);
            let b = ray(TAU * ((i + 1) % segments) as f32 / segments as f32);
            let mut previous = (0., -13.3);
            for (color, radius, z) in [
                (WHITE, 14.3, -13.3),
                (0xb6c7ce, 16.7, -11.5),
                (WHITE, 16.7, 8.9),
                (WHITE, 15.4, 11.4),
                (SILVER, 13.4, 13.0),
                (0xb6c7ce, 12.0, 13.2),
                (LIGHT, 11.1, 12.9),
                (DARK, 10.9, 8.0),
                (0x263141, 0., 8.0),
            ] {
                let (r, h) = previous;
                let (p, q, s, t) = (
                    point(a, r, h),
                    point(b, r, h),
                    point(b, radius, z),
                    point(a, radius, z),
                );
                if detail && r != 0. && radius != 0. && r != radius && z != h {
                    let normal = |dir: V| (dir * (z - h) - n * (radius - r)).unit();
                    let (na, nb) = (normal(a), normal(b));
                    self.smooth_quad(color, [(p, na), (q, nb), (s, nb), (t, na)]);
                } else if r == radius {
                    self.smooth_quad(color, [(p, a), (q, b), (s, b), (t, a)]);
                } else {
                    self.quad(color, p, q, s, t);
                }
                previous = (radius, z);
            }
            if detail {
                // Shallow domed window. Match the normals around its perimeter
                // so a softbox rolls across the face without a faceted seam.
                let edge = |d: V| (point(d, 11.1, 12.8), (n + d * 0.31).unit());
                let inner = |d: V| point(d, 1.6, 14.44);
                self.smooth_quad(LENS, [(inner(a), n), edge(a), edge(b), (inner(b), n)]);
                let p = center + n * 14.44;
                self.quad(LENS, p, inner(a), inner(b), p);
            } else {
                let p = center + n * 14.44;
                self.quad(LENS, p, point(a, 11.1, 12.8), point(b, 11.1, 12.8), p);
            }
            // The bearing boss is concentric with the impeller.
            self.quad(
                0xebb870,
                point(a, 4.0, 8.1),
                point(b, 4.0, 8.1),
                point(b, 3.1, 11.7),
                point(a, 3.1, 11.7),
            );
            self.quad(
                0xb6c7ce,
                point(a, 0., 11.7),
                point(a, 3.1, 11.7),
                point(b, 3.1, 11.7),
                point(b, 0., 11.7),
            );
        }
        for i in 0..12 {
            let d = ray(TAU * i as f32 / 12.);
            let t = n.cross(d);
            // Separate, tapered bundles. Small gaps expose the dark back plate.
            let winding = |sign: f32, depth: f32| {
                (
                    point(d, 4.3, depth) + t * (sign * 0.82),
                    point(d, 10.1, depth) + t * (sign * 2.06),
                )
            };
            let (a, b) = winding(-1., 10.8);
            let (c, e) = winding(1., 10.8);
            self.quad(COPPER, a, b, e, c);
            if detail {
                for (p, q) in [(a, b), (e, c), (c, a), (b, e)] {
                    self.quad(0x8d482a, p, q, q - n * 2.75, p - n * 2.75);
                }
                for j in 0..5 {
                    let r = 4.9 + j as f32 * 1.1;
                    self.plane(WINDING, point(d, r, 10.88), d * 0.12, t * (r * 0.19));
                }
            }
        }
        // Back of the stationary hub: label, a recessed light switch and its
        // slider. The slider is illustrative and never controls the hardware.
        let rear = center - n * 13.42;
        self.plane(EDGE, rear + v * 4.1, u * 7.3, v * 0.76);
        for i in 0..3 {
            self.plane(
                0x95a0a9,
                rear + v * (1.4 - i as f32 * 1.4),
                u * (8. - i as f32),
                v * 0.33,
            );
        }
        self.plane(DARK, rear - v * 8., u * 4.8, v * 1.75);
        self.plane(
            SILVER,
            rear - v * 8. - u * 2.1 - n * 0.12,
            u * 2.05,
            v * 1.22,
        );
    }

    // Side plate, with two recessed channels and stepped shoulders. The
    // corner sleeves extend around the fan, leaving the mounting bores open.
    pub(super) fn mach_rails(&mut self, center: V, u: V, v: V, detail: bool) {
        let n = u.cross(v);
        for side in [u, v, u * -1., v * -1.] {
            let t = n.cross(side);
            let p = center + side * 60.;
            for sign in [-1., 1.] {
                let cross = n * sign;
                let groove = p + cross * 7.6;
                self.plane(0x83909f, groove - side * 0.83, t * 42.5, cross * 1.45);
                for d in [-1., 1.] {
                    let edge = groove + cross * (1.45 * d);
                    let bevel = side * 0.41 + cross * (0.34 * d);
                    self.plane(SILVER, edge - side * 0.42, t * 42.5, bevel);
                }
                for end in [-1., 1.] {
                    let tab = p + t * (end * 37.4);
                    self.plane(
                        0xd1dae2,
                        tab + cross * 9.9 - side * 0.72,
                        t * 5.1,
                        cross * 3.1,
                    );
                    if detail {
                        for k in 0..3 {
                            self.plane(
                                EDGE,
                                tab + t * ((k as f32 - 1.) * 2.5) + cross * 10.8 - side * 0.66,
                                t * 0.35,
                                cross * 1.6,
                            );
                        }
                    }
                }
            }
            // Separate edges catch the studio lights when viewed obliquely.
            self.plane(WHITE, p, t * 42.5, n * 5.8);
            for sign in [-1., 1.] {
                self.plane(WHITE, p + n * (sign * 11.25), t * 31.8, n * 1.85);
                let tangent = t * sign;
                self.plane(0xcdd6df, p + tangent * 46.6, t * 4.4, n * 13.1);
                self.plane(
                    SILVER,
                    p + tangent * 42.5 - side * 0.45,
                    side * 0.45,
                    n * 13.1,
                );
                self.plane(
                    SILVER,
                    p + tangent * 31.8 - side * 0.45,
                    side * 0.45,
                    n * 13.1,
                );
            }
        }
    }
}
