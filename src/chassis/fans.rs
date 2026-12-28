use super::{DARK, Drive, EDGE, FanLayout, FanSlot, MINT, Mesh, Part, SILVER, TAU, V, WHITE, X, Y};

impl Mesh {
    // +Z in the editor always points into the case. The actual assembly uses
    // a different pair of in-plane axes at the top, side and bottom.
    pub fn fan_preview(layout: FanLayout, slot: FanSlot) -> Self {
        let mut mesh = Self {
            layout,
            ..Default::default()
        };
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
        let edge = |q: V| {
            let (x, y) = (q.dot(u).abs(), q.dot(v).abs());
            q * (1. / x.max(y).max((x + y) / 1.87))
        };
        // Chamfered corner pads, a stepped wall and a rolled inlet lip.
        for i in 0..64 {
            let (a, b) = (ray(TAU * i as f32 / 64.), ray(TAU * (i + 1) as f32 / 64.));
            let (s, t) = (edge(a), edge(b));
            for (p, q, z1, z2, c) in [
                (s, t, -h + 1.9, h - 1.9, SILVER),
                (a * 0.918, b * 0.918, -h + 1.9, h - 1.9, EDGE),
                (a * 0.293, b * 0.293, -h * 0.75, h * 0.72, SILVER),
            ] {
                self.quad(c, at(p, z1), at(q, z1), at(q, z2), at(p, z2));
            }
            for side in [-1., 1.] {
                let lip = side * (h - 0.6);
                let shoulder = side * (h - 1.9);
                let cap = side * h * 0.83;
                self.quad(
                    WHITE,
                    at(s, shoulder),
                    at(t, shoulder),
                    at(t * 0.986, lip),
                    at(s * 0.986, lip),
                );
                self.quad(
                    WHITE,
                    at(s * 0.986, lip),
                    at(t * 0.986, lip),
                    at(b * 0.949, lip),
                    at(a * 0.949, lip),
                );
                self.quad(
                    0xb0d5dc,
                    at(a * 0.949, lip),
                    at(b * 0.949, lip),
                    at(b * 0.918, shoulder),
                    at(a * 0.918, shoulder),
                );
                let motor = if side > 0. { h * 0.72 } else { -h * 0.75 };
                self.quad(
                    EDGE,
                    at(a * 0.293, motor),
                    at(b * 0.293, motor),
                    at(b * 0.254, cap),
                    at(a * 0.254, cap),
                );
                self.quad(
                    if side > 0. { WHITE } else { DARK },
                    at(V::default(), cap),
                    at(a * 0.254, cap),
                    at(b * 0.254, cap),
                    at(V::default(), cap),
                );
            }
        }
        // Open-side enamel mark and a small stationary motor label on the back.
        let front = center + n * (h * 0.83 + 0.06);
        for d in [-1., 1.] {
            self.plane(
                if reverse { 0x5678b5 } else { 0x008d82 },
                front + u * (d * r * 0.044),
                (u + v * 0.24) * (r * 0.024),
                (v - u * 0.24) * (r * 0.085),
            );
        }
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

        // Invert axial pitch and sweep for reverse blades. Keep the open face,
        // frame, tachometer and hub stationary when changing blade type.
        let start = self.faces.len();
        let hand = if reverse { -1. } else { 1. };
        for i in 0..9 {
            let phase = seed + TAU * i as f32 / 9.;
            let blade = |t: f32, k: f32| {
                let d = 0.284 + 0.618 * t - 0.038 * (k - 0.52).powi(2) * t.powi(4);
                let theta =
                    phase + hand * (0.46 * t * t - 0.06 * t) - (k - 0.5) * (0.41 + 0.17 * t);
                let pitch = (0.5 - k) * (1.07 - 0.33 * t) + 0.105 * (1. - (2. * k - 1.).powi(2));
                ray(theta) * (d * r) + n * (hand * h * pitch)
            };
            // Sample the same tangents on both sides of every shared edge.
            // Use blade-local coordinates for derivatives to avoid loss of precision.
            let grid: [[(V, V); 5]; 10] = std::array::from_fn(|j| {
                let t = j as f32 / 9.;
                [0., 0.08, 0.46, 0.92, 1.].map(|k| {
                    let dt = blade(t + 0.005, k) - blade(t - 0.005, k);
                    let dk = blade(t, k + 0.005) - blade(t, k - 0.005);
                    (center + blade(t, k), dt.cross(dk).unit())
                })
            });
            for rows in grid.windows(2) {
                for (k, col) in [0xd1e4ec, 0xb8d0df, 0xb8d0df, 0x93afc4]
                    .into_iter()
                    .enumerate()
                {
                    let [(a, na), (b, nb), (c, nc), (d, nd)] =
                        [rows[0][k], rows[1][k], rows[1][k + 1], rows[0][k + 1]];
                    let first = self.faces.len();
                    self.quad(col, a, b, c, d);
                    for (face, normals) in self.faces[first..]
                        .iter_mut()
                        .zip([[na, nb, nc], [nc, nd, na]])
                    {
                        face.smooth = Some(self.vertex_normals.len());
                        self.vertex_normals.push(normals);
                    }
                }
                let (a, b) = (rows[0][0].0, rows[1][0].0);
                let bevel = n * (0.68 * hand);
                self.quad(WHITE, a, b, b - bevel, a - bevel);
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
