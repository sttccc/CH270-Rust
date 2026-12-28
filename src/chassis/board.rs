//! MSI MPG B850M EDGE TI MAX WIFI (MS-7E92), positions approximated from
//! the component drawings on pages 27–28 of the MSI manual. Dimensions in mm.
//! The board is turned 90° CCW as seen through the glass. For points measured
//! from the manual's upper left, down maps to +X and right to +Y. Mirror the
//! rear-view drawing first. The I/O panel therefore faces -Y.
use super::{BLACK, DARK, EDGE, ICE, LILAC, MINT, Mesh, Part, SILVER, V, WHITE, X, Y, Z, Zone};

const SIDE: f32 = 243.84;
const LEFT: f32 = -110.;
const BOTTOM: f32 = -181.;
const FRONT: f32 = -88.;
const BACK: f32 = FRONT - 1.6;
const CERAMIC: u32 = 0xd3dae1;
const TITANIUM: u32 = 0x91a7bd;
const GOLD: u32 = 0xd8ad65;

const fn at(right: f32, down: f32) -> V {
    V(LEFT + down, BOTTOM + right, FRONT)
}
pub const CENTER: V = at(SIDE * 0.5, SIDE * 0.5);
pub(super) const SOCKET: V = at(130., 81.);
pub const PCIE_X: f32 = at(0., 162.5).0;
pub const CHIPSET: V = at(192., 200.);
pub const IO: V = at(0., 77.);
const DIMMS: [f32; 4] = [186., 195., 204., 213.5];
// Connector ends. These are physical slots, independent of OS disk order.
const SLOTS: [V; 4] = [
    at(123., 181.),
    at(123., 206.),
    at(123., 231.),
    V(LEFT + 204., BOTTOM + (SIDE - 108.), BACK),
];
pub const FRONT_M2: [V; 3] = [
    module_center(SLOTS[0]),
    module_center(SLOTS[1]),
    module_center(SLOTS[2]),
];
pub const REAR_M2: V = module_center(SLOTS[3]);
const fn module_center(slot: V) -> V {
    V(
        slot.0,
        slot.1 - 40.,
        if slot.2 == BACK {
            BACK - 0.15
        } else {
            FRONT + 11.
        },
    )
}

impl Mesh {
    pub(super) fn board(&mut self) {
        self.part = Part::Board;
        self.shell(CERAMIC, CENTER - Z * 0.8, V(SIDE, SIDE, 1.6), 1.5);

        // Mounting collars and traces on both sides of the white PCB.
        for x in [-103., 48., 126.] {
            for y in [-174., -28., 56.] {
                self.shell(TITANIUM, V(x, y, FRONT + 0.15), V(6., 6., 0.3), 2.);
                self.screw(V(x, y, FRONT + 0.7));
                self.shell(DARK, V(x, y, BACK - 0.1), V(5., 5., 0.2), 1.6);
            }
        }
        for i in 0..16 {
            let u = i as f32 * 1.65;
            let p = V(7. + u, -62. + u, BACK - 0.08);
            self.plane(SILVER, p - X * 21., X * 21., Y * 0.35);
            self.plane(SILVER, p + V(10., -10., 0.), (X - Y) * 10., Y * 0.4);
            self.plane(SILVER, p + V(20., -51., 0.), X * 0.32, Y * 31.);
            self.plane(
                EDGE,
                V(-34., -18. + i as f32 * 0.96, FRONT + 0.1),
                X * 26.,
                Y * 0.22,
            );
        }
        // Solder tails of the DIMMs and reinforced expansion slot on the rear.
        for (pos, u, v) in
            DIMMS
                .map(|y| (at(y, 82.), X, Y))
                .into_iter()
                .chain([(V(PCIE_X, -96., FRONT), Y, X)])
        {
            for i in -21..=21 {
                for side in [-1., 1.] {
                    self.plane(
                        TITANIUM,
                        pos + u * (i as f32 * 3.) + v * (side * 1.6) - Z * 1.7,
                        u * 0.56,
                        v * 0.9,
                    );
                }
            }
        }
        self.socket_and_power();
        self.surface_details();
        self.io_panel();
        self.edge_connectors();
        self.expansion();
        self.dimm_bank();
    }

    fn surface_details(&mut self) {
        // Small SMD banks in the exposed areas of the PCB and under the socket.
        for (start, columns, rows, sign) in [
            (V(25., -111., FRONT), 4, 6, 1.),
            (V(26., -63., FRONT), 3, 5, 1.),
            (V(68., -172., FRONT), 9, 3, 1.),
            (V(-101., -104., BACK), 4, 12, -1.),
            (V(-66., -116., BACK), 16, 3, -1.),
            (V(73., -2., BACK), 7, 6, -1.),
            (V(111., -75., BACK), 3, 10, -1.),
            (V(-45., -65., BACK - 4.3), 7, 8, -1.),
        ] {
            for i in 0..columns {
                for j in 0..rows {
                    if (i + 2 * j) % 7 == 0 {
                        continue;
                    }
                    let p = start + V(i as f32 * 5.2, j as f32 * 3.8, sign * 0.25);
                    self.plane(WHITE, p, X * 1.95, Y * 0.8);
                    self.plane(
                        if (i + j) % 3 == 0 { DARK } else { EDGE },
                        p + Z * (sign * 0.08),
                        X * 1.2,
                        Y * 0.85,
                    );
                }
            }
        }
        // Solder pads behind the rear I/O banks and ATX power socket.
        for (p, n, rows) in [(IO + Y * 14., 26, 3), (at(236., 96.), 12, 2)] {
            for i in 0..n {
                for j in 0..rows {
                    let c = p + V(
                        (i as f32 - (n - 1) as f32 * 0.5) * 4.3,
                        4.2 * j as f32,
                        -1.82,
                    );
                    self.plane(EDGE, c, X * 1.15, Y * 1.15);
                    self.plane(WHITE, c - Z * 0.1, X * 0.55, Y * 0.55);
                }
            }
        }
    }

    fn socket_and_power(&mut self) {
        let p = SOCKET;
        // AM5 retention frame and rear reinforcement plate.
        self.shell(TITANIUM, p - Z * 3., V(96., 70., 2.8), 8.);
        self.shell(DARK, p - Z * 4.6, V(55., 49., 1.), 4.);
        self.shell(TITANIUM, p - Z * 5.2, V(41., 36., 0.6), 3.);
        self.shell(DARK, p + Z * 2.4, V(61., 61., 4.8), 3.);
        self.shell(SILVER, p + Z * 5.6, V(57., 56., 1.6), 3.);
        self.shell(BLACK, p + Z * 6.6, V(45., 45., 0.6), 2.);
        self.shell(WHITE, p + Z * 7.6, V(39., 39., 1.6), 4.);
        // Recesses along the edges of the AM5 heat spreader.
        for side in [-1., 1.] {
            for d in [-10., 0., 10.] {
                for (u, v) in [(X, Y), (Y, X)] {
                    let cut = p + u * (side * 17.9) + v * d + Z * 8.5;
                    self.plane(DARK, cut, u * 1.65, v * 2.4);
                    self.plane(GOLD, cut + Z * 0.1, u * 0.55, v * 1.5);
                }
            }
        }
        self.rod(EDGE, p + V(-27., 31., 6.), p + V(29., 31., 6.), 1.2);
        for dx in [-45., 45.] {
            self.shell(DARK, p + V(dx, 0., 4.), V(9., 63., 8.), 2.5);
            for dy in [-27., 27.] {
                self.screw(p + V(dx, dy, 8.5));
                self.shell(EDGE, p + V(dx, dy, 7.8), V(7., 7., 1.5), 2.);
                self.shell(WHITE, p + V(dx, dy, -4.9), V(6., 6., 1.), 2.);
                self.plane(DARK, p + V(dx, dy, -5.5), X * 1.8, Y * 0.38);
            }
        }

        self.zone = Some(Zone::Vrm);
        // VRM banks wrap around the left and bottom of the installed socket.
        for i in 0..9 {
            let d = i as f32 * 9.;
            for (pad, cap) in [
                (V(-87., -90. + d, FRONT), V(-80., -90. + d, FRONT)),
                (V(-65. + d, -98., FRONT), V(-65. + d, -90., FRONT)),
            ] {
                self.shell(DARK, pad + Z * 3., V(7., 7., 6.), 0.9);
                self.shell(WHITE, cap + Z * 3.8, V(5., 5., 7.6), 1.5);
                self.plane(TITANIUM, cap + Z * 7.7, X * 1.5, Y * 0.6);
            }
        }
        self.shell(TITANIUM, V(-100., -59., -77.), V(18., 105., 22.), 2.);
        for i in 0..15 {
            self.block(
                WHITE,
                V(-100., -106. + 6.8 * i as f32, -64.),
                V(17., 4.2, 5.),
            );
        }
        self.shell(EDGE, V(-23., -113., -79.), V(129., 21., 18.), 3.);
        for i in 0..24 {
            self.block(
                WHITE,
                V(-84. + i as f32 * 5.2, -113., -67.),
                V(3.4, 20., 6.),
            );
        }
        self.zone = None;
    }

    fn io_panel(&mut self) {
        // Port apertures are on the underside, not the glass-facing shroud.
        self.shell(SILVER, IO + V(0., 25., 14.), V(153., 50., 28.), 2.);
        self.shell(WHITE, IO + V(0., 29., 31.), V(153., 57., 6.), 4.);
        self.shell(CERAMIC, IO + V(13., 37., 34.4), V(121., 32., 0.8), 3.);
        for i in 0..7 {
            let p = IO + V(-55. + i as f32 * 7., 26., 35.);
            self.plane(TITANIUM, p, (X + Y) * 17., X * 1.6);
        }
        for x in [-70., 70.] {
            self.screw(IO + V(x, 7., 34.6));
        }
        self.plane(MINT, IO + V(35., 9., 34.2), X * 35., Y * 0.9);
        let panel = IO + V(0., -0.9, 17.);
        self.block(DARK, panel, V(154., 1.8, 34.));
        let mut jack = |x, z, w, h, color| {
            let p = panel + V(x, -1., z);
            self.plane(SILVER, p, X * (w + 0.65), Z * (h + 0.65));
            self.plane(BLACK, p - Y * 0.1, X * w, Z * h);
            self.plane(color, p - Y * 0.2, X * (w * 0.78), Z * (h * 0.4));
        };
        for z in [-12., -6.] {
            jack(-68., z, 2., 2., WHITE);
        }
        jack(-50., -10., 8., 3., TITANIUM);
        for x in [-28., -10., 32.] {
            jack(x, -11., 4.6, 1.75, WHITE);
            jack(x, -3., 6.2, 2.25, 0xf35348);
        }
        jack(-10., 4., 6.2, 2.25, 0xf35348);
        for z in [-11., -4., 3., 10.] {
            jack(10., z, 6.2, 2.25, 0x309bdd);
        }
        jack(32., 7., 7., 5.3, EDGE);
        for z in [-7., 8.] {
            jack(50., z, 3., 3., GOLD);
        }
        for z in [-11., 0., 10.] {
            jack(65., z, 3.5, 3.5, TITANIUM);
        }
    }

    fn edge_connectors(&mut self) {
        // Dual EPS at the left, 24-pin ATX and front USB at the top.
        for (p, columns, along, across) in [
            (at(50., 7.), 4, Y, X),
            (at(68., 7.), 4, Y, X),
            (at(236., 96.), 12, X, Y),
        ] {
            let extent = along * (columns as f32 * 4.2) + across * 9.;
            self.block(WHITE, p + Z * 6., extent + Z * 12.);
            for column in 0..columns {
                for row in [-1., 1.] {
                    let d = (column as f32 - (columns - 1) as f32 * 0.5) * 4.2;
                    self.plane(
                        DARK,
                        p + along * d + across * (row * 2.1) + Z * 12.1,
                        X * 1.55,
                        Y * 1.55,
                    );
                }
            }
        }
        for x in [-85., -74., -63., 24.] {
            self.block(WHITE, V(x, 55., -84.), V(8., 10., 8.));
            self.plane(DARK, V(x, 55., -79.9), X * 2.3, Y * 3.6);
        }
        self.shell(BLACK, V(-49., 51., -85.), V(14., 12., 6.), 1.);
        for x in [-52., -46.] {
            for y in [48., 51., 54.] {
                self.plane(EDGE, V(x, y, -81.9), X * 1.7, Y * 0.35);
            }
        }
        for x in [70., 79.] {
            self.block(WHITE, V(x, 55., -82.), V(8., 14., 12.));
            self.plane(DARK, V(x, 62.1, -82.), X * 2.5, Z * 4.5);
        }
        for y in [-158., -30., -10., 14., 38., 52.] {
            self.block(WHITE, V(128., y, -84.), V(7., 14., 8.));
            for dy in -2..=2 {
                self.plane(DARK, V(128., y + 2.6 * dy as f32, -79.9), X * 2.4, Y * 0.72);
            }
        }
    }

    fn expansion(&mut self) {
        let slot = V(PCIE_X, -85., FRONT);
        self.shell(EDGE, slot + Z * 5., V(10., 122., 10.), 1.6);
        self.block(WHITE, slot + Z * 11., V(8., 120., 3.));
        self.block(BLACK, slot + Z * 12.7, V(2.8, 88., 0.6));
        self.shell(WHITE, slot + V(0., 61., 13.), V(10., 11., 6.), 1.8);
        // The edge connector sits behind the main GPU PCB.
        self.part = Part::Gpu;
        self.block(GOLD, slot + Z * 17.5, V(2.6, 85., 10.));
        self.part = Part::Board;
        self.zone = Some(Zone::Chipset);
        let p = CHIPSET;
        self.shell(DARK, p + Z * 1.6, V(21., 21., 3.2), 1.);
        self.shell(EDGE, p + V(-1., -3., 5.), V(60., 75., 5.), 5.);
        self.shell(WHITE, p + V(-1., -3., 9.), V(59., 74., 3.), 5.);
        for i in 0..8 {
            self.plane(
                TITANIUM,
                p + V(-18. + i as f32 * 4.8, -22., 10.6),
                (X + Y) * 8.,
                X * 1.2,
            );
        }
        self.shell(CERAMIC, p + V(0., 7., 11.), V(47., 36., 1.), 3.);
        self.plane(MINT, p + V(0., 24., 11.6), X * 19., Y * 0.8);
        for dx in [-24., 22.] {
            self.screw(p + V(dx, 27., 11.1));
        }
        self.zone = None;

        // The three front sockets sit together under one removable M.2
        // Shield Frozr. Keep the shield with the board when exploding the case.
        self.part = Part::Storage;
        for pos in &SLOTS[..3] {
            self.block(DARK, *pos + Z * 2., V(21., 6., 4.));
            self.shell(SILVER, *pos + V(0., -40., 1.6), V(22., 80., 3.), 1.5);
            self.screw(*pos + V(0., -80., 3.6));
        }
        let cover = SLOTS[1] - Y * 41.;
        self.shell(EDGE, cover + Z * 6., V(74., 100., 4.), 4.);
        self.shell(WHITE, cover + Z * 9., V(73., 99., 3.), 5.);
        for x in [-25., 0., 25.] {
            let c = cover + X * x;
            self.shell(CERAMIC, c + Z * 10.7, V(21., 88., 0.4), 2.);
            for j in -2..=2 {
                self.plane(TITANIUM, c + V(j as f32 * 3.5, -14., 11.), X * 0.6, Y * 24.);
            }
            self.plane(EDGE, c + V(0., 33., 11.), X * 7., Y * 0.8);
        }
        self.block(DARK, cover + V(0., -51., 7.), V(23., 4., 6.));
        self.plane(MINT, cover + V(0., -51., 10.2), X * 8., Y * 0.7);

        // Expose the bare 2280 footprint on the back with its own connector
        // and screw, without implying that any particular disk is installed.
        let p = SLOTS[3];
        self.block(DARK, p - Z * 2.2, V(22., 7., 4.4));
        self.plane(GOLD, p - Z * 4.5, X * 9., Y * 0.8);
        self.plane(SILVER, p - Y * 41. - Z * 0.15, X * 11., Y * 39.);
        for dx in [-11., 11.] {
            self.plane(EDGE, p + V(dx, -41., -0.2), X * 0.52, Y * 39.);
        }
        self.shell(EDGE, p - Y * 80. - Z * 1.65, V(6., 6., 3.3), 1.8);
        self.plane(WHITE, p - Y * 80. - Z * 3.4, X * 1.7, Y * 0.4);
        self.part = Part::Board;
    }

    fn dimm_bank(&mut self) {
        for (i, y) in DIMMS.into_iter().enumerate() {
            let p = at(y, 82.);
            self.part = Part::Board;
            self.block(WHITE, p + Z * 5., V(141., 7., 10.));
            self.plane(DARK, p + Z * 10.1, X * 66., Y * 1.25);
            for dx in [-69., 69.] {
                self.block(TITANIUM, p + V(dx, 0., 8.), V(4., 7., 16.));
            }
            if i == 1 || i == 3 {
                self.part = Part::Memory;
                self.block(DARK, p + Z * 26., V(133., 7., 32.));
                self.shell(WHITE, p + Z * 43., V(134., 8., 5.), 2.);
                self.shell(EDGE, p + Z * 46., V(132., 8., 2.), 1.8);
                self.shell(
                    if i == 3 { ICE } else { LILAC },
                    p + Z * 48.,
                    V(125., 5., 2.),
                    1.4,
                );
                for dx in [-64., 64.] {
                    self.block(WHITE, p + V(dx, 0., 26.), V(5., 8., 31.));
                }
            }
        }
    }
}
