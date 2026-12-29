use super::{DARK, Drive, EDGE, FanLayout, FanSlot, MINT, Mesh, Part, SILVER, TAU, V, WHITE, X, Y};

impl Mesh {
    // +Z in the editor always points into the case. The actual assembly uses
    // a different pair of in-plane axes at the top, side and bottom.
    pub fn fan_preview(layout: FanLayout, slot: FanSlot) -> Self {
        let mut mesh = Self::for_layout(layout, true);
        if layout.installed(slot) {
            mesh.case_fan(slot, V::default(), X, Y);
        }
        mesh
    }

    pub(super) fn case_fan(&mut self, slot: FanSlot, center: V, u: V, v: V) {
        let spec = self.layout.positions[slot as usize];
        self.part = match slot {
            FanSlot::TopLeft | FanSlot::TopRight => Part::Top,
            FanSlot::Bottom => Part::Bottom,
            _ => Part::Side,
        };
        // Turn the whole assembly through 180 degrees about u, including
        // the motor face and rotor axis. Blade pitch is a separate choice.
        let v = if spec.flipped { v * -1. } else { v };
        self.fan(
            center,
            u,
            v,
            (self.layout.diameter(slot) as f32, 25.),
            0.36 + slot as usize as f32 * 0.23,
            Drive::Header(slot as usize),
        );
    }

    pub(super) fn fan(
        &mut self,
        center: V,
        u: V,
        v: V,
        (size, thickness): (f32, f32),
        seed: f32,
        drive: Drive,
    ) {
        let reverse = matches!(drive, Drive::Header(i) if self.layout.positions[i].reverse_blade);
        let n = u.cross(v); // open face
        let r = size * 0.5;
        let h = thickness * 0.5;
        let ray = |theta: f32| u * theta.cos() + v * theta.sin();
        let at = |dir: V, z: f32| center + dir * r + n * z;
        // Use fine angular sampling around the intake, but only a handful of
        // vertices on each straight side. The tangent corner has a 9 mm radius
        // on a 120 mm frame. The same ring closes exactly at the quadrant seams.
        const STEPS: usize = 80;
        let circle: [V; STEPS] = std::array::from_fn(|i| ray(TAU * i as f32 / STEPS as f32));
        let edge = |i: usize| {
            let q = i % (STEPS / 4);
            if (8..=12).contains(&q) {
                let k = i - q;
                (circle[k] + circle[(k + 20) % STEPS]) * 0.85
                    + circle[(k + 5 * (q - 8)) % STEPS] * 0.15
            } else {
                let d = circle[i % STEPS];
                d * d.dot(u).abs().max(d.dot(v).abs()).recip()
            }
        };
        let mut s = edge(0);
        for i in 0..STEPS {
            let (a, b) = (circle[i], circle[(i + 1) % STEPS]);
            let shoulder = h - 1.9;
            let next = i + 1;
            let advance = matches!(next % 20, 0 | 3 | 6 | 8..=12 | 14 | 17);
            let t = if advance { edge(next) } else { s };
            if (8..12).contains(&(i % 20)) {
                let corner = i - i % 20 + (i % 20 - 8) * 5;
                let (ns, nt) = (circle[corner], circle[(corner + 5) % STEPS]);
                self.smooth_quad(
                    SILVER,
                    [
                        (at(s, -shoulder), ns),
                        (at(t, -shoulder), nt),
                        (at(t, shoulder), nt),
                        (at(s, shoulder), ns),
                    ],
                );
            } else if advance {
                self.quad(
                    SILVER,
                    at(s, -shoulder),
                    at(t, -shoulder),
                    at(t, shoulder),
                    at(s, shoulder),
                );
            }
            self.smooth_quad(
                EDGE,
                [
                    (at(a * 0.918, -shoulder), a),
                    (at(b * 0.918, -shoulder), b),
                    (at(b * 0.918, shoulder), b),
                    (at(a * 0.918, shoulder), a),
                ],
            );
            for side in [-1., 1.] {
                let lip = side * (h - 0.6);
                let step = side * shoulder;
                if advance {
                    self.quad(
                        WHITE,
                        at(s, step),
                        at(t, step),
                        at(t * 0.986, lip),
                        at(s * 0.986, lip),
                    );
                }
                // Mid-span sectors are triangles. The second triangle only
                // exists where the square perimeter advances to the next vertex.
                self.quad(
                    WHITE,
                    at(b * 0.949, lip),
                    at(a * 0.949, lip),
                    at(s * 0.986, lip),
                    at(t * 0.986, lip),
                );
                let normal = |dir: V| (n * (0.031 * r) - dir * (1.3 * side)).unit();
                let (na, nb) = (normal(a), normal(b));
                self.smooth_quad(
                    0xb0d5dc,
                    [
                        (at(a * 0.949, lip), na),
                        (at(b * 0.949, lip), nb),
                        (at(b * 0.918, step), nb),
                        (at(a * 0.918, step), na),
                    ],
                );
            }
            s = t;
        }

        // A smaller radius permits coarser tessellation with the same sub-mm
        // silhouette error. Smooth the motor barrel and bevel independently.
        for i in (0..STEPS).step_by(2) {
            let (a, b) = (circle[i], circle[(i + 2) % STEPS]);
            self.smooth_quad(
                SILVER,
                [
                    (at(a * 0.293, -h * 0.75), a),
                    (at(b * 0.293, -h * 0.75), b),
                    (at(b * 0.293, h * 0.72), b),
                    (at(a * 0.293, h * 0.72), a),
                ],
            );
            for side in [-1., 1.] {
                let cap = side * h * 0.83;
                let motor = if side > 0. { h * 0.72 } else { -h * 0.75 };
                let normal = |dir: V| (dir * (cap - motor) + n * (r * 0.039)).unit();
                let (na, nb) = (normal(a), normal(b));
                self.smooth_quad(
                    EDGE,
                    [
                        (at(a * 0.293, motor), na),
                        (at(b * 0.293, motor), nb),
                        (at(b * 0.254, cap), nb),
                        (at(a * 0.254, cap), na),
                    ],
                );
                let radius = if side > 0. {
                    self.quad(
                        0xd3e5ea,
                        at(a * 0.254, cap),
                        at(b * 0.254, cap),
                        at(b * 0.216, cap),
                        at(a * 0.216, cap),
                    );
                    0.216
                } else {
                    0.254
                };
                let p = at(V::default(), cap);
                self.quad(
                    if side > 0. { WHITE } else { DARK },
                    p,
                    at(a * radius, cap),
                    at(b * radius, cap),
                    p,
                );
            }
        }
        // The motor label belongs to the fixed back plate.
        for i in -1..=1 {
            self.plane(
                if i == 1 { MINT } else { SILVER },
                center - n * (h * 0.83 + 0.06) + v * (i as f32 * r * 0.055),
                u * r * 0.107,
                v * r * 0.012,
            );
        }
        let bolt = match size as u16 {
            140 => 62.25,
            120 => 52.5,
            _ => r * 0.86,
        };
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let pad = center + (u * x + v * y) * bolt;
                for side in [-1., 1.] {
                    let p = pad + n * side * (h - 0.49);
                    let radius = (r - bolt - 0.9).min(5.4);
                    for j in 0..12 {
                        let (a, b) = (ray(TAU * j as f32 / 12.), ray(TAU * (j + 1) as f32 / 12.));
                        self.quad(
                            EDGE,
                            p + a * radius,
                            p + b * radius,
                            p + b * 2.65,
                            p + a * 2.65,
                        );
                        self.quad(DARK, p, p + a * 2.65, p + b * 2.65, p);
                    }
                    self.plane(SILVER, p + n * (0.49 * side), u * 1.5, v * 0.34);
                }
            }
        }
        // Four swept motor spokes belong to the rear of the fan itself.
        for spoke in 0..4 {
            let angle = (spoke as f32 + 0.5) * TAU / 4.;
            let point = |j: usize, sign: f32| {
                let t = j as f32 / 6.;
                let theta = angle + 0.32 * (1. - t).powi(2);
                let dir = ray(theta) * (0.25 + 0.71 * t)
                    + ray(theta + TAU / 4.) * sign * (0.035 + 0.024 * t);
                at(dir, -h * 0.81)
            };
            for j in 0..6 {
                let (a, b, c, d) = (
                    point(j, -1.),
                    point(j + 1, -1.),
                    point(j + 1, 1.),
                    point(j, 1.),
                );
                let depth = n * (h * 0.12);
                self.quad(SILVER, a, b, c, d);
                self.quad(EDGE, a, b, b + depth, a + depth);
                self.quad(EDGE, c, d, d + depth, c + depth);
                self.quad(WHITE, a + depth, b + depth, c + depth, d + depth);
            }
        }

        // Reverse blades mirror the sweep and axial pitch. Derive the local
        // surface normal analytically, sharing it along each chord and radial
        // edge. More samples near the tip preserve the outline during motion.
        let start = self.faces.len();
        let hand = if reverse { -1. } else { 1. };
        // Moulded plastic from root to tip. Let the curvature supply the
        // highlight instead of painting bright bands across each blade.
        const BLADE: u32 = 0xb8d0df;
        for i in 0..9 {
            let phase = seed + TAU * i as f32 / 9.;
            const SPANS: usize = 8;
            let grid: [[(V, V); 5]; SPANS + 1] = std::array::from_fn(|j| {
                let f = j as f32 / SPANS as f32;
                let t = f * (1.32 - 0.32 * f);
                let width = 0.41 + 0.17 * t;
                let pitch = 1.07 - 0.33 * t;
                let sweep = hand * (0.46 * t * t - 0.06 * t);
                // Equal chord steps reduce the longest facet around the tip.
                [-0.5, -0.25, 0., 0.25, 0.5].map(|k| {
                    let radius = r * (0.284 + 0.618 * t - 0.072 * k * k * t.powi(5));
                    let radial = ray(phase + sweep - k * width);
                    let tangent = n.cross(radial);
                    let height = hand * h * (-k * pitch + 0.105 * (1. - 4. * k * k));
                    let dt = radial * (r * (0.618 - 0.36 * k * k * t.powi(4)))
                        + tangent * (radius * (hand * (0.92 * t - 0.06) - 0.17 * k))
                        + n * (hand * h * 0.33 * k);
                    let dk = radial * (-0.144 * r * k * t.powi(5))
                        - tangent * (radius * width)
                        - n * (hand * h * (pitch + 0.84 * k));
                    (center + radial * radius + n * height, dt.cross(dk).unit())
                })
            });
            for rows in grid.windows(2) {
                for (a, b) in rows[0].windows(2).zip(rows[1].windows(2)) {
                    self.smooth_quad(BLADE, [a[0], b[0], b[1], a[1]]);
                }
            }
            // Average tangents along each rim, keeping the crease where
            // the swept leading edge meets the circumferential tip.
            let bevel = n * (0.68 * hand);
            let mut rim = |points: &[V]| {
                let normal = |i: usize| {
                    let t = points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)];
                    bevel.cross(t).unit()
                };
                let mut na = normal(0);
                for (j, pair) in points.windows(2).enumerate() {
                    let (a, b, nb) = (pair[0], pair[1], normal(j + 1));
                    self.smooth_quad(BLADE, [(a, na), (b, nb), (b - bevel, nb), (a - bevel, na)]);
                    na = nb;
                }
            };
            rim(&grid.map(|row| row[0].0));
            rim(&grid[SPANS].map(|p| p.0));
        }
        // The enamel on the front cap turns with the impeller. The surface
        // underneath is rotationally symmetric and stays in the static layer.
        let front = center + n * (h * 0.83 + 0.06);
        for d in [-1., 1.] {
            self.plane(
                if reverse { 0x5678b5 } else { 0x008d82 },
                front + u * (d * r * 0.044),
                (u + v * 0.24) * (r * 0.024),
                (v - u * 0.24) * (r * 0.085),
            );
        }
        let id = self.rotors.len() as u8;
        self.rotors.push(super::Rotor {
            center,
            axis: n,
            drive,
        });
        for face in &mut self.faces[start..] {
            face.rotor = Some(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chassis::{Face, case};
    use crate::model::SideSize;

    #[test]
    fn moving_blades_have_a_continuous_finish_and_sub_mm_tip_error() {
        let mut layout = FanLayout {
            side: SideSize::Mm140,
            ..Default::default()
        };
        let slot = FanSlot::SideUpper;
        let r = f32::from(layout.diameter(slot)) / 2.;
        for reverse in [false, true] {
            layout.positions[slot as usize].reverse_blade = reverse;
            let mesh = Mesh::fan_preview(layout, slot);
            let radius = |p: V| p.0.hypot(p.1);
            let mut material = None;
            let mut worst = 0_f32;
            for f in &mesh.faces {
                // Exclude the motor's painted emblem.
                if f.rotor.is_none() || radius(f.vertices[0]) < 0.2 * r {
                    continue;
                }
                let finish = f.finish();
                assert_eq!(finish, *material.get_or_insert(finish));
                assert!(f.has_smooth_normals() && finish.metal == 0);
                let [a, b, c] = f.vertices;
                for (p, q) in [(a, b), (b, c), (c, a)] {
                    if radius(p).min(radius(q)) > 0.88 * r {
                        // Radial error at the midpoint of a tip chord, in mm.
                        let sag = (radius(p) + radius(q)) * 0.5 - radius((p + q) * 0.5);
                        worst = worst.max(sag);
                    }
                }
            }
            assert!(worst > 0. && worst < 0.2, "tip error {worst} mm");
        }
    }

    #[test]
    fn fan_surfaces_follow_their_winding_and_rotors_clear_the_inlet() {
        let slot = FanSlot::SideUpper;
        for side in [SideSize::Mm120, SideSize::Mm140] {
            for flipped in [true, false] {
                for reverse_blade in [true, false] {
                    let mut layout = FanLayout {
                        side,
                        ..Default::default()
                    };
                    let spec = &mut layout.positions[slot as usize];
                    spec.flipped = flipped;
                    spec.reverse_blade = reverse_blade;
                    let mesh = Mesh::fan_preview(layout, slot);
                    let r = f32::from(layout.diameter(slot)) / 2.;
                    let mut mark = false;
                    let mut tip = 0_f32;
                    for f in &mesh.faces {
                        for (p, n) in f.vertices.into_iter().zip(mesh.normals(f)) {
                            assert!(n.dot(f.normal) > 0.75, "{n:?} {:?}", f.normal);
                            assert!((n.dot(n) - 1.).abs() < 1e-4);
                            assert!(p.0.abs().max(p.1.abs()) <= r + 1e-4 && p.2.abs() <= 12.501);
                            if f.rotor.is_some() {
                                let radial = p.0.hypot(p.1);
                                mark |= radial < 0.2 * r;
                                tip = tip.max(radial);
                            }
                        }
                    }
                    assert!(mark && (0.90 * r..0.918 * r - 0.8).contains(&tip));
                }
            }
        }
    }

    #[test]
    fn extra_detail_stays_within_the_previous_triangle_and_memory_budgets() {
        let mesh = case();
        let fan = Mesh::fan_preview(FanLayout::default(), FanSlot::TopLeft);
        let rotating = fan.faces.iter().filter(|f| f.rotor.is_some()).count();
        let bytes = mesh.faces.capacity() * size_of::<Face>()
            + mesh.vertex_normals.capacity() * size_of::<[V; 3]>();
        println!(
            "Case {} triangles; fan {} triangles ({} moving); {} bytes reserved for triangles and normals",
            mesh.faces.len(),
            fan.faces.len(),
            rotating,
            bytes
        );
        assert!(mesh.faces.len() <= 55_463);
        assert!(fan.faces.len() <= 2852 && rotating <= 810);
        assert!(bytes <= 65_536 * 72 + 8192 * 36);
    }
}
