//! The layout camera is independent of the inspected part under the sheet.
//! Its offsets are relative to the left pane, including while dragging.
use super::{CENTER_Y, Camera, Drive, FanSlot, HEIGHT, Part, V, View, WIDTH};

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::ui) struct FanFlow {
    /// Logical model coordinates, without the window header.
    pub center: (f32, f32),
    /// Signed cosine of the flow direction with the local viewing ray.
    pub toward_eye: f32,
    pub radius: f32,
    /// Larger values are nearer the eye.
    pub depth: f32,
    /// Homogeneous displacement columns relative to the projected hub.
    pub(in crate::ui) basis: [V; 3],
}

impl FanFlow {
    #[cfg(test)]
    pub(super) fn direction(&self) -> (f32, f32) {
        let V(x, y, _) = self.basis[2];
        let length = x.hypot(y);
        if length < 1e-3 {
            (0., 0.)
        } else {
            (x / length, y / length)
        }
    }

    /// Logical pixels for a point in fan radii. The two in-plane axes
    /// are fixed to the mount. Positive z follows the actual airflow.
    #[inline]
    pub(in crate::ui) fn point(&self, u: f32, v: f32, z: f32) -> (f32, f32) {
        let [a, b, c] = self.basis;
        let V(dx, dy, dw) = a * u + b * v + c * z;
        let scale = (1. + dw).recip();
        (self.center.0 + dx * scale, self.center.1 + dy * scale)
    }
}

impl View {
    pub(super) fn editor_pose(&self) -> Option<Camera> {
        let slot = self.editor?;
        Some(self.editor_camera.unwrap_or_else(|| {
            let (yaw, pitch) = match slot {
                FanSlot::TopLeft | FanSlot::TopRight => (0.22, 1.16),
                FanSlot::Bottom => (0.18, -1.05),
                _ => (-1.23, 0.10),
            };
            Camera {
                yaw,
                pitch,
                zoom: 0.96,
                ..Camera::default()
            }
        }))
    }

    /// A model click selects a new row without turning the model away.
    pub fn keep_editor_angle(&mut self) {
        self.editor_camera = self.editor_pose();
    }

    pub fn reset_editor_angle(&mut self) {
        self.cancel();
        self.editor_camera = None;
    }

    pub fn overview_editor_angle(&mut self) {
        self.cancel();
        self.editor_camera = Some(Camera {
            // Leave room above the roof for the exhaust to dissipate.
            yaw: -0.648,
            pitch: 0.279,
            zoom: 0.91,
            ..Camera::default()
        });
    }

    pub(super) fn editor_motion(&mut self, mut c: Camera, dx: f32, dy: f32) {
        if self.pan {
            c.offset = (
                (c.offset.0 + dx).clamp(-152., 152.),
                (c.offset.1 + dy).clamp(-214., 214.),
            );
        } else {
            c.yaw -= dx * 0.009;
            c.pitch = (c.pitch + dy * 0.009).clamp(-1.45, 1.45);
        }
        self.editor_camera = Some(c);
    }

    pub(super) fn editor_zoom(&mut self, mut c: Camera, delta: i32, x: i32, y: i32) {
        let zoom = (c.zoom * 1.12f32.powf(delta as f32 / 120.)).clamp(0.64, 1.9);
        if zoom <= 1. {
            c.offset = (0., 0.);
        } else if let Some(last) = self.cache.borrow().last {
            // Anchor to the projected centre in the rendered pane, not to
            // the centre of the window behind the editor.
            let cx = WIDTH as f32 * 0.5 + last.camera.offset.0;
            let cy = HEIGHT as f32 * CENTER_Y + last.camera.offset.1;
            let k = 1. - zoom / c.zoom;
            c.offset = (
                (c.offset.0 + (x as f32 - cx) * k).clamp(-152., 152.),
                (c.offset.1 + (y as f32 - cy) * k).clamp(-214., 214.),
            );
        }
        c.zoom = zoom;
        self.editor_camera = Some(c);
    }

    /// Return true only for an unmodified left click. Never inspect a part
    /// or start an orbit on the main camera while the layout is open.
    pub fn editor_up(&mut self, x: i32, y: i32) -> bool {
        let click = self.editor.is_some() && self.dragging() && !self.motion(x, y) && !self.pan;
        self.cancel();
        click
    }

    pub fn editor_slot_at(&self, x: i32, y: i32) -> Option<FanSlot> {
        self.editor?;
        self.cache
            .borrow()
            .image
            .fan_at(x, y, false)
            .and_then(Drive::slot)
            .filter(|&slot| self.layout.installed(slot))
    }

    /// A hidden hub must not steal a click from a foreground part.
    /// Outside the small projected hub region, use normal mesh picking.
    pub fn editor_flow_at(&self, x: i32, y: i32, all: bool) -> Option<FanSlot> {
        let selected = self.editor?;
        let cache = self.cache.borrow();
        FanSlot::ORDER
            .into_iter()
            .filter(|&s| (all || s == selected) && self.layout.installed(s))
            .filter_map(|s| {
                let flow = cache.image.fan_flow(s)?;
                let dx = flow.center.0 - x as f32;
                let dy = flow.center.1 - y as f32;
                if dx * dx + dy * dy > 18. * 18. {
                    return None;
                }
                let image = &cache.image;
                if !image.scene_depth.is_empty() {
                    if !(0..WIDTH).contains(&x) || !(0..HEIGHT).contains(&y) {
                        return None;
                    }
                    let px = x as usize * image.width / WIDTH as usize;
                    let py = y as usize * image.height / HEIGHT as usize;
                    let depth = image.scene_depth[py * image.width + px];
                    image
                        .volume(super::Vent::Case(s), false)?
                        .visibility(px, py, depth)?;
                }
                Some((s, flow.depth))
            })
            .max_by(|&(a, za), &(b, zb)| {
                za.total_cmp(&zb)
                    .then_with(|| (a == selected).cmp(&(b == selected)))
            })
            .map(|(s, _)| s)
    }

    pub fn editor_background(&self, x: i32, y: i32) -> bool {
        let cache = self.cache.borrow();
        self.editor.is_some()
            && cache.last.is_some()
            && cache.image.pick(x, y, false) == Part::Empty
    }
}
