//! Millimetres. +Y up, +Z towards the glass, origin at the centre of
//! the 296 x 486 x 225 enclosure. Internal dimensions are visual estimates.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Part {
    #[default]
    Empty,
    Case,
    Board,
    Memory,
    Cpu,
    Gpu,
    Psu,
    Fan,
    Top,
    Side,
    Bottom,
    Display,
    Storage,
}
impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "总览",
            Self::Case => "CH270 机箱",
            Self::Board => "主板",
            Self::Memory => "内存模组",
            Self::Cpu => "CPU 处理器",
            Self::Gpu => "GPU 显卡",
            Self::Psu => "PSU 电源",
            Self::Fan => "散热风扇",
            Self::Top => "顶部风扇",
            Self::Side => "侧面风扇",
            Self::Bottom => "底部风扇",
            Self::Display => "数显底座",
            Self::Storage => "存储设备",
        }
    }
    /// Additional translation in the exploded view.
    pub fn shift(self) -> V {
        use Part::*;
        match self {
            Cpu => V(-83., -12., 104.),
            Fan => V(-83., -51., 104.),
            Psu => V(-38., 40., 34.),
            Memory => V(-37., 13., 78.),
            Gpu => V(113., 0., 39.),
            Top => V(0., 79., 0.),
            Side => V(-126., 0., 0.),
            Bottom => V(-15., -54., 0.),
            Display => V(0., -102., 0.),
            Board => V(0., 0., -56.),
            Storage => V(6., -38., 51.),
            _ => V::default(),
        }
    }
}
use std::{
    f32::consts::TAU,
    ops::{Add, Mul, Sub},
};

#[derive(Debug, Copy, Clone, Default)]
pub struct V(pub f32, pub f32, pub f32);
impl Add for V {
    type Output = V;
    fn add(self, b: V) -> V {
        V(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for V {
    type Output = V;
    fn sub(self, b: V) -> V {
        V(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, b: f32) -> V {
        V(self.0 * b, self.1 * b, self.2 * b)
    }
}
impl V {
    pub fn dot(self, b: V) -> f32 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    pub fn cross(self, b: V) -> V {
        V(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
    pub fn unit(self) -> V {
        self * self.dot(self).max(0.000001).sqrt().recip()
    }
}
// PQ650P stands with the IEC inlet at the top and the intake facing the
// glass. X is ATX width, Y is its length and Z is the complete thickness.
pub const PSU_CENTER: V = V(-43., 126., -64.);
pub const PSU_SIZE: V = V(150., 140., 86.);
const FAN_120: (f32, f32) = (120., 25.);
const FAN_Z: f32 = 41.;
pub const TOP_FANS: [V; 2] = [V(-58., 218.5, FAN_Z), V(62., 218.5, FAN_Z)];
pub const SIDE_FANS: [V; 2] = [V(-124., 124., FAN_Z), V(-124., -86., FAN_Z)];

const X: V = V(1., 0., 0.);
const Y: V = V(0., 1., 0.);
const Z: V = V(0., 0., 1.);

/// Channels 0, 1..3 and 4..8 drive CPU, GPU and case blades respectively.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Drive {
    Cpu,
    Gpu(usize),
    Header(usize),
}

impl Drive {
    pub fn channel(self) -> usize {
        match self {
            Self::Cpu => 0,
            Self::Gpu(i) => 1 + i,
            Self::Header(i) => 4 + i,
        }
    }
}

/// Thermal regions are separate from picking IDs. A VRAM surface belongs
/// to the same clickable and movable graphics card as the core heatsink.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum Zone {
    Cpu,
    Gpu,
    Vram,
    Vrm,
    Chipset,
    Memory,
}
pub const ZONES: usize = Zone::Memory as usize + 1;

#[derive(Debug, Copy, Clone)]
pub struct Rotor {
    pub center: V,
    pub axis: V,
    pub drive: Drive,
}

pub const ROTORS: usize = 9;

#[derive(Debug, Copy, Clone)]
pub struct Face {
    pub vertices: [V; 3],
    pub normal: V,
    pub color: u32,
    pub part: Part,
    pub zone: Option<Zone>,
    pub rotor: Option<u8>,
}
#[derive(Default)]
pub struct Mesh {
    pub faces: Vec<Face>,
    pub rotors: Vec<Rotor>,
    part: Part,
    zone: Option<Zone>,
}

const WHITE: u32 = 0xe4f0fa;
const SILVER: u32 = 0xacc2d4;
const EDGE: u32 = 0x7794b1;
const DARK: u32 = 0x344764;
const PCB: u32 = 0x1a2a43;
const BLACK: u32 = 0x101d30;
// High byte: zero = standard surface, FF = emissive, other = panel opacity.
const ICE: u32 = 0xff9ff5ff;
const MINT: u32 = 0xff36ffdd;
const LILAC: u32 = 0xffbeb2ff;

impl Mesh {
    fn quad(&mut self, c: u32, a: V, b: V, d: V, e: V) {
        for vertices in [[a, b, d], [d, e, a]] {
            let [p, q, r] = vertices;
            let n = (q - p).cross(r - p);
            if n.dot(n) > 0.00001 {
                self.faces.push(Face {
                    vertices,
                    normal: n.unit(),
                    color: c,
                    part: self.part,
                    zone: self.zone.or(match self.part {
                        Part::Cpu => Some(Zone::Cpu),
                        Part::Gpu => Some(Zone::Gpu),
                        Part::Memory => Some(Zone::Memory),
                        _ => None,
                    }),
                    rotor: None,
                })
            }
        }
    }
    fn plane(&mut self, c: u32, p: V, u: V, v: V) {
        self.quad(c, p - u - v, p + u - v, p + u + v, p - u + v);
    }
    fn block(&mut self, c: u32, p: V, size: V) {
        let (u, v, w) = (X * (size.0 * 0.5), Y * (size.1 * 0.5), Z * (size.2 * 0.5));
        for s in [-1., 1.] {
            self.plane(c, p + u * s, v, w);
            self.plane(c, p + v * s, w, u);
            self.plane(c, p + w * s, u, v);
        }
    }
    // Extrude a chamfered rectangle along the normal of its face.
    fn shell(&mut self, c: u32, p: V, size: V, r: f32) {
        let (a, b, d) = (size.0 * 0.5, size.1 * 0.5, Z * (size.2 * 0.5));
        let corners = [
            (-a + r, -b),
            (a - r, -b),
            (a, -b + r),
            (a, b - r),
            (a - r, b),
            (-a + r, b),
            (-a, b - r),
            (-a, -b + r),
        ];
        for i in 0..8 {
            let (x, y) = corners[i];
            let (u, v) = corners[(i + 1) % 8];
            let (l, k) = (p + V(x, y, 0.), p + V(u, v, 0.));
            self.quad(c, l - d, k - d, k + d, l + d);
            self.quad(c, p + d, l + d, k + d, p + d);
            self.quad(c, p - d, l - d, k - d, p - d);
        }
    }
    fn rod(&mut self, c: u32, p: V, end: V, r: f32) {
        let w = (end - p).unit();
        let u = w.cross(if w.1.abs() < 0.9 { Y } else { Z }).unit() * r;
        let v = w.cross(u);
        let ray = |i| {
            let (sin, cos) = (TAU * i as f32 / 8.).sin_cos();
            u * cos + v * sin
        };
        for i in 0..8 {
            let (a, b) = (ray(i), ray(i + 1));
            self.quad(c, p + a, end + a, end + b, p + b);
        }
    }
    fn screw(&mut self, p: V) {
        self.block(DARK, p, V(3.4, 3.4, 1.));
        self.plane(SILVER, p + Z * 0.6, X * 1.25, Y * 0.32);
    }

    fn fan(
        &mut self,
        center: V,
        u: V,
        v: V,
        (size, thickness): (f32, f32),
        seed: f32,
        drive: Option<Drive>,
    ) {
        let r = size * 0.5;
        let rim = (thickness * 0.5 - 0.4) / r;
        let n = u.cross(v);
        let at = |x: f32, y: f32, z: f32| center + (u * x + v * y + n * z) * r;
        let ray = |t: f32| u * t.cos() + v * t.sin();
        // Square outer frame, circular throat, glint on both rims.
        for i in 0..64 {
            let (a, b) = (ray(TAU * i as f32 / 64.), ray(TAU * (i + 1) as f32 / 64.));
            let edge = |q: V| q * (1. / q.dot(u).abs().max(q.dot(v).abs()));
            let (s, t) = (edge(a), edge(b));
            for (d, e, c) in [(a * 0.918, b * 0.918, EDGE), (s, t, SILVER)] {
                let at_z = |o: V, z| center + (o + n * z) * r;
                self.quad(c, at_z(d, -rim), at_z(e, -rim), at_z(e, rim), at_z(d, rim));
            }
            for side in [-1., 1.] {
                let cap = |o: V| center + (o + n * (side * rim)) * r;
                self.quad(WHITE, cap(a * 0.936), cap(b * 0.936), cap(t), cap(s));
                self.quad(
                    0xff89d7ef,
                    cap(a * 0.918),
                    cap(b * 0.918),
                    cap(b * 0.936),
                    cap(a * 0.936),
                );
                let hub = |o: V, z| center + (o + n * (side * z)) * r;
                self.quad(
                    DARK,
                    center,
                    hub(a * 0.293, 0.16),
                    hub(b * 0.293, 0.16),
                    center,
                );
                self.quad(
                    SILVER,
                    hub(a * 0.294, 0.16),
                    hub(b * 0.294, 0.16),
                    hub(b * 0.23, 0.18),
                    hub(a * 0.23, 0.18),
                );
                self.quad(
                    WHITE,
                    hub(V::default(), 0.18),
                    hub(a * 0.23, 0.18),
                    hub(b * 0.23, 0.18),
                    hub(V::default(), 0.18),
                );
                self.quad(
                    EDGE,
                    hub(a * 0.294, 0.),
                    hub(b * 0.294, 0.),
                    hub(b * 0.294, 0.16),
                    hub(a * 0.294, 0.16),
                );
            }
        }
        let start = self.faces.len();
        for i in 0..9 {
            let phase = seed + TAU * i as f32 / 9.;
            // Curved, pitched vanes with a swept leading edge and tapered tips.
            let blade = |j: usize, k: f32| {
                let t = j as f32 / 7.;
                let d = 0.25 + 0.645 * t - 0.055 * k * t.powi(5);
                let theta = phase + t * t * 0.55 - k * (0.26 + 0.31 * t);
                center + (ray(theta) * d + n * ((k - 0.5) * (0.21 - 0.09 * t) + 0.04 * t)) * r
            };
            for j in 0..7 {
                for (a, b, c) in [
                    (0., 0.12, 0xd6efff),
                    (0.12, 0.66, 0xaabed8),
                    (0.66, 1., 0x849bbf),
                ] {
                    self.quad(
                        c,
                        blade(j, a),
                        blade(j + 1, a),
                        blade(j + 1, b),
                        blade(j, b),
                    );
                }
            }
        }
        // Only the pitched blades move. The frame, screws and struts remain fixed.
        if let Some(drive) = drive {
            let id = self.rotors.len() as u8;
            self.rotors.push(Rotor {
                center,
                axis: n,
                drive,
            });
            for face in &mut self.faces[start..] {
                face.rotor = Some(id);
            }
        }
        for x in [-0.87, 0.87] {
            for y in [-0.87, 0.87] {
                for side in [-1., 1.] {
                    let head = at(x, y, 0.) + n * (side * thickness * 0.5);
                    self.plane(DARK, head - n * (side * 0.18), u * 3., v * 3.);
                    self.plane(WHITE, head, u * 1.6, v * 0.5);
                }
                self.rod(EDGE, at(x, y, -0.14), at(0., 0., -0.14), 1.35);
            }
        }
    }
    fn enclosure(&mut self) {
        self.part = Part::Case;
        for x in [-144., 144.] {
            for z in [-108.5, 108.5] {
                self.shell(SILVER, V(x, 29., z), V(8., 412., 8.), 1.4);
                self.block(0xffb4def3, V(x, 29., z + 3.95), V(1., 412., 0.1));
            }
            for y in [-181., 239.] {
                self.block(SILVER, V(x, y, 0.), V(8., 8., 209.));
            }
        }
        for y in [-181., 239.] {
            for z in [-108.5, 108.5] {
                self.block(WHITE, V(0., y, z), V(296., 8., 8.));
            }
        }
        // Top and side fans share the glass-side 120 mm strip. Their screw
        // centres sit on the same 105 mm rail spacing.
        for dz in [-52.5, 52.5] {
            let z = FAN_Z + dz;
            self.block(EDGE, V(-139., 2., z), V(5., 348., 6.));
            self.block(SILVER, V(0., 233., z), V(280., 4., 6.));
            self.block(EDGE, V(-12., -176.5, 8. + dz), V(253., 4., 7.));
        }
        // Support the supply from the back, leaving its intake unobstructed.
        for x in [-113., 27.] {
            self.block(EDGE, V(x, 126., -109.), V(6., 146., 4.));
            self.block(SILVER, V(x, 54., -64.), V(6., 4., 86.));
        }
        self.block(SILVER, V(-43., 198., -103.), V(150., 4., 14.));
        for z in [-96., 96.] {
            self.block(SILVER, V(143., 29., z), V(3., 410., 3.));
        }
        // Narrow front I/O spine, two USB-A ports, combo jack, Type-C.
        self.block(0xccdae7, V(118., 29., 106.0), V(44., 411., 9.));
        self.block(WHITE, V(97., 29., 111.), V(2., 411., 3.));
        self.shell(DARK, V(118., 192., 111.0), V(21., 21., 0.8), 2.);
        self.shell(MINT, V(118., 192., 111.5), V(19., 19., 0.6), 1.4);
        self.block(0x536f82, V(118., 192., 111.9), V(15., 15., 0.4));
        for y in [165., 150.] {
            self.block(EDGE, V(118., y, 111.0), V(18., 8., 1.));
            self.block(BLACK, V(118., y, 111.6), V(15., 6., 1.));
            self.block(ICE, V(118., y + 1., 112.2), V(12., 1.2, 0.5));
        }
        self.shell(BLACK, V(118., 132., 111.0), V(6., 6., 1.), 1.8);
        self.shell(BLACK, V(118., 117., 111.0), V(11., 4., 1.), 1.5);
        self.block(EDGE, V(118., 117., 111.7), V(7., 0.7, 0.5));
        for x in [-137., 90.] {
            for y in [-171., 229.] {
                self.screw(V(x, y, 111.8));
            }
        }
        // Translucent panels remain pick-through surfaces.
        self.plane(0x1299dafa, V(-22., 29., 111.), X * 118., Y * 206.);
        self.plane(0x456286a7, V(0., 29., -111.), X * 140., Y * 206.);
        for x in [-146., 146.] {
            self.plane(0x3379aacf, V(x, 29., 0.), Z * 104., Y * 206.);
            for i in -12..=12 {
                self.plane(0x327995b0, V(x, 29., i as f32 * 8.), Z * 0.55, Y * 205.);
            }
            for i in -25..=25 {
                self.plane(
                    0x327995b0,
                    V(x, 29. + i as f32 * 8., 0.),
                    Z * 104.,
                    Y * 0.55,
                );
            }
        }
        self.plane(0x3e95bad0, V(0., 240., 0.), X * 140., Z * 104.);
        for i in -17..=17 {
            self.plane(0x567799b3, V(i as f32 * 8., 240., 0.), Z * 104., X * 0.63);
        }
        for i in -12..=12 {
            self.plane(0x567799b3, V(0., 240., i as f32 * 8.), X * 140., Z * 0.63);
        }
    }
    fn base(&mut self) {
        self.part = Part::Display;
        self.shell(EDGE, V(0., -201., 0.), V(291., 32., 219.), 2.);
        self.shell(WHITE, V(0., -200., 0.), V(290., 29., 221.), 1.5);
        self.shell(DARK, V(0., -200., 110.7), V(201., 23., 1.), 2.);
        self.shell(0x071921, V(0., -200., 111.4), V(199., 21., 0.8), 2.);
        for x in [-53., -11., 30., 78.] {
            self.plane(0x30576a, V(x, -200., 112.), X * 0.37, Y * 6.);
        }
        for (x, y, w, h) in [
            (85., -198., 2., 6.),
            (89., -195., 9., 2.),
            (93., -192., 2., 6.),
            (90., -201., 12., 2.),
            (89., -204., 2., 6.),
        ] {
            self.plane(MINT, V(x, y, 112.), X * (w * 0.5), Y * (h * 0.5));
        }
        self.block(SILVER, V(0., -221., 0.), V(296., 8., 225.));
        for sign in [-1., 1.] {
            self.block(SILVER, V(sign * 125., -234., 0.), V(46., 18., 225.));
            self.quad(
                SILVER,
                V(sign * 95., -225., 112.5),
                V(sign * 102., -232., 112.5),
                V(sign * 102., -232., -112.5),
                V(sign * 95., -225., -112.5),
            );
            for z in [-112.5, 112.5] {
                let corner = V(sign * 102., -225., z);
                self.quad(
                    SILVER,
                    corner,
                    V(sign * 95., -225., z),
                    V(sign * 102., -232., z),
                    corner,
                );
            }
        }
    }
    fn board(&mut self) {
        self.part = Part::Board;
        self.shell(PCB, V(-5., -60., -81.), V(243., 222., 5.), 4.);
        self.block(DARK, V(-5., -62., -88.), V(251., 229., 7.));
        self.shell(EDGE, V(-23., -50., -93.), V(88., 88., 4.), 11.);
        self.shell(PCB, V(-23., -50., -95.), V(65., 65., 2.), 8.);
        for dx in [-36., 36.] {
            for dy in [-36., 36.] {
                self.block(WHITE, V(-23. + dx, -50. + dy, -96.), V(5., 5., 2.));
            }
        }
        for j in 0..6 {
            self.block(PCB, V(-17., -113. - j as f32 * 7., -92.), V(99., 3., 1.));
        }
        for x in [-116., -40., 69., 108.] {
            for y in [-159., -86., 45.] {
                self.screw(V(x, y, -78.));
            }
        }
        for i in 0..27 {
            let x = -104. + i as f32 * 7.;
            self.block(EDGE, V(x, -122., -77.), V(0.6, 67., 0.7));
            self.block(
                if i % 2 == 0 { SILVER } else { EDGE },
                V(x, 39., -71.),
                V(5., 19., 13.),
            );
        }
        for i in 0..12 {
            let y = -110. + i as f32 * 13.;
            self.block(EDGE, V(-94., y, -72.), V(34., 11., 9.));
            self.block(DARK, V(-94., y, -67.), V(30., 3., 1.));
        }
        self.zone = Some(Zone::Chipset);
        self.shell(EDGE, V(-49., -127., -69.), V(42., 34., 16.), 4.);
        for i in 0..6 {
            self.block(SILVER, V(-64. + 6. * i as f32, -127., -59.), V(3., 29., 4.));
        }
        self.zone = None;
        // A representative M.2 module. All detected disks share this entry.
        self.part = Part::Storage;
        self.shell(DARK, V(16., -126., -70.), V(80., 22., 10.), 2.);
        for y in [-133., -126., -119.] {
            self.block(SILVER, V(16., y, -63.), V(76., 5., 4.));
        }
        self.screw(V(-20., -126., -61.));
        self.part = Part::Board;
        // VRM banks and the PCIe socket are also visible in the exploded view.
        self.block(BLACK, V(-23., -50., -75.), V(69., 69., 6.));
        self.block(SILVER, V(-23., -50., -70.), V(54., 54., 5.));
        self.zone = Some(Zone::Vrm);
        for i in 0..8 {
            self.block(EDGE, V(24., -14. - i as f32 * 9., -69.), V(12., 7., 12.));
            self.block(
                SILVER,
                V(-62. + i as f32 * 10., -96., -70.),
                V(8., 11., 12.),
            );
        }
        self.zone = None;
        self.block(SILVER, V(57., -46., -71.), V(8., 141., 15.));
        self.block(BLACK, V(57., -46., -63.), V(3., 136., 2.));
        self.part = Part::Memory;
        for y in [20., 4.] {
            self.block(DARK, V(-18., y, -55.), V(136., 11., 47.));
            self.shell(EDGE, V(-18., y, -30.), V(130., 11., 4.), 2.);
            self.shell(
                if y > 10. { ICE } else { LILAC },
                V(-18., y, -27.),
                V(123., 5., 3.),
                1.3,
            );
            for x in [-86., 50.] {
                self.block(WHITE, V(x, y, -53.), V(5., 10., 31.));
            }
        }
    }
    fn psu(&mut self) {
        self.part = Part::Psu;
        let p = PSU_CENTER;
        let V(w, h, d) = PSU_SIZE;
        // Reserve the front 28 mm *inside* the casing for the intake,
        // including the 25 mm fan, stamped grille and flush fasteners.
        let front = d * 0.5;
        let face = |x, y, inset| p + V(x, y, front - inset);
        let aperture = FAN_120.0;
        let recess = 28.;
        self.shell(
            SILVER,
            p - Z * (recess * 0.5) - Y * 0.15,
            V(w, h - 0.3, d - recess),
            2.,
        );
        self.plane(BLACK, face(0., 0., recess - 0.1), X * 60., Y * 60.);
        self.fan(face(0., 0., 15.), X, Y, FAN_120, 0.47, None);
        let side = (w - aperture) * 0.5;
        let end = (h - aperture) * 0.5;
        for sign in [-1., 1.] {
            let x = sign * (w - side) * 0.5;
            let y = sign * (h - end) * 0.5;
            self.block(
                WHITE,
                face(x, 0., recess * 0.5 + 0.15),
                V(side, h, recess - 0.3),
            );
            self.block(WHITE, face(0., y, recess * 0.5), V(aperture, end, recess));
            for y in [-62., 62.] {
                self.plane(DARK, face(x, y, 0.), X * 2., Y * 2.);
            }
        }
        for i in -5..=5 {
            let t = i as f32 * aperture / 11.;
            self.block(WHITE, face(t, 0., 1.), V(2.4, aperture, 2.));
            self.block(WHITE, face(0., t, 1.), V(aperture, 2.4, 2.));
        }
        // Exhaust, IEC inlet and rocker switch on the narrow top face.
        let lid = p + Y * (h * 0.5);
        for i in -5..=5 {
            self.plane(
                DARK,
                lid + V(-20., 0., i as f32 * 4.75 - 14.),
                X * 44.,
                Z * 1.4,
            );
        }
        self.plane(BLACK, lid + V(48., 0., -24.), X * 16., Z * 12.);
        self.plane(DARK, lid + V(48., 0., 5.), X * 10., Z * 8.);
    }
    fn cooler(&mut self) {
        self.part = Part::Cpu;
        self.block(DARK, V(-26., -48., -65.), V(76., 71., 25.));
        for i in 0..7 {
            let x = -69. + i as f32 * 14.;
            self.rod(SILVER, V(x, -36., -57.), V(x, -36., 72.), 3.2);
            self.rod(EDGE, V(x, -72., -57.), V(x, -72., 72.), 3.2);
        }
        self.block(DARK, V(-26., -50., 13.), V(113., 61., 118.));
        for j in 0..36 {
            let z = -48. + j as f32 * 3.65;
            self.shell(
                if j % 2 == 0 { WHITE } else { SILVER },
                V(-26., -50., z),
                V(125., 67., 1.7),
                3.6,
            );
        }
        self.shell(DARK, V(-26., -50., 86.), V(128., 72., 5.), 3.);
        self.shell(WHITE, V(-26., -50., 89.), V(124., 68., 3.), 2.);
        for i in 0..39 {
            for j in 0..7 {
                self.plane(
                    EDGE,
                    V(-83. + i as f32 * 3., -79. + j as f32 * 3., 90.6),
                    X * 0.62,
                    Y * 0.62,
                );
            }
        }
        self.block(EDGE, V(12., -23., 91.), V(31., 1., 1.));
        for (x, y, sx, sy) in [
            (-76., -69., 7., 2.),
            (-72., -66., 2., 8.),
            (-68., -69., 7., 2.),
            (-73., -72., 2., 8.),
        ] {
            self.plane(0x007973, V(x, y, 91.), X * (sx * 0.5), Y * (sy * 0.5));
        }
        self.part = Part::Fan;
        self.fan(
            V(-26., -100., 23.),
            X,
            Z,
            (122., 24.),
            0.25,
            Some(Drive::Cpu),
        );
    }
    fn gpu(&mut self) {
        self.part = Part::Gpu;
        self.block(PCB, V(62., -4., 0.), V(5., 320., 143.));
        self.block(BLACK, V(79., -4., 0.), V(31., 307., 136.));
        for i in 0..78 {
            self.block(
                EDGE,
                V(81., -153. + i as f32 * 3.84, 1.),
                V(30., 1.35, 139.),
            );
        }
        for y in [-156., 149.] {
            self.block(WHITE, V(88., y, 0.), V(55., 12., 148.));
        }
        // Sensor 1 is at the top of this upright model. Numbering is a
        // visual convention; real board layouts vary by manufacturer.
        for (i, y) in [95., -4., -103.].into_iter().enumerate() {
            self.fan(
                V(106., y, -1.),
                Y,
                Z,
                (98., 19.),
                y * 0.01,
                Some(Drive::Gpu(i)),
            );
        }
        for z in [-72., 72.] {
            self.block(SILVER, V(108., -4., z), V(13., 303., 7.));
            self.block(LILAC, V(106., -4., z * 1.06), V(2.1, 288., 1.));
        }
        for y in [-68., 66.] {
            self.rod(WHITE, V(64., y, 73.), V(104., y + 25., 73.), 4.);
            self.rod(LILAC, V(66., y, 77.), V(102., y + 23., 77.), 1.);
        }
        // Four pads on the visible edge of the memory cooling plate.
        self.zone = Some(Zone::Vram);
        for y in [-40., -16., 8., 32.] {
            self.shell(SILVER, V(80., y, 73.), V(24., 20., 4.), 2.);
            self.block(WHITE, V(80., y, 75.5), V(16., 3., 1.));
            self.block(WHITE, V(115., y, 72.), V(2., 20., 6.));
        }
        self.zone = None;
    }
}
pub fn case() -> Mesh {
    let mut m = Mesh::default();
    m.enclosure();
    m.base();
    m.board();
    m.psu();
    m.cooler();
    m.gpu();
    m.part = Part::Top;
    for (i, p) in TOP_FANS.into_iter().enumerate() {
        m.fan(p, X, Z, FAN_120, p.0 * 0.02, Some(Drive::Header(i)));
    }
    m.part = Part::Side;
    for (i, p) in SIDE_FANS.into_iter().enumerate() {
        m.fan(p, Y, Z, FAN_120, p.1 * 0.02, Some(Drive::Header(i + 2)));
    }
    m.part = Part::Bottom;
    m.fan(
        V(-19., -162., 8.),
        X,
        Z,
        FAN_120,
        0.7,
        Some(Drive::Header(4)),
    );
    debug_assert_eq!(m.rotors.len(), ROTORS);
    m
}
