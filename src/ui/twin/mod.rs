//! The view is an observer. It cannot change settings, open the HID or start a collector.
use ch270::chassis as mesh;
pub(super) use ch270::chassis::Part;
mod editor;
pub(super) use editor::FanFlow;
mod fan;
mod live;
pub(super) use live::thermal_color;
mod motion;
mod raster;
#[cfg(test)]
mod tests;

use ch270::model::{FanLayout, FanSlot, Mode, Page, Quality, Settings, Snapshot};
use mesh::{Detail, Drive, Mesh, V};
pub(super) use raster::{
    Image,
    air::{Vent, Volume},
};
use std::cell::RefCell;
use std::time::Instant;

pub(super) const WIDTH: i32 = 960;
pub(super) const TOP: i32 = 68;
pub(super) const HEIGHT: i32 = 632;
pub(super) const DETAILS: [Part; 5] = [
    Part::Cpu,
    Part::Gpu,
    Part::Board,
    Part::Memory,
    Part::Storage,
];

/// These inspectors share one upright PCB, its labels and its pick targets.
pub(super) const fn is_board_view(part: Part) -> bool {
    matches!(part, Part::Board | Part::Memory | Part::Storage)
}

/// A destination in the current model, independent of the open panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Part(Part),
    Fan(Drive),
}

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
    lens: Option<motion::Lens>,
    emphasis: f32,
    clearance: f32,
    card: f32,
    pcb: f32,
    package: f32,
    lid_lift: f32,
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
            lens: None,
            emphasis: 1.,
            clearance: 0.,
            card: 0.,
            pcb: 0.,
            package: 0.,
            lid_lift: 0.,
        }
    }
}

#[derive(Default)]
pub(super) struct View {
    camera: Camera,
    layout: FanLayout,
    editor: Option<FanSlot>,
    editor_camera: Option<Camera>,
    pulse_start: Option<Instant>,
    pub selected: Part,
    pub active_fan: Option<Drive>,
    pub hover_fan: Option<Drive>,
    hover: fan::Hover,
    fan_parent: Option<(Camera, Part)>,
    gpu_overview: Option<Camera>,
    sheet_open: bool,
    home_airflow: bool,
    pub hide_labels: bool,
    over_base: bool,
    drag: Option<(i32, i32, Camera)>,
    moved: bool,
    pan: bool,
    prefer_gpu: bool,
    quality: Quality,
    animations: bool,
    live: live::State,
    flight: Option<motion::Flight>,
    overview: Option<Camera>,
    last_move: Option<(Instant, i32, i32)>,
    velocity: (f32, f32),
    cache: RefCell<Cache>,
}
#[derive(Default)]
struct Cache {
    detail: Detail,
    sample: Option<Drive>,
    device: Option<raster::gpu::Device>,
    mesh: Option<Mesh>,
    renderer: Option<raster::gpu::Renderer>,
    software: raster::Software,
    gpu_failed: bool,
    last: Option<RenderKey>,
    image: Image,
}

#[derive(Clone, Copy, PartialEq)]
struct RenderKey {
    quality: Quality,
    camera: Camera,
    selected: Part,
    width: usize,
    height: usize,
    quick: bool,
    spinning: bool,
    airflow: bool,
    frame: live::Frame,
}
impl View {
    pub fn new(prefer_gpu: bool) -> Self {
        Self {
            prefer_gpu,
            ..Default::default()
        }
    }
    pub fn using_gpu(&self) -> bool {
        self.cache.borrow().renderer.is_some()
    }
    fn invalidate_geometry(&mut self) {
        // Discard the GPU vertex buffer, software layers and picking data
        // together. Reuse the D3D device and the live sensor frame.
        let cache = self.cache.get_mut();
        *cache = Cache {
            device: cache.device.take(),
            gpu_failed: cache.gpu_failed,
            ..Default::default()
        };
        self.over_base = false;
    }
    fn installed_selection(&self) -> Option<FanSlot> {
        self.editor.filter(|&slot| self.layout.installed(slot))
    }
    pub fn editor_target(&self) -> Option<Target> {
        self.installed_selection()
            .map(|slot| Target::Fan(Drive::Header(slot as usize)))
    }
    pub fn fan_editor(&mut self, editor: Option<FanSlot>) {
        if self.editor != editor {
            if editor.is_none() {
                self.reset_editor_angle();
            }
            self.editor = editor;
            self.pulse_start = None;
            self.finish_motion();
        }
    }
    pub fn pulsing(&self) -> bool {
        self.pulse_start.is_some()
    }
    /// Pulse independently of rotor speed. Keep a visible, steady marker
    /// when the OS requests reduced motion.
    pub fn fan_marker(&self, now: Instant) -> Option<(FanSlot, f32)> {
        let slot = self.installed_selection()?;
        let intensity = self.pulse_start.map_or(1., |start| {
            let seconds = now.saturating_duration_since(start).as_secs_f32();
            0.5 + 0.5 * (seconds * std::f32::consts::TAU / 1.4).cos()
        });
        Some((slot, intensity))
    }
    pub fn synchronize(&mut self, settings: &Settings, snap: &Snapshot, visible: bool) {
        self.quality = settings.quality;
        self.home_airflow = settings.dynamics.airflow;
        let layout = settings.dynamics.fans;
        if self.layout != layout {
            if let Some(drive) = self.active_fan {
                // Preserve relative magnification when switching 120/140 mm.
                self.camera.zoom *= drive.diameter(self.layout) / drive.diameter(layout);
            }
            self.layout = layout;
            self.invalidate_geometry();
            let removed = match self.selected {
                Part::Top => !FanSlot::TOP.iter().any(|s| layout.installed(*s)),
                Part::Side => !FanSlot::SIDE.iter().any(|s| layout.installed(*s)),
                Part::Bottom => !layout.installed(FanSlot::Bottom),
                _ => false,
            };
            if self
                .active_fan
                .and_then(Drive::slot)
                .is_some_and(|s| !layout.installed(s))
            {
                self.dismiss_fan();
                self.finish_motion();
            } else if removed {
                self.dismiss();
                self.finish_motion();
            }
        }
        if visible && self.animations && self.installed_selection().is_some() {
            self.pulse_start.get_or_insert_with(Instant::now);
        } else {
            self.pulse_start = None;
        }
        self.live.sync(settings, snap, self.animations && visible);
        if let Some(drive) = self.sample_drive() {
            self.live.isolate(drive);
        } else if !self.sheet_open && self.camera.card == 1. {
            self.live.card_only();
        } else if !self.sheet_open && self.pcb() {
            self.live.pause();
        }
    }
    pub fn spinning(&self) -> bool {
        self.live.moving()
    }
    pub fn motion_allowed(&self) -> bool {
        self.animations
    }
    pub fn fan_phase(&self, drive: mesh::Drive) -> f32 {
        self.live.frame.phases[drive.channel()]
    }
    pub fn details(&self) -> bool {
        self.active_fan.is_some() || DETAILS.contains(&self.selected)
    }
    /// Include every whole-case angle, even with labels hidden. Do not carry
    /// the overlay into a component inspection or a side sheet.
    pub fn shows_home_airflow(&self) -> bool {
        self.home_airflow && !self.sheet_open && !self.details()
    }
    pub fn can_show_labels(&self) -> bool {
        !self.details() && self.selected != Part::Bottom
    }
    pub fn labels_visible(&self) -> bool {
        !self.hide_labels && self.can_show_labels()
    }
    /// Release all scene resources before trimming the device. Lost devices
    /// are discarded; a healthy one can be reused on the next visible paint.
    pub fn suspend(&mut self) {
        self.pulse_start = None;
        self.clear_fan_hover();
        self.cancel();
        self.flight = None;
        self.live.pause();
        let cache = self.cache.get_mut();
        let device = cache.device.take();
        *cache = Cache::default();
        cache.device = device.filter(|d| d.trim());
    }
    /// Short tab switches reuse the trimmed device. Drop it after a sustained
    /// pause so that the driver can reclaim its remaining allocations.
    pub fn release_idle_device(&mut self) {
        let cache = self.cache.get_mut();
        if cache.renderer.is_none() {
            cache.device = None;
        }
    }
    pub fn angle(&self) -> Angle {
        self.camera.angle
    }
    pub fn align(&mut self, angle: Angle) {
        self.leave_fan_for_inspection();
        self.gpu_overview = None;
        let (yaw, pitch) = match angle {
            Angle::Top => (0., std::f32::consts::FRAC_PI_2),
            Angle::Left => (-std::f32::consts::FRAC_PI_2, 0.),
            Angle::Orbit => (Camera::default().yaw, Camera::default().pitch),
        };
        let target = Camera {
            angle,
            yaw,
            pitch,
            exploded: self.camera.exploded,
            ..Camera::default()
        };
        self.overview = None;
        self.goto(
            target,
            if self.details() {
                Part::Empty
            } else {
                self.selected
            },
            420,
        );
        self.cancel();
    }
    pub fn exploded(&self) -> bool {
        self.camera.exploded
    }
    pub fn toggle_explode(&mut self) {
        self.leave_fan_for_inspection();
        self.gpu_overview = None;
        self.cancel();
        let target = Camera {
            exploded: !self.camera.exploded,
            zoom: 1.,
            offset: (0., 0.),
            clearance: 0.,
            card: 0.,
            pcb: 0.,
            package: 0.,
            lid_lift: 0.,
            ..self.camera
        };
        self.overview = None;
        self.goto(
            target,
            if self.selected == Part::Case || self.details() {
                Part::Empty
            } else {
                self.selected
            },
            440,
        );
    }
    pub fn reset(&mut self) {
        self.leave_fan_for_inspection();
        self.gpu_overview = None;
        self.overview = None;
        self.goto(Camera::default(), Part::Empty, 420);
        self.cancel();
        self.hide_labels = false;
    }
    pub fn centered(&self) -> bool {
        self.camera.offset == (0., 0.) && self.camera.zoom <= 1.
    }
    pub fn down(&mut self, x: i32, y: i32, pan: bool) {
        self.clear_fan_hover();
        self.over_base = false;
        self.pan = pan;
        let camera = self.editor_pose().unwrap_or_else(|| self.drag_origin());
        self.drag = Some((x, y, camera));
        self.last_move = Some((Instant::now(), x, y));
        self.velocity = (0., 0.);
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
        if self.editor.is_some() {
            self.moved |= dx.abs() + dy.abs() > 3;
            if self.moved {
                self.editor_motion(c, dx as f32, dy as f32);
            }
            return self.moved;
        }
        if !self.moved && dx.abs() + dy.abs() > 3 {
            self.moved = true;
            self.flight = None;
            self.camera = c;
        }
        self.track_motion(x, y, Instant::now());
        if self.moved && self.pan {
            self.camera.offset = (
                (c.offset.0 + dx as f32).clamp(-310., 310.),
                (c.offset.1 + dy as f32).clamp(-215., 215.),
            );
        } else if self.moved {
            self.camera.angle = Angle::Orbit;
            let (yaw, pitch) = c.orbit_delta(-dx as f32, dy as f32);
            self.camera.yaw = c.yaw + yaw * 0.009;
            let travel = (dx as f32).hypot(dy as f32);
            let limit = (c.pitch - travel * 0.004).max(1.45);
            self.camera.pitch = (c.pitch + pitch * 0.009).clamp(-1.45, limit);
            self.orbit_lens(c, travel);
        }
        self.moved
    }
    pub fn zoom(&mut self, delta: i32, x: i32, y: i32) {
        if self.drag.is_some() {
            return;
        }
        self.over_base = false;
        if let Some(camera) = self.editor_pose() {
            self.editor_zoom(camera, delta, x, y);
            return;
        }
        let mut target = self.camera;
        let c = &mut target;
        self.clear_fan_hover();
        let (min, max) = if let Some(drive) = self.active_fan {
            let initial = self.fan_camera(drive, false).zoom;
            (initial * 0.58, initial * 1.75)
        } else if c.package == 1. {
            (4., 15.)
        } else {
            (0.64, 2.25 + (c.pcb + c.card) * 1.3)
        };
        let zoom = (c.zoom * 1.12f32.powf(delta as f32 / 120.)).clamp(min, max);
        let k = zoom / c.zoom;
        let center = (WIDTH as f32 * 0.5, HEIGHT as f32 * CENTER_Y);
        c.offset = if zoom <= 1.001 {
            (if self.details() { -180. } else { 0. }, 0.)
        } else {
            (
                (c.offset.0 * k + (x as f32 - center.0) * (1. - k)).clamp(-310., 310.),
                (c.offset.1 * k + (y as f32 - center.1) * (1. - k)).clamp(-215., 215.),
            )
        };
        c.zoom = zoom;
        self.goto(target, self.selected, 145);
    }
    pub fn cancel(&mut self) {
        if self.editor.is_none() && self.drag.is_some() && self.moved {
            self.camera.lens = None;
        }
        self.over_base = false;
        self.drag = None;
        self.last_move = None;
    }
    pub fn pick(&self, x: i32, y: i32) -> Part {
        // Sheets hide the overview labels even if the user's label switch is on.
        self.cache
            .borrow()
            .image
            .pick(x, y, !self.sheet_open && self.labels_visible())
    }
    /// A sheet hides the labels. A floating menu moves the right column
    /// but must not expose the case behind an inspector or fan editor.
    pub fn overlay_target(&self, x: i32, y: i32, menu_bottom: Option<i32>) -> Option<Target> {
        if self.editor.is_some() || self.animating() || (!self.sheet_open && self.details()) {
            return None;
        }
        let cache = self.cache.borrow();
        if menu_bottom.is_some()
            && self.labels_visible()
            && let Some(label) = cache
                .image
                .placed_labels(menu_bottom)
                .find(|l| l.contains(x, y))
        {
            return Some(match (label.slot, label.part) {
                (Some(slot), _) => Target::Fan(Drive::Header(slot as usize)),
                (_, Part::Fan) => Target::Fan(Drive::Cpu),
                (_, part) => Target::Part(part),
            });
        }
        let part = cache.image.pick(x, y, false);
        match part {
            Part::Case | Part::Empty => None,
            Part::Gpu => Some(Target::Part(Part::Gpu)),
            _ => Some(
                cache
                    .image
                    .fan_at(x, y, false)
                    .map_or(Target::Part(part), Target::Fan),
            ),
        }
    }

    /// Direct navigation never toggles the destination off. In particular
    /// selecting the same part while closing a sheet restores its camera.
    pub fn focus_target(&mut self, target: Target) {
        match target {
            Target::Fan(drive) if self.active_fan != Some(drive) => self.inspect_fan(drive),
            Target::Part(Part::Memory) if self.selected == Part::Memory && self.board_rear() => {
                self.flip_board();
            }
            Target::Part(part)
                if part != self.selected && !matches!(part, Part::Empty | Part::Display) =>
            {
                self.inspect(part, 0, 0);
            }
            _ => {}
        }
    }
    pub fn board_target(&self, x: i32, y: i32) -> Option<Part> {
        let pins = self.cache.borrow().image.board_pins;
        [(0, Part::Cpu), (3, Part::Memory)]
            .into_iter()
            .find_map(|(i, part)| {
                let (u, v) = pins[i]?;
                ((u - x).abs() <= 48 && (v - y).abs() <= 23).then_some(part)
            })
    }
    pub fn slot_at(&self, x: i32, y: i32) -> Option<usize> {
        self.cache
            .borrow()
            .image
            .board_tags
            .iter()
            .find_map(|&(name, u, v)| {
                let index = slot_index(name)?;
                let (cx, cy) = Image::slot_caption(u, v);
                let marker = (x - u).abs() <= 25 && (y - v).abs() <= 16;
                let caption = (cx..cx + 76).contains(&x) && (cy..cy + 40).contains(&y);
                (marker || caption).then_some(index)
            })
    }
    /// Only an unmodified left click on the visible base requests its settings.
    /// Retain the current part selection so it is still there on return.
    pub fn up(&mut self, x: i32, y: i32) -> bool {
        if self.drag.is_none() {
            return false;
        }
        let moved = self.motion(x, y);
        if moved {
            self.glide(Instant::now());
        }
        self.cancel();
        if moved || self.pan {
            return false;
        }
        let part = self.pick(x, y);
        if self.active_fan.is_some() {
            if part == Part::Empty {
                self.dismiss_fan();
            }
            return false;
        }
        // Do not let a click on a GPU rotor toggle the card closed. Drags
        // still follow the normal orbit/pan path above.
        if self.on_card_rotor(x, y) {
            return false;
        }
        if let Some(drive) = self.case_fan_at(x, y)
            && !matches!(drive, Drive::Gpu(_))
        {
            self.inspect_fan(drive);
            return false;
        }
        if part == Part::Display {
            return true;
        }
        self.inspect(part, x, y);
        false
    }
    // Use the destination, not the interpolated zoom or the frame's transient
    // selection. A camera flight should require at most one mesh upload.
    fn scene_detail(&self, previous: Detail) -> Detail {
        if self.sample_drive().is_some() {
            return Detail::Full;
        }
        if self.selected != Part::Empty {
            return Detail::Focus(if is_board_view(self.selected) {
                Part::Board
            } else {
                self.selected.selection()
            });
        }
        // Hysteresis wider than a wheel detent keeps the current buffer when
        // fine-tuning around a boundary. GPU presets only affect pixel shading.
        let zoom = self.camera.zoom;
        if zoom >= 1.85 || (previous == Detail::Full && zoom >= 1.62) {
            Detail::Full
        } else if zoom >= 1.35
            || (matches!(previous, Detail::Exterior | Detail::Full) && zoom >= 1.20)
        {
            Detail::Exterior
        } else {
            Detail::Overview
        }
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
        let (camera, selected) = if let Some(f) = &self.flight {
            f.frame()
        } else if let Some(x) = preview_center {
            let mut camera = self.editor_pose().unwrap_or_default();
            camera.offset.0 += (x - WIDTH / 2) as f32;
            (camera, Part::Empty)
        } else {
            (self.camera, self.selected)
        };
        let sample = self.sample_drive();
        let selected = if sample.is_some() {
            Part::Empty
        } else {
            selected
        };
        let quick = (self.dragging() && self.moved) || (self.animating() && !self.using_gpu());
        let frame = self.live.frame;
        let key = RenderKey {
            quality: self.quality,
            camera,
            selected,
            width,
            height,
            quick,
            spinning: self.spinning(),
            airflow: self.editor.is_some()
                || matches!(sample, Some(Drive::Cpu | Drive::Header(_)))
                || (preview_center.is_none()
                    && ((self.selected == Part::Gpu
                        && selected == Part::Gpu
                        && camera.card == 1.)
                        || (self.shows_home_airflow() && !DETAILS.contains(&selected)))),
            frame,
        };
        let mut cache = self.cache.borrow_mut();
        let detail = self.scene_detail(cache.detail);
        let changed = cache.detail != detail || cache.sample != sample;
        cache.detail = detail;
        cache.sample = sample;
        let Cache {
            detail: _,
            sample: _,
            mesh,
            device,
            renderer,
            software,
            gpu_failed,
            last,
            image,
        } = &mut *cache;
        if changed || *last != Some(key) {
            let build = || match sample {
                Some(drive) => Mesh::drive_preview(self.layout, drive),
                None => mesh::case_detailed(self.layout, detail),
            };
            if changed {
                // Recompute the entire image, hit IDs and LED coverage. No
                // partial fan update can safely span two different meshes.
                *last = None;
                *mesh = None;
                *software = Default::default();
                if renderer
                    .as_mut()
                    .is_some_and(|r| r.replace_scene(&build()).is_err())
                {
                    *renderer = None;
                    *device = None;
                    *gpu_failed = true;
                }
            }
            if self.prefer_gpu && !*gpu_failed && renderer.is_none() {
                if device.is_none() {
                    *device = raster::gpu::Device::new().ok();
                }
                // D3D owns immutable vertex data once uploaded. Keep a second
                // mesh in system RAM only if software rasterization is needed.
                *renderer = device
                    .as_ref()
                    .and_then(|d| raster::gpu::Renderer::new(d, &build()).ok());
            }
            if !renderer
                .as_mut()
                .is_some_and(|r| r.draw(key, *last, image).is_ok())
            {
                *renderer = None;
                *device = None;
                *gpu_failed = self.prefer_gpu;
                *image = software.render(mesh.get_or_insert_with(build), key);
            }
            *last = Some(key);
        }
        image.update(led, self.over_base && preview_center.is_none());
        paint(image);
    }
}

const CENTER_Y: f32 = 0.483;

pub(super) fn slot_index(text: &str) -> Option<usize> {
    ["M2_1", "M2_2", "M2_3", "M2_4"]
        .iter()
        .position(|&v| text == v)
}

/// A standalone hardware check. Never start a collector or fall back silently.
pub(super) fn check_renderer() -> std::io::Result<()> {
    let graphics_error =
        |e: windows::core::Error| std::io::Error::other(format!("Direct3D 11: {e}"));
    let device = raster::gpu::Device::new().map_err(graphics_error)?;
    let mut gpu = raster::gpu::Renderer::new(&device, &mesh::case()).map_err(graphics_error)?;
    let adapter = gpu.adapter_name().map_err(graphics_error)?;
    let image = gpu
        .render(
            Camera::default(),
            Part::Empty,
            WIDTH as usize,
            HEIGHT as usize,
            false,
            live::Frame::default(),
        )
        .map_err(graphics_error)?;
    if !(0..HEIGHT).any(|y| image.pick(WIDTH / 2, y, false) == Part::Display) {
        return Err(std::io::Error::other("未检测到数显底座的渲染结果"));
    }
    println!("Direct3D 11 OK | {adapter} | {WIDTH}x{HEIGHT}");
    Ok(())
}

/// The same fixed field and missing-value policies as the controller. A
/// missing PSU sensor is shown as unknown in the UI and never as a reading.
pub(super) fn readings(s: &Settings, snap: &Snapshot) -> [Option<u16>; 4] {
    let m = match s.mode {
        Mode::Cpu => snap.cpu,
        Mode::Gpu => snap.gpu,
        Mode::Psu => None,
    };
    [
        m.map(|v| s.unit.display(v.temp_c)),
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
    pub slot: Option<FanSlot>,
}
impl Label {
    fn contains(&self, x: i32, y: i32) -> bool {
        let (l, t) = self.pos;
        (l..l + 132).contains(&x) && (t..t + 81).contains(&y)
    }
}
const fn tag(part: Part, x: i32, y: i32, pin: V) -> Label {
    Label {
        part,
        pos: (x, y),
        pin,
        slot: None,
    }
}
impl Angle {
    pub fn labels(self, layout: FanLayout) -> Vec<Label> {
        if self == Self::Orbit {
            return vec![
                tag(Part::Psu, 56, 114, V(-83., mesh::PSU_CENTER.1, -21.)),
                tag(Part::Cpu, 56, 340, V(-64., -44., 91.)),
                tag(Part::Gpu, 772, 191, V(mesh::board::PCIE_X + 48., 68., 40.)),
                tag(Part::Fan, 772, 448, V(15., -100., 80.)),
            ];
        }
        let mut labels = vec![tag(Part::Psu, 56, 143, mesh::PSU_CENTER)];
        let mut fan = |slot, part, x, y| {
            if layout.installed(slot) {
                labels.push(Label {
                    slot: Some(slot),
                    ..tag(part, x, y, mesh::fan_center(layout, slot))
                });
            }
        };
        if self == Self::Top {
            fan(FanSlot::TopLeft, Part::Top, 56, 380);
            fan(FanSlot::TopRight, Part::Top, 772, 380);
        } else {
            for (slot, y) in FanSlot::SIDE.into_iter().zip([120, 258, 396]) {
                fan(slot, Part::Side, 772, y);
            }
        }
        labels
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
