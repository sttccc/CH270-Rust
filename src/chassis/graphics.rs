//! iGame RTX 5060 Ti Ultra Z OC 8 GB reference model. The cooler has a
//! nominal 300.5 x 120 x 50 envelope. The board outline, component positions
//! and phase banks are illustrative, not a manufacturing drawing.
use super::{
    BLACK, DARK, Drive, EDGE, ICE, LILAC, MINT, Mesh, Part, SILVER, V, WHITE, X, Y, Z, Zone, board,
};

const MASK: u32 = 0x192f42;
const TRACE: u32 = 0x375668;
const GOLD: u32 = 0xebb870;
const GRAPHITE: u32 = 0x243442;
const NICKEL: u32 = 0xb4c8d1;
const CHIP: u32 = 0x10212e;
pub const CENTER: V = V(board::PCIE_X, -69., -10.5);
pub const COOLER: V = V(board::PCIE_X + 38., -13.75, -7.5);
/// Sensor order follows the installed card from top to bottom. After rolling
/// the output bracket to the left this becomes right to left on screen.
pub const FAN_CENTERS: [V; 3] = [
    V(board::PCIE_X + 37.5, 83., -7.5),
    V(board::PCIE_X + 37.5, -13.75, -7.5),
    V(board::PCIE_X + 37.5, -110.5, -7.5),
];
/// Pivot at the centre of the assembled 50 mm deep cooler, rather than at
/// the shorter PCB. Keep camera rotation centred as the back becomes visible.
pub const ASSEMBLY: V = V(board::PCIE_X + 21.6, COOLER.1, COOLER.2);
const CORE: V = V(0., -1., 4.4);
const MEMORY: [V; 4] = [
    V(-12., 29., 2.7),
    V(10., 29., 2.7),
    V(-31., 10., 2.7),
    V(-31., -12., 2.7),
];
const POWER: V = V(76., 45., 11.);
const BUS: V = V(-35., -59., 1.);

// Local X runs from the output bracket towards the nose, Y from PCIe to
// the power connector and Z out of the PCB towards the fans.
fn orient(v: V) -> V {
    V(v.2, v.0, v.1)
}
pub fn landmarks() -> [V; 4] {
    [MEMORY[0], POWER, BUS, CORE].map(|p| CENTER + orient(p))
}
pub fn cooler_landmarks() -> [V; 4] {
    // The fourth marker represents the whole card. Anchor to the lower
    // rail rather than assigning the reading to any individual fan.
    let [a, b, c] = FAN_CENTERS.map(|p| p + X * 8.);
    [a, b, c, V(board::PCIE_X + 46.5, COOLER.1, -60.)]
}

impl Mesh {
    pub(super) fn gpu(&mut self) {
        self.part = Part::GpuPcb;
        let start = self.faces.len();
        self.graphics_board();
        for f in &mut self.faces[start..] {
            f.vertices = f.vertices.map(|v| CENTER + orient(v));
            f.normal = orient(f.normal);
        }
        self.part = Part::Gpu;
        self.graphics_cooler();
    }

    fn graphics_board(&mut self) {
        let detailed = self.detailed(Part::GpuPcb);
        self.shell(MASK, V::default(), V(189., 106., 1.6), 2.);
        // Gold contact fingers with a separate, keyed auxiliary section.
        for (x, n) in [(-58., 11), (-45., 72)] {
            let p = V(x + n as f32 * 0.5, -58.7, 0.);
            self.block(MASK, p, V(n as f32, 12., 1.5));
            for i in 0..n {
                for side in [-1., 1.] {
                    self.plane(
                        GOLD,
                        V(x + i as f32 + 0.5, -59.4, side * 0.85),
                        X * 0.36,
                        Y * 4.7,
                    );
                }
            }
        }
        self.shell(MASK, V(34., -56., 0.), V(10., 8., 1.6), 1.3);
        // Fine signal traces and matching silkscreen on the two faces.
        for direction in [-1., 1.] {
            let h = 0.85 * direction;
            for i in 0..22 {
                let t = i as f32;
                let a = V(-42. + t * 1.35, -52., h);
                let b = a + Y * (6. + t * 0.54);
                let c = b + V(16., 16., 0.);
                self.plane(TRACE, (a + b) * 0.5, X * 0.23, (b - a) * 0.5);
                self.plane(TRACE, (b + c) * 0.5, X * 0.3, (c - b) * 0.5);
                let q = V(-73., -13. + t * 1.12, h);
                self.plane(TRACE, q + X * 15., X * 15., Y * 0.2);
                self.plane(TRACE, q + V(35., 5., 0.), (X + Y) * 5., Y * 0.27);
            }
            for dy in [-49.5, 49.5] {
                self.plane(TRACE, V(1., dy, h), X * 87., Y * 0.3);
            }
            for x in [-88., -24., 24., 88.] {
                for y in [-46., 46.] {
                    self.shell(GOLD, V(x, y, h), V(5., 5., 0.28), 1.6);
                    self.shell(BLACK, V(x, y, h + direction * 0.18), V(3.2, 3.2, 0.2), 1.);
                }
            }
        }
        for x in [-23., 23.] {
            for y in [-23., 21.] {
                self.shell(NICKEL, V(x, y, 1.), V(5.8, 5.8, 0.4), 2.);
                self.shell(BLACK, V(x, y, 1.3), V(3.8, 3.8, 0.25), 1.4);
                if detailed {
                    // Rear clamp screws. The recess needs to face away from the die.
                    let p = V(x, y, -1.28);
                    self.shell(NICKEL, p, V(5.6, 5.6, 1.), 1.65);
                    self.shell(GRAPHITE, p - Z * 0.56, V(4.3, 4.3, 0.5), 1.25);
                    self.plane(BLACK, p - Z * 0.85, X * 1.32, Y * 0.29);
                    self.plane(BLACK, p - Z * 0.87, X * 0.29, Y * 1.32);
                } else {
                    self.screw(V(x, y, -1.3));
                }
            }
        }
        // Substrate, stiffener, micro passives and exposed silicon.
        self.shell(0x236858, V(0., -1., 1.55), V(39., 39., 1.5), 1.2);
        self.shell(NICKEL, V(0., -1., 2.45), V(37., 37., 0.6), 1.);
        self.shell(0x0f413f, V(0., -1., 2.9), V(34., 34., 0.5), 1.);
        for s in [-1., 1.] {
            for i in -5..=5 {
                let d = i as f32 * 2.6;
                for (u, v) in [(X, Y), (Y, X)] {
                    let p = V(0., -1., 3.25) + u * (s * 14.) + v * d;
                    if detailed {
                        self.block(GOLD, p + Z * 0.07, u * 1.2 + v * 1.6 + Z * 0.36);
                        self.block(GRAPHITE, p + Z * 0.18, u * 1.24 + v * 0.76 + Z * 0.35);
                    } else {
                        self.plane(GOLD, p, u * 0.65, v * 0.83);
                        self.plane(GRAPHITE, p + Z * 0.1, u * 0.68, v * 0.42);
                    }
                }
            }
        }
        self.zone = Some(Zone::Gpu);
        self.shell(SILVER, CORE - Z * 0.6, V(20., 18., 1.3), 0.7);
        self.shell(0x4d89a8, CORE + Z * 0.2, V(18.5, 16.5, 0.5), 0.6);
        if detailed {
            self.graphics_die();
        } else {
            for i in 0..5 {
                self.plane(
                    0x83c4ce,
                    CORE + V(-7. + i as f32 * 3.5, 0., 0.52),
                    X * 0.24,
                    Y * 7.5,
                );
            }
        }
        self.zone = None;
        // Four GDDR7 packages share ONE memory junction reading.
        for (i, p) in MEMORY.into_iter().enumerate() {
            let size = if i < 2 {
                V(16., 13., 2.)
            } else {
                V(13., 16., 2.)
            };
            self.shell(EDGE, p - Z * 1.7, V(size.0 + 1., size.1 + 1., 0.35), 0.6);
            self.zone = Some(Zone::Vram);
            self.shell(CHIP, p - Z * 0.8, size, 0.55);
            self.shell(
                0x475969,
                p + Z * 0.25,
                V(size.0 - 1.6, size.1 - 1.6, 0.25),
                0.3,
            );
            self.zone = None;
            for j in 0..3 {
                self.plane(
                    NICKEL,
                    p + V(-1., 2. - j as f32 * 1.65, 0.45),
                    X * (3.4 - j as f32 * 0.6),
                    Y * 0.25,
                );
            }
            self.plane(GOLD, p + V(4., -4., 0.48), X * 0.58, Y * 0.58);
        }
        self.graphics_power();
        self.graphics_io();
        if detailed {
            self.graphics_traces();
        }
    }

    // Mirrored patterns evoke the silicon visible through the polished die.
    // All of the patterns share the core temperature, including the edge seal.
    fn graphics_die(&mut self) {
        self.shell(0x28546b, CORE + Z * 0.49, V(17.74, 15.74, 0.13), 0.43);
        for side in [-1., 1.] {
            self.plane(
                0x9bced4,
                CORE + V(8.58 * side, 0., 0.58),
                X * 0.09,
                Y * 7.32,
            );
            self.plane(
                0x9bced4,
                CORE + V(0., 7.58 * side, 0.58),
                X * 8.22,
                Y * 0.09,
            );
            for col in -2..=2 {
                let x = col as f32 * 3.25;
                let p = CORE + V(x, 4.17 * side, 0.59);
                self.plane(0x518ca6, p, X * 1.49, Y * 2.99);
                for j in -3..=3 {
                    self.plane(
                        0x84bdcc,
                        p + V(-0.38, j as f32 * 0.78, 0.035),
                        X * 0.92,
                        Y * 0.21,
                    );
                }
                self.plane(0x325576, p + V(1., 0., 0.035), X * 0.24, Y * 2.77);
                self.plane(0x6dabbc, CORE + V(x, 0.51 * side, 0.6), X * 1.48, Y * 0.33);
            }
        }
    }

    fn graphics_traces(&mut self) {
        // Short masked lanes fan out towards the memory and power stages.
        // Draw them below the component pads, separate from the thermal zones.
        for s in [-1., 1.] {
            for i in 0..10 {
                let offset = i as f32 * 1.2;
                let x = s * (2.6 + offset);
                self.plane(TRACE, V(x, 20.6, 0.89), X * 0.18, Y * 2.1);
                let a = V(19.5, s * (2. + offset), 0.89);
                let b = a + X * (4.8 + offset * 0.36);
                let d = V(3., 3. * s, 0.);
                self.plane(TRACE, (a + b) * 0.5, (b - a) * 0.5, Y * 0.15);
                self.plane(TRACE, b + d * 0.5, d * 0.5, Y * 0.15);
                self.plane(NICKEL, b + d + Z * 0.035, X * 0.29, Y * 0.29);
            }
        }
        // Thin solder mask relief and bypass parts on the reverse of the BGA.
        self.shell(0x234757, V(0., -1., -0.88), V(35., 35., 0.18), 1.1);
        for i in -3..=3 {
            for j in -2..=2 {
                let p = V(i as f32 * 4.3, j as f32 * 5.1 - 1., -1.2);
                self.block(NICKEL, p, V(2.2, 3.4, 0.5));
                self.plane(GRAPHITE, p - Z * 0.29, X * 1.11, Y * 0.89);
            }
        }
    }

    fn graphics_power(&mut self) {
        let detailed = self.detailed(Part::GpuPcb);
        // VRM elements stay neutral. Neither GPU core nor CPU MOS readings
        // measure the temperature of these power stages.
        for (x, y, count) in [(45., -34., 6), (-61., 21., 2)] {
            for i in 0..count {
                let p = V(x, y + i as f32 * 12., 0.8);
                self.shell(0x637987, p + Z * 3.2, V(10., 10., 6.4), 1.);
                self.shell(NICKEL, p + Z * 6.55, V(9., 9., 0.4), 0.9);
                self.plane(EDGE, p + Z * 6.85, X * 2.7, Y * 0.55);
                self.shell(BLACK, p + V(11., 0., 1.), V(7., 8., 2.), 0.6);
                for side in [-1., 1.] {
                    if detailed {
                        for k in -2..=2 {
                            let lead = p + V(11. + k as f32 * 1.32, side * 4.32, 0.41);
                            self.block(NICKEL, lead, V(0.68, 1.45, 0.85));
                        }
                        self.plane(0x5b7788, p + V(11., side * 1.4, 2.05), X * 2.25, Y * 0.25);
                    } else {
                        self.plane(SILVER, p + V(11., side * 4.6, 0.6), X * 3., Y * 0.4);
                    }
                }
                let c = p - X * 10.;
                self.shell(GRAPHITE, c + Z * 3., V(6., 6., 6.), 1.85);
                self.shell(WHITE, c + Z * 6.1, V(5.6, 5.6, 0.35), 1.85);
                self.plane(0x619dc3, c + V(-1.4, 0., 6.34), X * 0.68, Y * 1.96);
            }
        }
        for (x, y) in [(75., -28.), (77., 15.), (-61., -31.), (3., -35.)] {
            self.shell(BLACK, V(x, y, 1.8), V(9., 9., 2.), 0.6);
            for k in -3..=3 {
                for s in [-1., 1.] {
                    let lead = V(x + k as f32 * 1.15, y + s * 5., 1.3);
                    if detailed {
                        self.block(NICKEL, lead, V(0.64, 2., 1.02));
                    } else {
                        self.plane(SILVER, lead, X * 0.32, Y * 1.);
                    }
                }
            }
        }
        for (x, y, cols, rows) in [
            (-40., 37., 5, 3),
            (4., 39., 7, 3),
            (66., -14., 5, 5),
            (-72., -21., 7, 2),
            (-16., -29., 8, 2),
            (12., -46., 6, 2),
            (65., 25., 6, 2),
            (-16., -45., 4, 3),
        ] {
            for ix in 0..cols {
                for iy in 0..rows {
                    let p = V(x + ix as f32 * 4.6, y + iy as f32 * 2.8, 1.18);
                    self.block(NICKEL, p, V(3.2, 1.5, 0.76));
                    self.plane(
                        if (ix + iy) % 3 == 0 { GOLD } else { GRAPHITE },
                        p + Z * 0.42,
                        X * 0.92,
                        Y * 0.78,
                    );
                    self.plane(EDGE, V(p.0, p.1, -0.92), X * 1.4, Y * 0.56);
                }
            }
        }
        if detailed {
            // Leave the eight sockets open towards +Y, with recessed contacts.
            self.shell(BLACK, V(76., 43., 6.), V(20., 12., 10.4), 0.7);
            for z in [1.35, 5.78, 10.72] {
                self.block(GRAPHITE, V(76., 50.9, z), V(20., 4.2, 0.93));
            }
            for k in 0..5 {
                self.block(
                    GRAPHITE,
                    V(66.7 + 4.6 * k as f32, 50.9, 6.),
                    V(1.1, 4.16, 9.1),
                );
            }
        } else {
            self.shell(BLACK, POWER - Z * 5., V(20., 16., 10.4), 0.7);
        }
        for i in 0..4 {
            let x = 69. + 4.6 * i as f32;
            self.block(EDGE, V(x, 43., 11.45), V(2.9, 5., 0.5));
            for z in [3.4, 8.1] {
                if detailed {
                    self.block(GOLD, V(x, 49.9, z), V(0.88, 2.1, 0.88));
                } else {
                    self.plane(EDGE, V(x, 53.1, z), X * 1.75, Z * 1.7);
                    self.plane(BLACK, V(x, 53.2, z), X * 1.4, Z * 1.4);
                }
            }
        }
        self.block(WHITE, V(81., -46., 3.), V(17., 6., 4.4));
        for i in 0..6 {
            self.plane(GOLD, V(75. + i as f32 * 2.4, -46., 5.3), X * 0.55, Y * 2.);
        }
    }

    fn graphics_io(&mut self) {
        self.block(SILVER, V(-95., 0., 11.), V(1., 112., 29.));
        for (i, y) in [-35., -12., 11., 34.].into_iter().enumerate() {
            self.shell(NICKEL, V(-85., y, 6.8), V(19., 17., 12.), 1.4);
            self.plane(BLACK, V(-95.6, y, 7.), Y * 7.2, Z * 3.);
            self.plane(
                if i == 0 { GOLD } else { EDGE },
                V(-95.7, y, 7.),
                Y * 5.6,
                Z * 0.7,
            );
            self.plane(EDGE, V(-85., y, 13.), X * 5., Y * 0.7);
            for j in -3..=3 {
                self.plane(
                    GRAPHITE,
                    V(-95.6, y + 2.5 * j as f32, 19.),
                    Y * 0.75,
                    Z * 3.6,
                );
            }
        }
    }

    fn graphics_cooler(&mut self) {
        let p = |x, y, z| V(board::PCIE_X + x, y, z);
        let detailed = self.detailed(Part::Gpu);
        // White backplate, open tail and three individually driven 90 mm fans.
        self.block(WHITE, p(-2., -57., -7.5), V(2.5, 212., 120.));
        if detailed {
            for y in [-153., -84., 38.] {
                for z in [-57., 42.] {
                    let screw = p(-3.31, y, z);
                    self.plane(EDGE, screw, Y * 2.32, Z * 2.32);
                    self.plane(DARK, screw - X * 0.06, Y * 1.55, Z * 0.4);
                }
            }
            for sign in [-1., 1.] {
                let seam = p(-3.31, -57., -7.5 + sign * 40.);
                self.plane(SILVER, seam, Y * 88., (Z + Y) * 0.51);
                for i in 0..9 {
                    let slot = p(-3.32, -21. + i as f32 * 6., -7.5 + sign * 20.);
                    self.plane(EDGE, slot, Y * 1.65, Z * 13. + Y * 5.);
                    self.plane(DARK, slot - X * 0.06, Y * 1.14, Z * 12. + Y * 4.6);
                }
            }
        }
        for z in [-62., 47.] {
            self.block(SILVER, p(-2., 92., z), V(2.5, 88., 10.));
        }
        for i in 0..7 {
            let y = 55. + i as f32 * 11.5;
            self.rod(WHITE, p(-2., y, -57.), p(-2., y + 9., 42.), 1.55);
        }
        self.block(DARK, p(17., -36., -8.), V(15., 243., 106.));
        for z in [-39., -18., 3., 24.] {
            self.rod(SILVER, p(13., -157., z), p(13., 132., z), 3.);
        }
        // Confine the overview temperature cue to the fin stack.
        self.zone = Some(Zone::Gpu);
        for i in 0..88 {
            self.block(
                EDGE,
                p(20., -157. + i as f32 * 3.3, -7.5),
                V(18., 1.45, 109.),
            );
        }
        self.zone = None;
        for y in [-160.5, 133.] {
            let width = if detailed { 120. } else { 119. };
            self.block(WHITE, p(25., y, -7.5), V(43., 7., width));
        }
        for (i, center) in FAN_CENTERS.into_iter().enumerate() {
            self.fan(center, Y, Z, (90., 17.8), center.1 * 0.01, Drive::Gpu(i));
        }
        for z in [-60., 45.] {
            if detailed {
                self.graphics_rail(p(38., -13.75, z));
            } else {
                self.block(WHITE, p(38., -13.75, z), V(17., 296., 15.));
            }
            // Raise the light guide just above the shroud. A flush face at
            // x = 46.5 mm fights the white panel when the camera rotates.
            self.block(LILAC, p(45.12, -13.75, z), V(3., 276., 3.));
        }
        for y in [-62., 34.] {
            self.block(WHITE, p(38., y, -7.5), V(17., 7., 90.));
            self.rod(WHITE, p(3., y - 14., 48.), p(39., y + 12., 48.), 4.);
            self.rod(LILAC, p(4., y - 14., 51.5), p(39., y + 12., 51.5), 1.);
        }
        for i in 0..5 {
            self.rod(
                if i == 0 { MINT } else { ICE },
                p(13., 74. + i as f32 * 8., 50.),
                p(27., 82. + i as f32 * 8., 50.),
                1.1,
            );
        }
    }

    fn graphics_rail(&mut self, p: V) {
        // Fold the outer shell around each side of the 90 mm fan openings.
        // End caps meet the two white crossbars, rather than sharing a face.
        let edge = [
            (-8.5, -6.),
            (-7., -7.5),
            (6.4, -7.5),
            (8.5, -5.4),
            (8.5, 5.4),
            (6.4, 7.5),
            (-7., 7.5),
            (-8.5, 6.),
        ]
        .map(|(x, z)| p + V(x, 0., z));
        let span = Y * 143.25;
        for i in 0..edge.len() {
            let a = edge[i];
            let b = edge[(i + 1) % edge.len()];
            let c = if i % 2 == 0 { SILVER } else { WHITE };
            self.quad(c, a - span, a + span, b + span, b - span);
        }
        let out = Z * p.2.signum();
        for fan in [-96.75, 0., 96.75] {
            let centre = p + Y * fan;
            // Negative space between the stamped louvers and a contrasting
            // lip. The front inlays stop short of the central light guide.
            for i in -5..=5 {
                let louver = centre + Y * (i as f32 * 5.7) + out * 7.56;
                let skew = X * 4.8 + Y * 2.7;
                self.plane(EDGE, louver, skew, Y * 1.58);
                self.plane(DARK, louver + out * 0.055, skew * 0.91, Y * 1.1);
                self.quad(
                    SILVER,
                    louver - skew - Y * 1.58,
                    louver + skew - Y * 1.58,
                    louver + skew - Y * 0.93 + out * 0.26,
                    louver - skew - Y * 0.93 + out * 0.26,
                );
            }
            for side in [-1., 1.] {
                let trim = centre + X * 8.55 + out * (3.5 * side);
                self.plane(SILVER, trim, Y * 28., (out + Y * 1.35) * 1.13);
                for i in 0..3 {
                    let slash = trim + Y * ((32. + i as f32 * 4.) * side);
                    self.plane(EDGE, slash, Y * 0.95, (out + Y * 1.35) * 1.13);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chassis::Detail;

    #[test]
    fn pcb_detail_preserves_thermal_footprints_and_output_orientation() {
        let mut overview = Mesh::default();
        overview.gpu();
        let mut close = Mesh {
            detail: Detail::Focus(Part::GpuPcb),
            ..Mesh::default()
        };
        close.gpu();
        let pcb_faces = |mesh: &Mesh| mesh.faces.iter().filter(|f| f.part == Part::GpuPcb).count();
        let extra = pcb_faces(&close) - pcb_faces(&overview);
        println!("GPU PCB +{extra} triangles");
        assert!((1..=4000).contains(&extra));
        let mut vram = [false; 4];
        let mut core = false;
        let mut bracket = false;
        for f in close.faces.iter().filter(|f| f.part == Part::GpuPcb) {
            for p in f.vertices {
                let d = p - CENTER;
                bracket |= d.1 < -95.5;
                match f.zone {
                    None => {}
                    Some(Zone::Gpu) => {
                        let v = d - orient(CORE);
                        assert!(v.1.abs() <= 10.01 && v.2.abs() <= 9.01);
                        core = true;
                    }
                    Some(Zone::Vram) => {
                        let i = MEMORY
                            .iter()
                            .position(|&m| {
                                let v = d - orient(m);
                                v.1.abs().max(v.2.abs()) <= 8.01
                            })
                            .expect("VRAM face outside a memory package");
                        vram[i] = true;
                    }
                    Some(zone) => panic!("unexpected GPU sensor {zone:?}"),
                }
            }
        }
        assert!(bracket && core && vram.into_iter().all(|present| present));
    }
}
