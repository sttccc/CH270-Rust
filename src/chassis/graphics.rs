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
                self.screw(V(x, y, -1.3));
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
                    self.plane(GOLD, p, u * 0.65, v * 0.83);
                    self.plane(GRAPHITE, p + Z * 0.1, u * 0.68, v * 0.42);
                }
            }
        }
        self.zone = Some(Zone::Gpu);
        self.shell(SILVER, CORE - Z * 0.6, V(20., 18., 1.3), 0.7);
        self.shell(0x4d89a8, CORE + Z * 0.2, V(18.5, 16.5, 0.5), 0.6);
        for i in 0..5 {
            self.plane(
                0x83c4ce,
                CORE + V(-7. + i as f32 * 3.5, 0., 0.52),
                X * 0.24,
                Y * 7.5,
            );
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
    }

    fn graphics_power(&mut self) {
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
                    self.plane(SILVER, p + V(11., side * 4.6, 0.6), X * 3., Y * 0.4);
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
                    self.plane(
                        SILVER,
                        V(x + k as f32 * 1.15, y + s * 5., 1.3),
                        X * 0.32,
                        Y * 1.,
                    );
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
        self.shell(BLACK, POWER - Z * 5., V(20., 16., 10.4), 0.7);
        for i in 0..4 {
            let x = 69. + 4.6 * i as f32;
            self.block(EDGE, V(x, 43., 11.45), V(2.9, 5., 0.5));
            for z in [3.4, 8.1] {
                self.plane(EDGE, V(x, 53.1, z), X * 1.75, Z * 1.7);
                self.plane(BLACK, V(x, 53.2, z), X * 1.4, Z * 1.4);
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
        // White backplate, open tail and three individually driven 90 mm fans.
        self.block(WHITE, p(-2., -57., -7.5), V(2.5, 212., 120.));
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
            self.block(WHITE, p(25., y, -7.5), V(43., 7., 119.));
        }
        for (i, y) in [83., -13.75, -110.5].into_iter().enumerate() {
            self.fan(p(37.5, y, -7.5), Y, Z, (90., 17.8), y * 0.01, Drive::Gpu(i));
        }
        for z in [-60., 45.] {
            self.block(WHITE, p(38., -13.75, z), V(17., 296., 15.));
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
}
