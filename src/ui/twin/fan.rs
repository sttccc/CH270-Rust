//! Single-fan navigation and short-lived pointer feedback. Drive identifies
//! the tachometer, regardless of where that rotor sits in the current mesh.
use super::{CENTER_Y, Camera, Drive, FanSlot, HEIGHT, Instant, Part, View, WIDTH, raster};
use std::time::Duration;

const HINT_DELAY: Duration = Duration::from_millis(300);
const FADE: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(super) struct Hover {
    cursor: Option<(i32, i32)>,
    start: Option<Instant>,
    opacity: f32,
    fade_from: f32,
    hint: bool,
}

impl View {
    pub fn gpu_pins(&self) -> [Option<(i32, i32)>; 4] {
        self.cache.borrow().image.gpu_pins
    }

    pub fn fan_at(&self, x: i32, y: i32) -> Option<Drive> {
        if self.active_fan.is_some()
            || self.sheet_open
            || self.animating()
            || (self.details() && self.camera.card != 1.)
        {
            return None;
        }
        self.cache
            .borrow()
            .image
            .fan_at(x, y, self.labels_visible())
    }

    pub(super) fn sample_drive(&self) -> Option<Drive> {
        if self.editor.is_some() {
            self.sample_slot().map(|s| Drive::Header(s as usize))
        } else if self.sheet_open {
            None
        } else {
            self.active_fan
        }
    }

    pub(super) fn fan_camera(&self, drive: Drive, outside: bool) -> Camera {
        Camera {
            yaw: if outside {
                std::f32::consts::PI - 0.32
            } else {
                0.32
            },
            pitch: 0.18,
            zoom: 326. / drive.diameter(self.layout),
            offset: (-186., 11.),
            ..Default::default()
        }
    }

    // Project the local intake axis into client coordinates. Unlike a fixed
    // left/right arrow this also tracks the back of a fan after orbiting.
    pub fn fan_pose(&self) -> (i32, i32, f32, f32, f32, f32) {
        let c = self.flight.as_ref().map_or(self.camera, |f| f.frame().0);
        let (sy, cy) = c.yaw.sin_cos();
        let (sp, cp) = c.pitch.sin_cos();
        let diameter = self
            .active_fan
            .map_or(0., |drive| drive.diameter(self.layout));
        (
            (WIDTH as f32 * 0.5 + c.offset.0).round() as i32,
            (HEIGHT as f32 * CENTER_Y + c.offset.1).round() as i32,
            diameter * raster::lens(c).scale * 0.5,
            cy * cp,
            -sy,
            cy * sp,
        )
    }

    pub fn inspect_fan(&mut self, drive: Drive) {
        if drive.slot().is_some_and(|s| !self.layout.installed(s))
            || matches!(drive, Drive::Header(_) if drive.slot().is_none())
            || matches!(drive, Drive::Gpu(3..))
        {
            return;
        }
        let switching = self.active_fan.is_some();
        if !switching {
            self.fan_parent = Some((self.camera, self.selected));
        }
        self.clear_fan_hover();
        self.active_fan = Some(drive);
        let target = self.fan_camera(drive, false);
        // Local geometry is already centred. Never interpolate a close-up
        // using the PCB's quarter turn or the case's exploded transforms.
        self.finish_motion();
        self.selected = Part::Fan;
        self.camera = Camera {
            yaw: if switching { -0.22 } else { 0.64 },
            zoom: target.zoom * if switching { 0.90 } else { 0.64 },
            offset: (
                target.offset.0 + if switching { 28. } else { 60. },
                target.offset.1,
            ),
            ..target
        };
        self.goto(target, Part::Fan, if switching { 235 } else { 370 });
    }

    pub fn cycle_fan(&mut self, delta: i32) {
        let Some(current) = self.active_fan else {
            return;
        };
        let gpu_only = self.fan_parent.is_some_and(|(c, _)| c.card == 1.);
        let mut drives = vec![];
        if !gpu_only {
            drives.extend(
                FanSlot::ORDER
                    .into_iter()
                    .filter(|&s| self.layout.installed(s))
                    .map(|s| Drive::Header(s as usize)),
            );
            drives.push(Drive::Cpu);
        }
        drives.extend((0..3).map(Drive::Gpu));
        if !gpu_only {
            drives.push(Drive::Psu);
        }
        if let Some(i) = drives.iter().position(|&d| d == current) {
            self.inspect_fan(drives[(i as i32 + delta).rem_euclid(drives.len() as i32) as usize]);
        }
    }

    pub fn flip_fan(&mut self) {
        if let Some(drive) = self.active_fan {
            let mut target = self.fan_camera(drive, self.fan_pose().3 >= 0.);
            target.zoom = self.camera.zoom;
            target.offset = self.camera.offset;
            self.goto(target, Part::Fan, 460);
        }
    }

    pub(super) fn leave_fan_for_inspection(&mut self) {
        if let Some((parent, part)) = self.fan_parent.take() {
            self.finish_motion();
            self.camera = parent;
            self.selected = part;
        }
        self.active_fan = None;
    }

    pub(super) fn dismiss_fan(&mut self) -> bool {
        if self.active_fan.is_none() {
            return false;
        }
        self.leave_fan_for_inspection();
        let target = self.camera;
        self.camera.zoom *= 1.08;
        self.goto(target, self.selected, 230);
        true
    }

    pub fn clear_fan_hover(&mut self) {
        self.hover_fan = None;
        self.hover = Hover::default();
    }

    pub fn hover_opacity(&self) -> f32 {
        self.hover.opacity
    }

    pub fn fan_hint(&self) -> Option<(i32, i32)> {
        self.hover.cursor.filter(|_| self.hover.hint)
    }

    /// Return Some only when the window should repaint. Leaving a rotor
    /// retains the contour briefly, but immediately hides its tooltip.
    pub fn hover(&mut self, cursor: Option<(i32, i32)>) -> Option<bool> {
        let over = cursor.is_some_and(|(x, y)| self.pick(x, y) == Part::Display);
        let base_changed = std::mem::replace(&mut self.over_base, over) != over;
        let fan = cursor.and_then(|(x, y)| self.fan_at(x, y));
        let entering = fan.is_some();
        let changed =
            if self.hover.cursor.is_some() != entering || (entering && self.hover_fan != fan) {
                self.hover.hint = false;
                self.hover.fade_from = self.hover.opacity;
                self.hover.start = Some(Instant::now());
                if entering {
                    self.hover_fan = fan;
                    self.hover.opacity = if self.animations { 0.18 } else { 1. };
                } else if !self.animations {
                    self.clear_fan_hover();
                }
                true
            } else {
                self.hover.hint && self.hover.cursor != cursor
            };
        self.hover.cursor = cursor.filter(|_| entering);
        (base_changed || changed).then_some(over || entering)
    }

    /// The hover timer is independent of fan RPM and stops once the tooltip
    /// is visible. No continuous redraw is needed for a stationary pointer.
    pub fn hover_tick(&mut self, now: Instant) -> bool {
        let Some(start) = self.hover.start else {
            return false;
        };
        let elapsed = now.saturating_duration_since(start);
        let t = (elapsed.as_secs_f32() / FADE.as_secs_f32()).min(1.);
        if self.hover.cursor.is_some() {
            if self.animations {
                self.hover.opacity = 0.18 + t * 0.82;
            }
            if elapsed >= HINT_DELAY {
                self.hover.hint = true;
                self.hover.start = None;
            }
        } else if elapsed >= FADE {
            self.clear_fan_hover();
        } else {
            self.hover.opacity = self.hover.fade_from * (1. - t);
        }
        self.hover.start.is_some()
    }
}
