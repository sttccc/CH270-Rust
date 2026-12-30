//! Fans share part IDs with their row or housing. First consult the visible
//! surface, then intersect only that part's fan mounts. No extra ID target or
//! per-frame readback is needed when the blades move.
use super::{Camera, DIST, HEIGHT, Image, Part, Projection, V, WIDTH, graphics};
use ch270::{
    chassis::{CPU_FAN, Drive, PSU_FAN, fan_center},
    model::{FanLayout, FanSlot},
};
use std::f32::consts::TAU;

const X: V = V(1., 0., 0.);
const Y: V = V(0., 1., 0.);
const Z: V = V(0., 0., 1.);

#[derive(Default)]
pub(super) struct FanMap {
    layout: FanLayout,
    camera: Camera,
}

impl FanMap {
    pub(super) fn new(layout: FanLayout, camera: Camera) -> Self {
        Self { layout, camera }
    }
}

struct Ray {
    plane: V,
    toward_eye: V,
}

impl Ray {
    fn at(image: &Image, p: &Projection, x: i32, y: i32) -> Self {
        // Invert Projection::point at depth zero. Positive distance along
        // the ray is nearer the viewer, including in orthographic views.
        let x = x as f32 * image.width as f32 / WIDTH as f32;
        let y = y as f32 * image.height as f32 / HEIGHT as f32;
        Self::pixel(p, x, y)
    }

    fn pixel(p: &Projection, x: f32, y: f32) -> Self {
        let plane = (p.right * (x - p.width) + p.up * (p.height - y)) * p.scale.recip();
        Self {
            plane,
            toward_eye: p.eye - plane * (p.perspective / DIST),
        }
    }

    // The frame is selectable from its edge as well as from either face.
    // Adjacent fans can overlap in projection. Prefer the frontmost frame.
    fn depth(&self, center: V, axis: V, radius: f32) -> Option<f32> {
        let mut back = f32::NEG_INFINITY;
        let mut front = f32::INFINITY;
        for (basis, half) in [(axis, 12.5), (Z, radius), (axis.cross(Z), radius)] {
            let delta = (center - self.plane).dot(basis);
            let slope = self.toward_eye.dot(basis);
            if slope.abs() < 1e-6 {
                if delta.abs() > half {
                    return None;
                }
                continue;
            }
            let a = (delta - half) / slope;
            let b = (delta + half) / slope;
            back = back.max(a.min(b));
            front = front.min(a.max(b));
        }
        (front >= back).then_some(front)
    }

    fn row(&self, layout: FanLayout, p: &Projection, part: Part) -> Option<Drive> {
        let (slots, axis): (&[FanSlot], V) = match part {
            Part::Bottom => (&[FanSlot::Bottom], Y),
            Part::Top => (&FanSlot::TOP, Y),
            Part::Side => (&FanSlot::SIDE, X),
            _ => return None,
        };
        let shift = p.offset(part);
        slots
            .iter()
            .copied()
            .filter(|&s| layout.installed(s))
            .filter_map(|slot| {
                let center = fan_center(layout, slot) + shift;
                let depth = self.depth(center, axis, layout.diameter(slot) as f32 * 0.5)?;
                Some((depth, Drive::Header(slot as usize)))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, drive)| drive)
    }
}

// Use the actual aperture at the front of the housing. Projecting the
// spindle's midpoint instead makes a tilted fan steal clicks from its bezel.
struct Rim {
    part: Part,
    center: V,
    axis: V,
    radius: f32,
}

impl Rim {
    fn new(layout: FanLayout, p: &Projection, drive: Drive) -> Option<Self> {
        let (part, center, axis, depth) = match drive {
            Drive::Cpu => (Part::Fan, CPU_FAN, Y, 11.4),
            Drive::Psu => (Part::Psu, PSU_FAN, Z, 15.),
            Drive::Gpu(i) => (Part::Gpu, *graphics::FAN_CENTERS.get(i)?, X, 8.3),
            Drive::Header(_) => {
                let slot = drive.slot().filter(|&s| layout.installed(s))?;
                let (part, axis) = match slot {
                    FanSlot::TopLeft | FanSlot::TopRight => (Part::Top, Y),
                    FanSlot::Bottom => (Part::Bottom, Y),
                    _ => (Part::Side, X),
                };
                (part, fan_center(layout, slot), axis, 11.9)
            }
        };
        let center = center + p.offset(part);
        let facing = (p.eye - center * (p.perspective / DIST)).dot(axis);
        if p.hidden(part) || (matches!(part, Part::Gpu | Part::Psu) && facing <= 0.) {
            return None;
        }
        Some(Self {
            part,
            center: center + axis * (depth * facing.signum()),
            axis,
            radius: drive.diameter(layout) * 0.475,
        })
    }

    fn contains(&self, ray: &Ray) -> bool {
        ray.toward_eye.dot(self.axis) > 1e-6
            && self.distance_squared(ray) <= self.radius * self.radius
    }

    fn distance_squared(&self, ray: &Ray) -> f32 {
        let slope = ray.toward_eye.dot(self.axis);
        if slope.abs() < 1e-6 {
            return f32::INFINITY;
        }
        let delta = self.center - ray.plane;
        let v = delta - ray.toward_eye * (delta.dot(self.axis) / slope);
        v.dot(v)
    }
}

impl Image {
    /// Project the selected aperture onto the presentation buffer only.
    /// A stationary scene can pulse without re-rendering or accumulating tint.
    pub(in crate::ui) fn highlight_fan(&self, pixels: &mut [u32], slot: FanSlot, pulse: f32) {
        let p = Projection::new(self.fan_map.camera, self.width, self.height);
        let drive = Drive::Header(slot as usize);
        let Some(rim) = Rim::new(self.fan_map.layout, &p, drive) else {
            return;
        };
        // Bound the work by the projected fan frame, including the bottom
        // intake where the near face is on the negative side of the axis.
        let u = rim.axis.cross(Z);
        let mut x0 = self.width;
        let mut y0 = self.height;
        let (mut x1, mut y1) = (0, 0);
        for corner in [u + Z, u - Z, Z - u, (u + Z) * -1.] {
            let V(x, y, _) = p.point(rim.center + corner * rim.radius);
            x0 = x0.min(x as usize);
            y0 = y0.min(y as usize);
            x1 = x1.max(x.ceil() as usize);
            y1 = y1.max(y.ceil() as usize);
        }
        let fill = 0.06 + 0.44 * pulse;
        let edge = 0.35 + 0.65 * pulse;
        for y in y0..y1.min(self.height) {
            for x in x0..x1.min(self.width) {
                let ray = Ray::pixel(&p, x as f32 + 0.5, y as f32 + 0.5);
                let d = rim.distance_squared(&ray);
                if d > rim.radius * rim.radius {
                    continue;
                }
                let i = y * self.width + x;
                let inset = rim.radius - d.sqrt();
                let band = (1.8 - (inset - 1.8).abs()) * p.scale;
                // Keep blade detail visible through the tint. The continuous
                // rim also identifies the fan behind a perforated panel.
                let tint = if self.ids[i] == rim.part {
                    fill
                } else {
                    0.25 * fill
                };
                let alpha = tint + (edge - tint) * band.clamp(0., 1.);
                pixels[i] = super::mix(pixels[i], 0x00d9b2, (alpha * 256.) as u32);
            }
        }
    }

    pub(in crate::ui) fn fan_at(&self, x: i32, y: i32, labels: bool) -> Option<Drive> {
        if labels && let Some(label) = self.label_at(x, y) {
            return label
                .slot
                .map(|s| Drive::Header(s as usize))
                .or_else(|| (label.part == Part::Fan).then_some(Drive::Cpu));
        }
        let part = self.surface(x, y);
        let layout = self.fan_map.layout;
        match part {
            Part::Fan => return Some(Drive::Cpu),
            // The bottom filter shares the fan's part ID. Its exposed
            // edges should still open the overview of the intake.
            Part::Top | Part::Side | Part::Bottom | Part::Gpu | Part::Psu => {}
            _ => return None,
        }
        let p = Projection::new(self.fan_map.camera, self.width, self.height);
        let ray = Ray::at(self, &p, x, y);
        let hit =
            |&drive: &Drive| Rim::new(layout, &p, drive).is_some_and(|rim| rim.contains(&ray));
        match part {
            Part::Psu => hit(&Drive::Psu).then_some(Drive::Psu),
            Part::Gpu => (0..graphics::FAN_CENTERS.len()).map(Drive::Gpu).find(hit),
            _ => ray.row(layout, &p, part),
        }
    }

    /// Consecutive pairs are individual visible line segments in logical
    /// canvas pixels. Gaps at occluding hardware must not be joined.
    pub(in crate::ui) fn fan_outline(&self, drive: Drive) -> Vec<(i32, i32)> {
        if self.width == 0 || self.height == 0 {
            return Vec::new();
        }
        let p = Projection::new(self.fan_map.camera, self.width, self.height);
        let Some(rim) = Rim::new(self.fan_map.layout, &p, drive) else {
            return Vec::new();
        };
        let u = if rim.axis.0 != 0. { Y } else { X };
        let v = rim.axis.cross(u);
        const STEPS: usize = 80;
        let point = |i| {
            let (s, c) = (TAU * (i % STEPS) as f32 / STEPS as f32).sin_cos();
            let a = p.point(rim.center + (u * c + v * s) * rim.radius);
            (
                (a.0 * WIDTH as f32 / self.width as f32).round() as i32,
                (a.1 * HEIGHT as f32 / self.height as f32).round() as i32,
            )
        };
        let mut result = Vec::with_capacity(STEPS * 2);
        let inside = |(x, y)| (0..WIDTH).contains(&x) && (0..HEIGHT).contains(&y);
        let row = matches!(rim.part, Part::Top | Part::Side);
        let mut a = point(0);
        for i in 1..=STEPS {
            let b = point(i);
            let (x, y) = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
            if a != b
                && inside(a)
                && inside(b)
                && self.surface(x, y) == rim.part
                && (!row
                    || Ray::at(self, &p, x, y).row(self.fan_map.layout, &p, rim.part)
                        == Some(drive))
            {
                result.extend([a, b]);
            }
            a = b;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::twin::{Angle, View};
    use ch270::model::{Settings, SideSize};

    #[test]
    fn edge_on_rows_pick_the_nearest_installed_frame() {
        let p = Projection::new(Camera::default(), WIDTH as usize, HEIGHT as usize);
        let mut layout = FanLayout::default();
        let center = fan_center(layout, FanSlot::TopLeft);
        let mut ray = Ray {
            plane: V(0., center.1, center.2),
            toward_eye: X,
        };
        let left = Drive::Header(FanSlot::TopLeft as usize);
        let right = Drive::Header(FanSlot::TopRight as usize);
        assert_eq!(ray.row(layout, &p, Part::Top), Some(right));
        ray.toward_eye = X * -1.;
        assert_eq!(ray.row(layout, &p, Part::Top), Some(left));
        layout.positions[FanSlot::TopLeft as usize].installed = false;
        assert_eq!(ray.row(layout, &p, Part::Top), Some(right));
        layout.positions[FanSlot::TopRight as usize].installed = false;
        assert_eq!(ray.row(layout, &p, Part::Top), None);
    }

    #[test]
    fn fan_rows_resolve_the_slot_from_both_label_and_visible_hub() {
        let mut v = View::default();
        let mut s = Settings::default();
        s.dynamics.fans.positions[FanSlot::SideMiddle as usize].installed = true;
        for (angle, size, count) in [
            (Angle::Top, SideSize::Mm120, 2),
            (Angle::Left, SideSize::Mm120, 3),
            (Angle::Left, SideSize::Mm140, 2),
        ] {
            s.dynamics.fans.side = size;
            v.synchronize(&s, &Default::default(), true);
            v.align(angle);
            for (w, h) in [(480, 316), (1200, 790)] {
                v.draw(w, h, None, None, |img| {
                    let mut seen = 0;
                    for (tag, anchor) in img.labels.iter().zip(img.anchors) {
                        let (x, y) = tag.pos;
                        let d = tag.slot.map(|s| Drive::Header(s as usize));
                        assert_eq!(img.fan_at(x + 30, y + 20, true), d);
                        if let Some(d) = d {
                            let (x, y) = anchor.unwrap();
                            assert_eq!(img.fan_at(x, y, false), Some(d));
                            assert!(img.fan_outline(d).len() > 64);
                            seen += 1;
                        }
                    }
                    assert_eq!(seen, count);
                    if size == SideSize::Mm140 {
                        assert!(
                            img.fan_outline(Drive::Header(FanSlot::SideMiddle as usize))
                                .is_empty()
                        );
                    }
                });
            }
        }
    }

    #[test]
    fn case_gpu_rotors_open_the_card_and_keep_their_own_hover_channel() {
        let mut v = View::default();
        v.camera.yaw = 1.15;
        v.camera.pitch = 0.05;
        v.toggle_explode();
        let case = v.camera;
        for (i, center) in graphics::FAN_CENTERS.into_iter().enumerate() {
            v.draw(960, 632, None, None, |_| {});
            let p = Projection::new(v.camera, 960, 632);
            let pos = p.point(center + p.offset(Part::Gpu) + X * 8.);
            let (x, y) = (pos.0.round() as i32, pos.1.round() as i32);
            v.hover(Some((x, y)));
            assert_eq!(v.hover_fan, Some(Drive::Gpu(i)));
            v.down(x, y, false);
            assert!(!v.up(x, y));
            assert_eq!(v.active_fan, None);
            assert_eq!(v.selected, Part::Gpu);
            assert_eq!(v.camera.card, 1.);
            assert!(v.dismiss());
            assert_eq!(v.camera, case);
        }
    }

    #[test]
    fn graphics_uses_sensor_order_and_preserves_the_shroud_and_backplate() {
        let mut v = View::default();
        v.inspect(Part::Gpu, 0, 0);
        for (yaw, pitch) in [(1.47, -0.06), (1.08, 0.17)] {
            v.camera.yaw = yaw;
            v.camera.pitch = pitch;
            v.draw(960, 632, None, None, |img| {
                let p = Projection::new(v.camera, img.width, img.height);
                for (i, center) in graphics::FAN_CENTERS.into_iter().enumerate() {
                    let drive = Drive::Gpu(i);
                    let (x, y) = img.gpu_pins[i].expect("fan hub in view");
                    assert_eq!(img.fan_at(x, y, false), Some(drive));
                    let ring = img.fan_outline(drive);
                    assert!(ring.len() > 64 && ring.len().is_multiple_of(2));
                    let edge = p.point(center + p.offset(Part::Gpu) + X * 8. + Z * 51.);
                    let (x, y) = (edge.0.round() as i32, edge.1.round() as i32);
                    assert_eq!(img.surface(x, y), Part::Gpu);
                    assert_eq!(img.fan_at(x, y, false), None);
                }
            });
        }
        v.camera.yaw = -1.47;
        v.draw(480, 316, None, None, |img| {
            assert!(img.fan_outline(Drive::Gpu(0)).is_empty());
            assert_eq!(img.fan_at(298, 312, false), None);
        });
        v.toggle_gpu();
        v.draw(480, 316, None, None, |img| {
            for (x, y) in img.pcb_pins.into_iter().flatten() {
                assert_eq!(img.fan_at(x, y, false), None);
            }
        });
    }

    #[test]
    fn home_identifies_cpu_psu_and_bottom_and_rejects_occluded_fans() {
        let v = View::default();
        v.draw(960, 632, None, None, |img| {
            for label in &img.labels {
                let (x, y) = label.pos;
                let expected = (label.part == Part::Fan).then_some(Drive::Cpu);
                assert_eq!(img.fan_at(x + 32, y + 24, true), expected);
            }
            for drive in [
                Drive::Cpu,
                Drive::Psu,
                Drive::Header(FanSlot::Bottom as usize),
            ] {
                let ring = img.fan_outline(drive);
                assert!(!ring.is_empty(), "{drive:?}");
                assert!(
                    ring.iter()
                        .any(|&(x, y)| img.fan_at(x, y, false) == Some(drive)),
                    "{drive:?}"
                );
            }
            let (x, y) = img.anchors[1].unwrap();
            assert_eq!(img.surface(x, y), Part::Cpu);
            assert_eq!(img.fan_at(x, y, false), None);
            assert_eq!(img.fan_at(-1, 0, false), None);
        });
    }
}
