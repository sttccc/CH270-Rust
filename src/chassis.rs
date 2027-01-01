//! Millimetres. +Y up, +Z towards the glass, origin at the centre of
//! the 296 x 486 x 225 enclosure. Internal dimensions are visual estimates.
use crate::model::{FanLayout, FanSlot, SideSize};
pub mod board;
mod enclosure;
mod fans;
mod finish;
pub use finish::Finish;
pub mod graphics;
pub mod processor;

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
    GpuPcb,
    CpuPackage,
    CpuLid,
}
impl Part {
    pub fn selection(self) -> Self {
        match self {
            Self::GpuPcb => Self::Gpu,
            Self::CpuPackage | Self::CpuLid => Self::Cpu,
            part => part,
        }
    }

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
            Self::GpuPcb => "显卡 PCB",
            Self::CpuPackage => "AM5 基板与裸片",
            Self::CpuLid => "CPU 顶盖",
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
            Gpu | GpuPcb => V(113., 0., 39.),
            Top => V(0., 79., 0.),
            Side => V(-126., 0., 0.),
            Bottom => V(-15., -54., 0.),
            Display => V(0., -102., 0.),
            Board | Storage | CpuPackage | CpuLid => V(0., 0., -56.),
            _ => V::default(),
        }
    }
}
use std::{
    f32::consts::TAU,
    num::NonZeroU32,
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
pub const PSU_CENTER: V = V(-43., 135.5, -64.);
pub const PSU_SIZE: V = V(150., 140., 86.);
pub const PSU_FAN: V = V(
    PSU_CENTER.0,
    PSU_CENTER.1,
    PSU_CENTER.2 + PSU_SIZE.2 * 0.5 - 15.,
);
pub const CPU_FAN: V = V(-26., -100., 23.);
const FAN_120: (f32, f32) = (120., 25.);
const FAN_Z: f32 = 41.;
// Keep the upper fans 0.5 mm above the PSU and the lower fan 2.5 mm
// above the grille's 3 mm frame. The grille belongs to the fixed base.
const CASE_HALF: f32 = FanLayout::MACH120_THICKNESS as f32 * 0.5;
const TOP_Y: f32 = PSU_CENTER.1 + PSU_SIZE.1 * 0.5 + 0.5 + CASE_HALF;
pub const TOP_FANS: [V; 2] = [V(-58., TOP_Y, FAN_Z), V(62., TOP_Y, FAN_Z)];
// At z = 10 the rear edge clears the I/O shroud's raised vents by 1.2 mm.
const FILTER_CENTER: V = V(-19., -181., 10.);
pub const BOTTOM_FAN: V = V(
    FILTER_CENTER.0,
    FILTER_CENTER.1 + 1.5 + 2.5 + CASE_HALF,
    FILTER_CENTER.2,
);

// Both sizes clear the ATX supply and stay behind the left panel.
pub fn fan_center(layout: FanLayout, slot: FanSlot) -> V {
    match slot {
        FanSlot::TopLeft => TOP_FANS[0],
        FanSlot::TopRight => TOP_FANS[1],
        FanSlot::Bottom => BOTTOM_FAN,
        _ => {
            let (pitch, z) = match layout.side {
                SideSize::Mm120 => (120., FAN_Z),
                SideSize::Mm140 => (70., 33.),
            };
            let row = match slot {
                FanSlot::SideUpper => 1.,
                FanSlot::SideLower => -1.,
                _ => 0.,
            };
            // Both side sizes bolt to the same plane inside the left mesh.
            let x = -143.5 + f32::from(layout.thickness(slot)) * 0.5;
            V(x, 15. + row * pitch, z)
        }
    }
}
const X: V = V(1., 0., 0.);
const Y: V = V(0., 1., 0.);
const Z: V = V(0., 0., 1.);

/// CPU, three GPU fans and up to six case fans have independent channels.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Drive {
    Cpu,
    Gpu(usize),
    Header(usize),
    Psu,
}

impl Drive {
    pub fn slot(self) -> Option<FanSlot> {
        match self {
            Self::Header(i) => FanSlot::ORDER.into_iter().find(|&s| s as usize == i),
            _ => None,
        }
    }

    pub fn diameter(self, layout: FanLayout) -> f32 {
        match self {
            Self::Gpu(_) => 90.,
            Self::Cpu => 122.,
            Self::Psu => FAN_120.0,
            Self::Header(_) => self.slot().map_or(0., |s| layout.diameter(s) as f32),
        }
    }

    pub const fn channel(self) -> usize {
        match self {
            Self::Cpu => 0,
            Self::Gpu(i) => 1 + i,
            Self::Header(i) => 4 + i,
            Self::Psu => 4 + FanSlot::ORDER.len(),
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
    M2_1,
    M2_2,
    M2_3,
    M2_4,
    Ccd1,
    Ccd2,
    Iod,
    Socket,
}
pub const M2_ZONES: [Zone; 4] = [Zone::M2_1, Zone::M2_2, Zone::M2_3, Zone::M2_4];
pub const ZONES: usize = Zone::Socket as usize + 1;

#[derive(Debug, Copy, Clone)]
pub struct Rotor {
    pub center: V,
    pub axis: V,
    pub drive: Drive,
}

pub const ROTORS: usize = Drive::Psu.channel() + 1;

#[derive(Debug, Copy, Clone)]
pub struct Face {
    pub vertices: [V; 3],
    pub normal: V,
    // One-based index into the mesh's sparse array. Flat surfaces use zero.
    smooth: Option<NonZeroU32>,
    pub color: u32,
    pub part: Part,
    pub zone: Option<Zone>,
    pub rotor: Option<u8>,
}
impl Face {
    pub fn has_smooth_normals(&self) -> bool {
        self.smooth.is_some()
    }
}
/// Additional geometry is local to the part being inspected. The exported
/// assembly can opt into all detail groups at once.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    #[default]
    Overview,
    Exterior,
    Focus(Part),
    Full,
}
impl Detail {
    pub fn includes(self, part: Part) -> bool {
        use Part::*;
        match self {
            Self::Overview => false,
            Self::Exterior => matches!(
                part,
                Case | Display | Cpu | Fan | Psu | Top | Side | Bottom | Gpu | Memory
            ),
            Self::Focus(target) => match target {
                Board | Storage => matches!(part, Board | Storage | Memory),
                Cpu | CpuLid | CpuPackage => matches!(part, Cpu | CpuLid | CpuPackage | Fan),
                Gpu | GpuPcb => matches!(part, Gpu | GpuPcb),
                Fan => matches!(part, Fan | Cpu),
                Bottom => matches!(part, Bottom | Display),
                Case | Display => matches!(part, Case | Display),
                _ => part == target,
            },
            Self::Full => true,
        }
    }
}

#[derive(Default)]
pub struct Mesh {
    detail: Detail,
    pub layout: FanLayout,
    pub faces: Vec<Face>,
    vertex_normals: Vec<[V; 3]>,
    pub rotors: Vec<Rotor>,
    part: Part,
    zone: Option<Zone>,
}

const WHITE: u32 = 0xe4f0fa;
const SILVER: u32 = 0xacc2d4;
const EDGE: u32 = 0x7794b1;
const DARK: u32 = 0x344764;
const BLACK: u32 = 0x101d30;
// High byte: zero = standard surface, FF = emissive, other = panel opacity.
const ICE: u32 = 0xff9ff5ff;
const MINT: u32 = 0xff36ffdd;
const LILAC: u32 = 0xffbeb2ff;

// The software renderer and GLB use individual wires. A hardware renderer
// can integrate their coverage over each pixel of the underlying panel.
pub const FRONT_GLASS: u32 = 0x1299dafa;
pub const SIDE_PANEL: u32 = 0x3379aacf;
pub const SIDE_WIRE: u32 = 0x327995b0;
pub const ROOF_PANEL: u32 = 0x3e95bad0;
pub const ROOF_WIRE: u32 = 0x567799b3;

impl Mesh {
    /// Draw the same fan on its own axis. Keep the physical drive ID so a
    /// close-up uses the existing phase, including unbound and stopped fans.
    pub fn drive_preview(layout: FanLayout, drive: Drive) -> Self {
        if let Some(slot) = drive.slot() {
            return Self::fan_preview_detail(layout, slot, Detail::Full);
        }
        let mut mesh = Self::for_layout(layout, true, Detail::Full);
        let (part, thickness, seed) = match drive {
            Drive::Cpu => (Part::Fan, 24., 0.25),
            Drive::Psu => (Part::Psu, FAN_120.1, 0.47),
            Drive::Gpu(i @ 0..3) => (Part::Gpu, 17.8, graphics::FAN_CENTERS[i].1 * 0.01),
            _ => return mesh,
        };
        mesh.part = part;
        mesh.fan(
            V::default(),
            X,
            Y,
            (drive.diameter(layout), thickness),
            seed,
            drive,
        );
        mesh
    }

    fn detailed(&self, part: Part) -> bool {
        self.detail.includes(part)
    }

    // Reserve the fixed case and the selected fan count separately. Avoid
    // allocating a full enclosure for a single-fan close-up or repeated growth
    // while rebuilding a layout. These are capacity estimates, not limits.
    fn for_layout(layout: FanLayout, preview: bool, detail: Detail) -> Self {
        let fans = if preview { 1 } else { 5 + layout.count() };
        let (faces, normals) = match (preview, detail) {
            (true, Detail::Overview) => (2700, 1560),
            (true, _) => (3800, 1750),
            (false, Detail::Overview) => (26_000 + 2700 * fans, 1536 + 1560 * fans),
            (false, Detail::Focus(_)) => (35_000 + 2700 * fans, 3500 + 1560 * fans),
            (false, Detail::Exterior) => (33_000 + 3800 * fans, 3100 + 1750 * fans),
            (false, Detail::Full) => (46_000 + 3800 * fans, 3100 + 1750 * fans),
        };
        // The thicker frames and the motor wells are static. Reserve back
        // faces and close-up windings only for the detailed 120 mm fans.
        let (extra, smooth) = if preview {
            if detail == Detail::Overview {
                (180, 0)
            } else {
                (1900, 1350)
            }
        } else {
            let mut spare = (0, 0);
            for slot in FanSlot::ORDER {
                if layout.installed(slot) && layout.diameter(slot) == 120 {
                    let part = match slot {
                        FanSlot::TopLeft | FanSlot::TopRight => Part::Top,
                        FanSlot::Bottom => Part::Bottom,
                        _ => Part::Side,
                    };
                    if detail.includes(part) {
                        spare.0 += 1900;
                        spare.1 += 1350;
                    } else {
                        spare.0 += 180;
                    }
                }
            }
            spare
        };
        Self {
            detail,
            layout,
            faces: Vec::with_capacity(faces + extra),
            vertex_normals: Vec::with_capacity(normals + smooth),
            rotors: Vec::with_capacity(fans),
            ..Default::default()
        }
    }

    pub fn normals(&self, face: &Face) -> [V; 3] {
        face.smooth.map_or([face.normal; 3], |i| {
            self.vertex_normals[i.get() as usize - 1]
        })
    }
    // Maintain the same corner order in the GPU, CPU and glTF paths.
    fn smooth_quad(&mut self, color: u32, corners: [(V, V); 4]) {
        let [(a, na), (b, nb), (c, nc), (d, nd)] = corners;
        let start = self.faces.len();
        self.quad(color, a, b, c, d);
        debug_assert_eq!(self.faces.len() - start, 2);
        for (face, normals) in self.faces[start..]
            .iter_mut()
            .zip([[na, nb, nc], [nc, nd, na]])
        {
            self.vertex_normals.push(normals);
            face.smooth = NonZeroU32::new(self.vertex_normals.len() as u32);
        }
    }
    fn quad(&mut self, c: u32, a: V, b: V, d: V, e: V) {
        for vertices in [[a, b, d], [d, e, a]] {
            let [p, q, r] = vertices;
            let n = (q - p).cross(r - p);
            if n.dot(n) > 0.00001 {
                self.faces.push(Face {
                    vertices,
                    normal: n.unit(),
                    smooth: None,
                    color: c,
                    part: self.part,
                    zone: self.zone.or(match self.part {
                        Part::CpuLid => Some(Zone::Cpu),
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
            // A convex octagon needs six triangles per end. Share an
            // existing corner instead of introducing a centre vertex.
            if (1..7).contains(&i) {
                let root = p + V(corners[0].0, corners[0].1, 0.);
                self.quad(c, root + d, l + d, k + d, root + d);
                self.quad(c, root - d, k - d, l - d, root - d);
            }
        }
    }
    fn rod(&mut self, c: u32, p: V, end: V, r: f32) {
        let w = (end - p).unit();
        let u = w.cross(if w.1.abs() < 0.9 { Y } else { Z }).unit() * r;
        let v = w.cross(u);
        let steps = if r < 0.5 {
            6
        } else if r < 3. {
            8
        } else {
            12
        };
        let ray = |i| {
            let (sin, cos) = (TAU * (i % steps) as f32 / steps as f32).sin_cos();
            u * cos + v * sin
        };
        for i in 0..steps {
            let (a, b) = (ray(i), ray(i + 1));
            self.smooth_quad(
                c,
                [
                    (p + a, a * r.recip()),
                    (p + b, b * r.recip()),
                    (end + b, b * r.recip()),
                    (end + a, a * r.recip()),
                ],
            );
        }
    }
    fn screw(&mut self, p: V) {
        if self.detailed(self.part) {
            self.fastener(p, X, Y, 1.8);
            return;
        }
        self.block(DARK, p, V(3.4, 3.4, 1.));
        self.plane(SILVER, p + Z * 0.6, X * 1.25, Y * 0.32);
    }

    fn enclosure(&mut self) {
        self.part = Part::Case;
        for x in [-144., 144.] {
            for z in [-108.5, 108.5] {
                // Recess the front face by 0.06 mm for the inlay without
                // changing either outside plane of the 225 mm case.
                self.shell(SILVER, V(x, 29., z - 0.03), V(8., 412., 7.94), 1.4);
                self.plane(0xffb4def3, V(x, 29., z + 4.), X * 0.5, Y * 206.);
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
        // Keep the perimeter and the dust filter. There are no permanent fan rails.
        // Support the supply from the back, leaving its intake unobstructed.
        for dx in [-70., 70.] {
            self.block(EDGE, PSU_CENTER + V(dx, 0., -45.), V(6., 146., 4.));
            self.block(SILVER, PSU_CENTER + V(dx, -72., 0.), V(6., 4., 86.));
        }
        self.block(SILVER, PSU_CENTER + V(0., 72., -39.), V(150., 4., 14.));
        for z in [-96., 96.] {
            self.block(SILVER, V(143., 29., z), V(3., 410., 3.));
        }
        // Narrow front I/O spine, two USB-A ports, combo jack, Type-C.
        self.block(0xccdae7, V(118., 29., 106.0), V(44., 411., 9.));
        self.block(WHITE, V(97., 29., 111.), V(2., 411., 3.));
        if self.detailed(Part::Case) {
            self.front_ports();
        } else {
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
        }
        for x in [-137., 90.] {
            for y in [-171., 229.] {
                self.screw(V(x, y, 111.8));
            }
        }
        // Translucent panels remain pick-through surfaces.
        self.plane(FRONT_GLASS, V(-22., 29., 111.), X * 118., Y * 206.);
        self.plane(0x456286a7, V(0., 29., -111.), X * 140., Y * 206.);
        for x in [-146., 146.] {
            self.plane(SIDE_PANEL, V(x, 29., 0.), Z * 104., Y * 206.);
            for i in -12..=12 {
                self.plane(SIDE_WIRE, V(x, 29., i as f32 * 8.), Z * 0.55, Y * 205.);
            }
            for i in -25..=25 {
                self.plane(SIDE_WIRE, V(x, 29. + i as f32 * 8., 0.), Z * 104., Y * 0.55);
            }
        }
        self.plane(ROOF_PANEL, V(0., 240., 0.), X * 140., Z * 104.);
        for i in -17..=17 {
            self.plane(ROOF_WIRE, V(i as f32 * 8., 240., 0.), Z * 104., X * 0.63);
        }
        for i in -12..=12 {
            self.plane(ROOF_WIRE, V(0., 240., i as f32 * 8.), X * 140., Z * 0.63);
        }
    }
    fn base(&mut self) {
        self.part = Part::Display;
        // The display electronics sit on the glass side of a hollow plinth.
        // Keep the opening below the fan clear all the way to the feet.
        for side in [-1., 1.] {
            self.block(WHITE, V(0., -200., side * 105.5), V(290., 30., 10.));
            self.block(SILVER, V(side * 141., -200., 0.), V(8., 30., 201.));
            self.block(EDGE, V(0., -215.5, side * 106.), V(290., 1., 9.));
            self.block(EDGE, V(side * 140.5, -215.5, 0.), V(9., 1., 203.));
            self.block(WHITE, V(0., -217.5, side * 108.5), V(296., 3., 8.));
            self.block(WHITE, V(side * 144., -217.5, 0.), V(8., 3., 209.));
        }
        self.shell(DARK, V(0., -200., 110.7), V(201., 23., 1.), 2.);
        self.shell(0x071921, V(0., -200., 111.4), V(199., 21., 0.8), 2.);
        if self.detailed(Part::Display) {
            self.bezel();
        }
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
        for x in [-1., 1.] {
            for z in [-1., 1.] {
                let foot = V(128.5 * x, -230.5, 96.5 * z);
                self.block(WHITE, foot, V(39., 23., 32.));
                if self.detailed(Part::Display) {
                    self.tread(foot);
                } else {
                    self.block(DARK, foot - Y * 12., V(31., 1., 24.));
                }
                self.arch_corner(V(109. * x, -219., 108.5 * z), X * -x, Z);
                self.arch_corner(V(144. * x, -219., 80.5 * z), Z * -z, X);
            }
        }
    }
    // Rounded inner corners of the intake slots, extruded only through the rim.
    fn arch_corner(&mut self, corner: V, inward: V, depth: V) {
        let d = depth * 4.;
        let arc = |i: usize| {
            let (s, c) = (TAU * i as f32 / 32.).sin_cos();
            let p = corner + inward * (8. * (1. - c)) - Y * (8. * (1. - s));
            (p, depth.cross(inward * s + Y * c))
        };
        for i in 0..8 {
            let ((a, na), (b, nb)) = (arc(i), arc(i + 1));
            self.smooth_quad(SILVER, [(a - d, na), (a + d, na), (b + d, nb), (b - d, nb)]);
            for offset in [d, d * -1.] {
                let p = corner + offset;
                self.quad(WHITE, p, a + offset, b + offset, p);
            }
        }
    }

    fn bottom_filter(&mut self) {
        // The grille stays in place even when the fan is removed.
        let p = FILTER_CENTER;
        let half = f32::from(self.layout.diameter(FanSlot::Bottom)) * 0.5;
        let opening = half - 5.;
        for sign in [-1., 1.] {
            self.block(SILVER, p + X * (sign * (half - 2.5)), V(5., 3., 2. * half));
            if self.detailed(self.part) {
                for side in [-1., 1.] {
                    self.fastener(p + V(sign * (half - 2.5), -1.6, side * 52.5), X, Z, 2.);
                }
                self.block(EDGE, p + Z * (sign * 59.) - Y * 1.75, V(96., 0.5, 1.4));
            }
            self.block(
                SILVER,
                p + Z * (sign * (half - 2.5)),
                V(2. * opening, 3., 5.),
            );
        }
        // Rounded strands of the same finish avoid alternating specular
        // flashes. Six sides cost the same as a closed rectangular strip.
        // Bury the open ends in the frame and keep the two layers apart.
        let span = opening + 0.5;
        let radius = 0.4;
        for i in -12..=12 {
            let offset = i as f32 * opening / 13.;
            let a = p + X * offset + Y * radius;
            let b = p + Z * offset - Y * radius;
            self.rod(EDGE, a - Z * span, a + Z * span, radius);
            self.rod(EDGE, b - X * span, b + X * span, radius);
        }
    }
    fn psu(&mut self) {
        self.part = Part::Psu;
        let p = PSU_CENTER;
        let V(w, h, d) = PSU_SIZE;
        // Reserve the front 28 mm *inside* the casing for the intake,
        // including the 25 mm fan, stamped grille and flush fasteners.
        let front = d * 0.5;
        let detailed = self.detailed(Part::Psu);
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
        self.fan(PSU_FAN, X, Y, FAN_120, 0.47, Drive::Psu);
        let side = (w - aperture) * 0.5;
        let end = (h - aperture) * 0.5;
        for sign in [-1., 1.] {
            let x = sign * (w - side) * 0.5;
            let y = sign * (h - end) * 0.5;
            let inset = if detailed { 0.3 } else { 0. };
            self.block(
                WHITE,
                face(x, -inset * 0.5, recess * 0.5 + 0.15),
                V(side, h - inset, recess - 0.3),
            );
            let trim = if sign > 0. { inset } else { 0. };
            self.block(
                WHITE,
                face(0., y - trim * 0.5, recess * 0.5),
                V(aperture, end - trim, recess),
            );
            for y in [-62., 62.] {
                if detailed {
                    self.fastener(face(x, y, 0.52), X, Y, 2.5);
                } else {
                    self.plane(DARK, face(x, y, 0.), X * 2., Y * 2.);
                }
            }
        }
        if detailed {
            self.supply_trim();
            return;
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
        self.block(DARK, board::SOCKET + Z * 22.45, V(66., 65., 22.1));
        let detailed = self.detailed(Part::Cpu);
        for i in 0..7 {
            let x = -69. + i as f32 * 14.;
            if detailed {
                self.heatpipe(x);
            } else {
                self.rod(SILVER, V(x, -36., -57.), V(x, -36., 72.), 3.2);
                self.rod(EDGE, V(x, -72., -57.), V(x, -72., 72.), 3.2);
            }
        }
        // One aluminium finish across the stack. Alternating paint and
        // polished metal created a second, moving stripe pattern at distance.
        self.block(0x536174, V(-26., -50., 13.), V(113., 61., 118.));
        for j in 0..36 {
            let z = -48. + j as f32 * 3.65;
            self.shell(SILVER, V(-26., -50., z), V(125., 67., 1.7), 3.6);
        }
        self.shell(DARK, V(-26., -50., 86.), V(128., 72., 5.), 3.);
        self.shell(WHITE, V(-26., -50., 89.), V(124., 68., 3.), 2.);
        if detailed {
            self.cooler_trim();
        }
        // Only the vent dots and trim carry the package reading in the overview.
        self.zone = Some(Zone::Cpu);
        for i in 0..39 {
            for j in 0..7 {
                let p = V(-83. + i as f32 * 3., -79. + j as f32 * 3., 90.6);
                if detailed {
                    self.vent_dot(p);
                } else {
                    self.plane(EDGE, p, X * 0.62, Y * 0.62);
                }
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
        self.zone = None;
        self.part = Part::Fan;
        self.fan(CPU_FAN, X, Z, (122., 24.), 0.25, Drive::Cpu);
    }
}
pub fn case() -> Mesh {
    case_with(FanLayout::default())
}
pub fn case_with(layout: FanLayout) -> Mesh {
    case_detailed(layout, Detail::Overview)
}

pub fn case_detailed(layout: FanLayout, detail: Detail) -> Mesh {
    let mut m = Mesh::for_layout(layout, false, detail);
    m.enclosure();
    m.base();
    m.board();
    m.processor();
    m.psu();
    m.cooler();
    m.gpu();
    m.part = if layout.installed(FanSlot::Bottom) {
        Part::Bottom
    } else {
        Part::Case
    };
    m.bottom_filter();
    for slot in FanSlot::ORDER {
        if layout.installed(slot) {
            let (u, v) = match slot {
                FanSlot::TopLeft | FanSlot::TopRight => (X, Z),
                FanSlot::Bottom => (X, Z * -1.),
                _ => (Y, Z),
            };
            m.case_fan(slot, fan_center(layout, slot), u, v);
        }
    }
    debug_assert_eq!(m.rotors.len(), 5 + layout.count());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounted_fan_envelopes_clear_the_case_filter_and_hardware() {
        // With all fans removed the filter is still present. Test the entire
        // nominal square envelopes, even at the rounded corners and bolt holes.
        let mut layout = FanLayout::default();
        for spec in &mut layout.positions {
            spec.installed = false;
        }
        let shell = case_detailed(layout, Detail::Full);
        for size in [SideSize::Mm120, SideSize::Mm140] {
            layout.side = size;
            let mut envelopes: Vec<(V, V)> = Vec::new();
            for slot in FanSlot::ORDER.into_iter().filter(|&s| layout.fits(s)) {
                let center = fan_center(layout, slot);
                let (diameter, thickness) = (layout.diameter(slot), layout.thickness(slot));
                if size == SideSize::Mm140 && slot.is_side() {
                    assert_eq!((diameter, thickness), (140, 25));
                    assert_eq!(center.0, -131.);
                } else {
                    assert_eq!((diameter, thickness), (120, 30));
                }
                let r = f32::from(diameter) * 0.5;
                let h = f32::from(thickness) * 0.5;
                let half = if slot.is_side() {
                    V(h, r, r)
                } else {
                    V(r, h, r)
                };
                for &(other, extent) in &envelopes {
                    let d = center - other;
                    let sum = half + extent;
                    assert!(d.0.abs() >= sum.0 || d.1.abs() >= sum.1 || d.2.abs() >= sum.2);
                }
                envelopes.push((center, half));
                let lo = center - half;
                let hi = center + half;
                for face in &shell.faces {
                    assert!(
                        face.vertices.iter().all(|v| v.0 < lo.0)
                            || face.vertices.iter().all(|v| v.0 > hi.0)
                            || face.vertices.iter().all(|v| v.1 < lo.1)
                            || face.vertices.iter().all(|v| v.1 > hi.1)
                            || face.vertices.iter().all(|v| v.2 < lo.2)
                            || face.vertices.iter().all(|v| v.2 > hi.2),
                        "{slot:?} {size:?} intersects {:?} at {:?}",
                        face.part,
                        face.vertices
                    );
                }
            }
        }
    }

    #[test]
    fn geometry_budgets_and_rotation_channels_are_stable_across_detail_levels() {
        let base = case();
        for detail in [
            Detail::Overview,
            Detail::Focus(Part::Cpu),
            Detail::Focus(Part::Board),
            Detail::Focus(Part::Gpu),
            Detail::Exterior,
            Detail::Full,
        ] {
            let m = case_detailed(FanLayout::default(), detail);
            println!(
                "{detail:?}: {} triangles and {} smooth normals",
                m.faces.len(),
                m.vertex_normals.len()
            );
            assert!(m.faces.len() <= 95_000);
            assert_eq!(m.rotors.len(), base.rotors.len());
            for (a, b) in m.rotors.iter().zip(&base.rotors) {
                assert_eq!(a.drive.channel(), b.drive.channel());
                assert_eq!(a.axis.dot(b.axis), 1.);
            }
            for f in &m.faces {
                if let Some(id) = f.rotor {
                    assert!(usize::from(id) < m.rotors.len());
                }
            }
        }
    }
}
