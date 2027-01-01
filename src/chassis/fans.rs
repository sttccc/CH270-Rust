pub(super) mod mach120;
use super::{
    DARK, Detail, Drive, EDGE, FanLayout, FanSlot, MINT, Mesh, Part, SILVER, TAU, V, WHITE, X, Y,
};

impl Mesh {
    // +Z in the editor always points into the case. The actual assembly uses
    // a different pair of in-plane axes at the top, side and bottom.
    pub fn fan_preview(layout: FanLayout, slot: FanSlot) -> Self {
        Self::fan_preview_detail(layout, slot, Detail::Overview)
    }

    pub fn fan_preview_detail(layout: FanLayout, slot: FanSlot, detail: Detail) -> Self {
        let mut mesh = Self::for_layout(layout, true, detail);
        if layout.installed(slot) {
            mesh.case_fan(slot, V::default(), X, Y);
        }
        mesh
    }

    // Join the square frame to a chamfered rubber pad and a real through
    // bore. The outer loop shares the frame's seven corner vertices and
    // nine intake vertices. It is intentionally denser on the intake side.
    fn fan_mount(&mut self, rim: [V; 16], bolt: V, u: V, n: V, h: f32) {
        let v = n.cross(u);
        let pad: [V; 16] = std::array::from_fn(|i| {
            let adjacent = rim[(i + 15) % 16] + rim[(i + 1) % 16];
            (rim[i] * 0.6 + adjacent * 0.2 - bolt) * 0.72
        });
        // Follow the rim's spacing around the bolt without pinching the
        // oblique shoulder where it meets either flat edge of the frame.
        let bore = [
            -47_f32, -16., 13., 45., 77., 106., 137., 157., 174., 191., 208., 225., 242., 259.,
            276., 293.,
        ]
        .map(|degrees| {
            let (s, c) = degrees.to_radians().sin_cos();
            u * c + v * s
        });
        for i in 0..16 {
            let j = (i + 1) % 16;
            for side in [-1., 1.] {
                let section = |k: usize| {
                    let face = bolt + n * (side * h);
                    let lip = n * (side * (h - 0.6));
                    [
                        rim[k] + lip,
                        bolt + pad[k] + lip,
                        face + pad[k] * 0.92,
                        face + bore[k] * 3.05,
                        face + bore[k] * 2.25 - n * (side * 0.85),
                    ]
                };
                let (a, b) = if side > 0. {
                    (section(i), section(j))
                } else {
                    (section(j), section(i))
                };
                for (k, color) in [
                    WHITE,
                    if h == 15. { 0xa2afbb } else { 0x607383 },
                    if h == 15. { 0xe9e9ee } else { 0xa2b6c1 },
                    0x91a7bd,
                ]
                .into_iter()
                .enumerate()
                {
                    self.quad(color, a[k], b[k], b[k + 1], a[k + 1]);
                }
            }
            let wall = n * (h - 0.85);
            let (a, b) = (bolt + bore[i] * 2.25, bolt + bore[j] * 2.25);
            self.quad(DARK, a + wall, b + wall, b - wall, a - wall);
        }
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
            (
                self.layout.diameter(slot) as f32,
                self.layout.thickness(slot) as f32,
            ),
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
        let mach = matches!(drive, Drive::Header(_)) && size == 120.;
        let detail = self.detailed(self.part);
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
            } else if advance && mach {
                // The raised rails and end sleeves cover the outer 0.9 mm.
                let inset = (t - s).cross(n).unit() * 0.90;
                self.quad(
                    SILVER,
                    at(s, -shoulder) - inset,
                    at(t, -shoulder) - inset,
                    at(t, shoulder) - inset,
                    at(s, shoulder) - inset,
                );
                for side in [-shoulder, shoulder] {
                    let (a, b) = (at(s, side), at(t, side));
                    self.quad(WHITE, a, b, b - inset, a - inset);
                }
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
                if !detail || !(6..14).contains(&(i % 20)) {
                    self.quad(
                        WHITE,
                        at(b * 0.949, lip),
                        at(a * 0.949, lip),
                        at(s * 0.986, lip),
                        at(t * 0.986, lip),
                    );
                }
                let normal = |dir: V| (n * (0.031 * r) - dir * (1.3 * side)).unit();
                let (na, nb) = (normal(a), normal(b));
                self.smooth_quad(
                    if mach { 0xe0e5e9 } else { 0xb0d5dc },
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

        let cap_height = if detail { h * 0.89 } else { h * 0.83 };
        if mach {
            self.mach_rails(center, u, v, detail);
            self.mach_motor(center, u, v, detail);
        } else {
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
                    let top = side * cap_height;
                    let radius = if detail {
                        // A turned metal shoulder surrounds the rotating enamel
                        // insert. The label side has a broader, matte bearing cap.
                        let next = if side > 0. { 0.19 } else { 0.209 };
                        self.quad(
                            if side > 0. { 0xb6c7ce } else { 0x637989 },
                            at(a * radius, cap),
                            at(b * radius, cap),
                            at(b * next, top),
                            at(a * next, top),
                        );
                        next
                    } else {
                        radius
                    };
                    let p = at(V::default(), top);
                    self.quad(
                        if side > 0. { WHITE } else { DARK },
                        p,
                        at(a * radius, top),
                        at(b * radius, top),
                        p,
                    );
                }
            }
            // The motor label belongs to the fixed back plate.
            for i in -1..=1 {
                self.plane(
                    if i == 1 { MINT } else { SILVER },
                    center - n * (cap_height + 0.06) + v * (i as f32 * r * 0.055),
                    u * r * 0.107,
                    v * r * 0.012,
                );
            }
        }
        let bolt = match size as u16 {
            140 => 62.25,
            120 => 52.5,
            _ => r * 0.86,
        };
        if detail {
            for q in (0..STEPS).step_by(20) {
                let start = circle[q];
                let pad = center + (start + circle[(q + 20) % STEPS]) * bolt;
                let rim = std::array::from_fn(|i| {
                    if i < 7 {
                        at(edge(q + [6, 8, 9, 10, 11, 12, 14][i]) * 0.986, 0.)
                    } else {
                        at(circle[q + 21 - i] * 0.949, 0.)
                    }
                });
                self.fan_mount(rim, pad, start, n, h);
            }
        } else {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let pad = center + (u * x + v * y) * bolt;
                    for side in [-1., 1.] {
                        let p = pad + n * side * (h - 0.49);
                        let radius = (r - bolt - 0.9).min(5.4);
                        let segments = if mach { 8 } else { 12 };
                        let step = TAU / segments as f32;
                        for j in 0..segments {
                            let (a, b) = (ray(step * j as f32), ray(step * (j + 1) as f32));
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
        let blade = if mach { mach120::BLADE } else { 0xb8d0df };
        let chords = if detail { 5 } else { 4 };
        for i in 0..9 {
            let phase = seed + TAU * i as f32 / 9.;
            const SPANS: usize = 8;
            let mut grid = [[(V::default(), V::default()); 6]; SPANS + 1];
            for (j, row) in grid.iter_mut().enumerate() {
                let f = j as f32 / SPANS as f32;
                let t = f * (1.32 - 0.32 * f);
                // A compact motor, deeper blade root and wider swept chord
                // distinguish the 30 mm impeller from the other assemblies.
                let (root, span, chord, sweep_a, sweep_b, twist) = if mach {
                    (0.268, 0.635, 0.50, 0.59, 0.13, 0.26)
                } else {
                    (0.284, 0.618, 0.41, 0.46, 0.06, 0.33)
                };
                let width = chord + 0.17 * t;
                let pitch = 1.07 - twist * t;
                let sweep = hand * (sweep_a * t * t - sweep_b * t);
                // Equal chord steps reduce the longest facet around the tip.
                for (step, vertex) in row[..=chords].iter_mut().enumerate() {
                    let k = step as f32 / chords as f32 - 0.5;
                    let radius = r * (root + span * t - 0.072 * k * k * t.powi(5));
                    let radial = ray(phase + sweep - k * width);
                    let tangent = n.cross(radial);
                    let height = hand * h * (-k * pitch + 0.105 * (1. - 4. * k * k));
                    let dt = radial * (r * (span - 0.36 * k * k * t.powi(4)))
                        + tangent * (radius * (hand * (2. * sweep_a * t - sweep_b) - 0.17 * k))
                        + n * (hand * h * twist * k);
                    let dk = radial * (-0.144 * r * k * t.powi(5))
                        - tangent * (radius * width)
                        - n * (hand * h * (pitch + 0.84 * k));
                    *vertex = (center + radial * radius + n * height, dt.cross(dk).unit());
                }
            }
            for rows in grid.windows(2) {
                for (a, b) in rows[0][..=chords].windows(2).zip(rows[1].windows(2)) {
                    self.smooth_quad(blade, [a[0], b[0], b[1], a[1]]);
                    // The close-up includes the return face of the moulding.
                    if mach && detail {
                        let back = |(p, normal): (V, V)| (p - n * (hand * 0.68), normal * -1.);
                        self.smooth_quad(blade, [a[1], b[1], b[0], a[0]].map(back));
                    }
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
                    self.smooth_quad(blade, [(a, na), (b, nb), (b - bevel, nb), (a - bevel, na)]);
                    na = nb;
                }
            };
            if mach && detail {
                rim(&grid.map(|row| row[chords].0));
            }
            rim(&grid.map(|row| row[0].0));
            rim(&grid[SPANS].map(|p| p.0)[..=chords]);
        }
        if mach {
            // A small eccentric facet spins with the drive, behind the clear
            // cover. The twelve copper windings and rear switch stay fixed.
            self.plane(DARK, center + n * 11.82 + u * 1.5, u * 0.66, v * 0.38);
        } else {
            // The enamel on the front cap turns with the impeller. The surface
            // underneath is rotationally symmetric and stays in the static layer.
            let front = center + n * (cap_height + 0.06);
            for d in [-1., 1.] {
                self.plane(
                    if reverse { 0x5678b5 } else { 0x008d82 },
                    front + u * (d * r * 0.044),
                    (u + v * 0.24) * (r * 0.024),
                    (v - u * 0.24) * (r * 0.085),
                );
            }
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
    fn mach120_keeps_the_stationary_windings_behind_the_window() {
        for slot in FanSlot::ORDER {
            let mut layout = FanLayout::default();
            layout.positions[slot as usize].installed = true;
            let mesh = Mesh::drive_preview(layout, Drive::Header(slot as usize));
            let axis = mesh.rotors[0].axis;
            let mut copper = 0;
            let mut glass = 0;
            for face in &mesh.faces {
                match face.color {
                    mach120::COPPER => {
                        assert!(face.rotor.is_none());
                        assert!(face.vertices.into_iter().all(|p| axis.dot(p) < 11.));
                        copper += 1;
                    }
                    mach120::LENS => {
                        assert!(face.rotor.is_none());
                        assert!(face.vertices.into_iter().all(|p| axis.dot(p) > 12.));
                        glass += 1;
                    }
                    mach120::BLADE => assert_eq!(face.rotor, Some(0)),
                    _ => {}
                }
            }
            assert_eq!(copper, 2 * 12);
            assert!(glass > 0);
            assert_eq!(mesh.rotors.len(), 1);
            assert!(mesh.faces.capacity() < 6000 && mesh.vertex_normals.capacity() <= 3100);
        }
        let layout = FanLayout {
            side: SideSize::Mm140,
            ..Default::default()
        };
        for drive in [
            Drive::Header(FanSlot::SideUpper as usize),
            Drive::Cpu,
            Drive::Psu,
            Drive::Gpu(0),
        ] {
            let mesh = Mesh::drive_preview(layout, drive);
            assert!(
                mesh.faces
                    .iter()
                    .all(|f| !matches!(f.color, mach120::LENS | mach120::BLADE | mach120::COPPER))
            );
        }
    }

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
                    for detail in [Detail::Overview, Detail::Full] {
                        let mesh = Mesh::fan_preview_detail(layout, slot, detail);
                        let r = f32::from(layout.diameter(slot)) / 2.;
                        let mut mark = false;
                        let mut tip = 0_f32;
                        for f in &mesh.faces {
                            for (p, n) in f.vertices.into_iter().zip(mesh.normals(f)) {
                                assert!(n.dot(f.normal) > 0.75, "{n:?} {:?}", f.normal);
                                assert!((n.dot(n) - 1.).abs() < 1e-4);
                                assert!(
                                    p.0.abs().max(p.1.abs()) <= r + 1e-4
                                        && p.2.abs()
                                            <= f32::from(layout.thickness(slot)) * 0.5 + 0.001
                                );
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
    }

    #[test]
    fn focused_frames_leave_four_bores_open_without_changing_the_drive() {
        let slot = FanSlot::SideUpper;
        for (side, bolt) in [(SideSize::Mm120, 52.5), (SideSize::Mm140, 62.25)] {
            let layout = FanLayout {
                side,
                ..Default::default()
            };
            let base = Mesh::fan_preview(layout, slot);
            let near = Mesh::fan_preview_detail(layout, slot, Detail::Focus(Part::Side));
            let extra = near.faces.len() - base.faces.len();
            println!(
                "Fan {} mm, +{extra} triangles, {} smooth",
                layout.diameter(slot),
                near.vertex_normals.len()
            );
            // 120 mm close-ups include the back of each blade, copper
            // winding turns and a higher resolution motor well.
            let budget = if side == SideSize::Mm120 { 2850 } else { 1200 };
            assert!((1..=budget).contains(&extra));
            assert_eq!(near.rotors.len(), 1);
            assert_eq!(near.rotors[0].drive, base.rotors[0].drive);
            assert!(near.rotors[0].axis.dot(base.rotors[0].axis) > 0.999);
            // A ray through each mounting axis must miss all triangles,
            // including the back face and the inner bevel.
            for x in [-bolt, bolt] {
                for y in [-bolt, bolt] {
                    let probe = V(x, y, 0.);
                    for f in &near.faces {
                        let [a, b, c] = f.vertices.map(|v| v - probe);
                        let signs = [a.cross(b).2, b.cross(c).2, c.cross(a).2];
                        if signs.iter().sum::<f32>().abs() > 0.001 {
                            assert!(
                                signs.iter().any(|&s| s < 0.) && signs.iter().any(|&s| s > 0.),
                                "{probe:?} blocked by {f:?}"
                            );
                        }
                    }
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
