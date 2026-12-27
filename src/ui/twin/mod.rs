//! The view is an observer. It cannot change settings, open the HID or start a collector.
use ch270::chassis as mesh;
pub(super) use ch270::chassis::Part;
mod raster;
#[cfg(test)]
mod tests;

use ch270::model::{Mode, Page, Settings, Snapshot};
use mesh::{Mesh, V};
pub(super) use raster::Image;
use std::cell::RefCell;

pub(super) const WIDTH: i32 = 960;
pub(super) const TOP: i32 = 68;
pub(super) const HEIGHT: i32 = 632;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Angle {
    #[default]
    Orbit,
    Top,
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Camera {
    angle: Angle,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    exploded: bool,
    offset: (f32, f32),
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            angle: Angle::Orbit,
            yaw: 0.44,
            pitch: 0.25,
            zoom: 1.,
            exploded: false,
            offset: (0., 0.),
        }
    }
}

#[derive(Default)]
pub(super) struct View {
    camera: Camera,
    pub selected: Part,
    pub hide_labels: bool,
    over_base: bool,
    drag: Option<(i32, i32, Camera)>,
    moved: bool,
    pan: bool,
    cache: RefCell<Cache>,
}
#[derive(Default)]
struct Cache {
    mesh: Option<Mesh>,
    last: Option<(Camera, Part, usize, usize, bool)>,
    image: Image,
}
impl View {
    pub fn angle(&self) -> Angle {
        self.camera.angle
    }
    pub fn align(&mut self, angle: Angle) {
        let (yaw, pitch) = match angle {
            Angle::Top => (0., std::f32::consts::FRAC_PI_2),
            Angle::Left => (-std::f32::consts::FRAC_PI_2, 0.),
            Angle::Orbit => (Camera::default().yaw, Camera::default().pitch),
        };
        self.camera = Camera {
            angle,
            yaw,
            pitch,
            exploded: self.camera.exploded,
            ..Camera::default()
        };
        self.cancel();
    }
    pub fn exploded(&self) -> bool {
        self.camera.exploded
    }
    pub fn toggle_explode(&mut self) {
        self.cancel();
        self.camera.exploded = !self.camera.exploded;
        self.camera.zoom = 1.;
        self.camera.offset = (0., 0.);
        if self.selected == Part::Case {
            self.selected = Part::Empty;
        }
    }
    pub fn reset(&mut self) {
        self.camera = Camera::default();
        self.selected = Part::Empty;
        self.cancel();
        self.hide_labels = false;
    }
    pub fn centered(&self) -> bool {
        self.camera.offset == (0., 0.) && self.camera.zoom <= 1.
    }
    pub fn down(&mut self, x: i32, y: i32, pan: bool) {
        self.over_base = false;
        self.pan = pan;
        self.drag = Some((x, y, self.camera));
        self.moved = false;
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn motion(&mut self, x: i32, y: i32) -> bool {
        let Some((sx, sy, c)) = self.drag else {
            return false;
        };
        let (dx, dy) = (x - sx, y - sy);
        self.moved |= dx.abs() + dy.abs() > 3;
        if self.moved && self.pan {
            self.camera.offset = (
                (c.offset.0 + dx as f32).clamp(-310., 310.),
                (c.offset.1 + dy as f32).clamp(-215., 215.),
            );
        } else if self.moved {
            self.camera.angle = Angle::Orbit;
            self.camera.yaw = c.yaw - dx as f32 * 0.009;
            self.camera.pitch = (c.pitch + dy as f32 * 0.009).clamp(-1.45, 1.45);
        }
        self.moved
    }
    pub fn zoom(&mut self, delta: i32, x: i32, y: i32) {
        if self.drag.is_some() {
            return;
        }
        self.over_base = false;
        let c = &mut self.camera;
        let zoom = (c.zoom * 1.12f32.powf(delta as f32 / 120.)).clamp(0.64, 2.25);
        let k = zoom / c.zoom;
        let center = (WIDTH as f32 * 0.5, HEIGHT as f32 * CENTER_Y);
        c.offset = if zoom <= 1.001 {
            (0., 0.)
        } else {
            (
                (c.offset.0 * k + (x as f32 - center.0) * (1. - k)).clamp(-310., 310.),
                (c.offset.1 * k + (y as f32 - center.1) * (1. - k)).clamp(-215., 215.),
            )
        };
        c.zoom = zoom;
    }
    pub fn cancel(&mut self) {
        self.over_base = false;
        self.drag = None;
    }
    pub fn pick(&self, x: i32, y: i32) -> Part {
        self.cache.borrow().image.pick(x, y, !self.hide_labels)
    }
    /// Return the new hover state when the cursor crosses the base outline.
    pub fn hover(&mut self, cursor: Option<(i32, i32)>) -> Option<bool> {
        let over = cursor.is_some_and(|(x, y)| self.pick(x, y) == Part::Display);
        (std::mem::replace(&mut self.over_base, over) != over).then_some(over)
    }
    /// Only an unmodified left click on the visible base requests its settings.
    /// Retain the current part selection so it is still there on return.
    pub fn up(&mut self, x: i32, y: i32) -> bool {
        let click = self.drag.is_some() && !self.motion(x, y) && !self.pan;
        self.cancel();
        if !click {
            return false;
        }
        let part = self.pick(x, y);
        if part == Part::Display {
            return true;
        }
        self.selected = if self.selected == part {
            Part::Empty
        } else {
            part
        };
        false
    }
    pub fn draw(
        &self,
        width: usize,
        height: usize,
        preview_center: Option<i32>,
        led: Option<[u16; 4]>,
        paint: impl FnOnce(&Image),
    ) {
        // The settings sheet always shows the front of the base, including
        // when opened via the keyboard from a top or exploded view.
        let (camera, selected) = if let Some(x) = preview_center {
            (
                Camera {
                    offset: ((x - WIDTH / 2) as f32, 0.),
                    ..Camera::default()
                },
                Part::Empty,
            )
        } else {
            (self.camera, self.selected)
        };
        let quick = self.dragging() && self.moved;
        let key = (camera, selected, width, height, quick);
        let mut cache = self.cache.borrow_mut();
        let Cache { mesh, last, image } = &mut *cache;
        if *last != Some(key) {
            let scene = mesh.get_or_insert_with(mesh::case);
            *image = raster::render(scene, camera, selected, width, height, quick);
            *last = Some(key);
        }
        image.update(led, self.over_base && preview_center.is_none());
        paint(image);
    }
}

const CENTER_Y: f32 = 0.483;

/// The same fixed field and missing-value policies as the controller. A
/// missing PSU sensor is shown as unknown in the UI and never as a reading.
pub(super) fn readings(s: &Settings, snap: &Snapshot) -> [Option<u16>; 4] {
    let m = match s.mode {
        Mode::Cpu => snap.cpu,
        Mode::Gpu => snap.gpu,
        Mode::Psu => None,
    };
    [
        m.map(|v| s.unit.convert(v.temp_c).max(0.) as u16),
        m.map(|v| v.watts),
        m.map(|v| v.usage.min(100) as u16),
        match s.page() {
            Page::CpuFan => snap.fans.get(&s.fan).copied(),
            _ => m.filter(|v| v.mhz != 0).map(|v| v.mhz),
        },
    ]
}

pub(super) fn display(s: &Settings, snap: &Snapshot) -> Option<[u16; 4]> {
    (Page::select(s, snap) != Page::Off).then(|| readings(s, snap).map(|v| v.unwrap_or(0)))
}

// Paint, projection and hit testing all use the same per-view labels.
#[derive(Clone, Copy)]
pub(super) struct Label {
    pub part: Part,
    pub pos: (i32, i32),
    pub pin: V,
}
const fn tag(part: Part, x: i32, y: i32, pin: V) -> Label {
    Label {
        part,
        pos: (x, y),
        pin,
    }
}
impl Angle {
    pub fn labels(self) -> &'static [Label] {
        const ORBIT: &[Label] = &[
            tag(Part::Psu, 56, 114, V(-83., 136., -21.)),
            tag(Part::Cpu, 56, 340, V(-64., -44., 91.)),
            tag(Part::Gpu, 772, 191, V(110., 68., 34.)),
            tag(Part::Fan, 772, 448, V(15., -100., 80.)),
        ];
        const PLAN: &[Label] = &[
            tag(Part::Psu, 56, 145, mesh::PSU_CENTER),
            tag(Part::Top, 56, 380, mesh::TOP_FANS[0]),
            tag(Part::Top, 772, 380, mesh::TOP_FANS[1]),
        ];
        const LEFT: &[Label] = &[
            tag(Part::Psu, 56, 140, mesh::PSU_CENTER),
            tag(Part::Side, 772, 140, mesh::SIDE_FANS[0]),
            tag(Part::Side, 772, 400, mesh::SIDE_FANS[1]),
        ];
        match self {
            Self::Orbit => ORBIT,
            Self::Top => PLAN,
            Self::Left => LEFT,
        }
    }
}
pub(super) fn segments(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => {
            [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f][(digit - b'0') as usize]
        }
        b'-' => 0x40,
        _ => 0,
    }
}
