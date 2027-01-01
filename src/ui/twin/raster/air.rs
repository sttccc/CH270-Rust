//! Fan-local mist volumes in millimetres. Clip each eye ray to the nearest
//! opaque surface, using the lens and depth sample of this exact frame.
use super::{DIST, Image, Part, Projection, V};
use crate::ui::twin::FanFlow;
use ch270::chassis::{CPU_FAN, Drive, fan_center, graphics};
use ch270::model::{FanLayout, FanSlot};

const X: V = V(1., 0., 0.);
const Y: V = V(0., 1., 0.);
const Z: V = V(0., 0., 1.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) enum Vent {
    Case(FanSlot),
    Graphics(usize),
    CoolerIn,
    CoolerOut,
}

impl Vent {
    pub fn drive(self) -> Drive {
        match self {
            Self::Case(slot) => Drive::Header(slot as usize),
            Self::Graphics(i) => Drive::Gpu(i),
            Self::CoolerIn | Self::CoolerOut => Drive::Cpu,
        }
    }
}

// U x V points *into* the intake, or away from the hot fin face.
struct Port {
    center: V,
    plane: [V; 2],
    radius: f32,
    half: f32,
    intake: bool,
}

impl Port {
    fn mounted(vent: Vent, layout: FanLayout, p: &Projection, isolated: bool) -> Option<Self> {
        let offset = |part| (!p.hidden(part)).then(|| p.offset(part));
        match vent {
            Vent::Case(slot) if layout.installed(slot) => {
                let (part, plane) = match slot {
                    FanSlot::TopLeft | FanSlot::TopRight => (Part::Top, [X, Z]),
                    FanSlot::Bottom => (Part::Bottom, [X, Z * -1.]),
                    _ => (Part::Side, [Y, Z]),
                };
                let r = layout.diameter(slot) as f32 * 0.475;
                // The original plume included a 25 mm housing. Keep the same
                // distance beyond each face, including in the isolated view.
                let reach = r * if isolated { 1.23 } else { 1.34 } - 12.5;
                let (center, plane) = if isolated {
                    (V::default(), [X, Y])
                } else {
                    (fan_center(layout, slot) + offset(part)?, plane)
                };
                Some(Self {
                    center,
                    plane,
                    radius: r * 0.84,
                    half: f32::from(layout.thickness(slot)) * 0.5 + reach,
                    intake: layout.positions[slot as usize].intake(),
                })
            }
            Vent::Graphics(i) if !isolated && p.pcb == 0. => {
                // Only outside the open face. Keep the backplate clear.
                let rim = *graphics::FAN_CENTERS.get(i)? + offset(Part::Gpu)? + X * 8.9;
                let half = if p.card == 1. { 26. } else { 21. };
                Some(Self {
                    center: rim + X * half,
                    plane: [Z, Y],
                    radius: 39.,
                    half,
                    intake: true,
                })
            }
            Vent::CoolerIn if isolated => Some(Self {
                center: Z * 38.,
                plane: [Y, X],
                radius: 51.,
                half: 26.,
                intake: true,
            }),
            Vent::CoolerIn => {
                // Between the bottom intake and the underside of the tower fan.
                let rim = CPU_FAN + offset(Part::Fan)? - Y * 12.;
                Some(Self {
                    center: rim - Y * 17.,
                    plane: [Z, X],
                    radius: 52.,
                    half: 17.,
                    intake: true,
                })
            }
            Vent::CoolerOut if !isolated => {
                // The hot outlet starts at the last fin, not at the fan hub.
                let rim = V(-26., -16.5, 15.875) + offset(Part::Cpu)?;
                Some(Self {
                    center: rim + Y * 24.,
                    plane: [Z, X],
                    radius: 55.,
                    half: 24.,
                    intake: false,
                })
            }
            _ => None,
        }
    }
}

pub(in crate::ui) struct Volume {
    pub flow: FanFlow,
    pub intake: bool,
    pub bounds: (usize, usize, usize, usize),
    origin: V,
    x_step: V,
    y_step: V,
    view: V,
    center: V,
    camera_z: f32,
    perspective: f32,
}

impl Image {
    #[cfg(test)]
    pub(in crate::ui) fn mist_fixture(yaw: f32, pitch: f32, x: i32) -> Self {
        let camera = super::Camera {
            yaw,
            pitch,
            ..super::Camera::panel(x)
        };
        Self {
            width: 960,
            height: 632,
            ids: vec![Part::Empty; 960 * 632],
            scene_depth: vec![0.; 960 * 632],
            depth_sample: 0.5,
            fan_map: super::fan_pick::FanMap::new(FanLayout::default(), camera),
            ..Default::default()
        }
    }

    pub(in crate::ui) fn volume(&self, vent: Vent, isolated: bool) -> Option<Volume> {
        if self.scene_depth.is_empty() {
            return None;
        }
        let p = Projection::new(self.fan_map.camera, self.width, self.height);
        let port = Port::mounted(vent, self.fan_map.layout, &p, isolated)?;
        let flow = self.project_flow(&p, port.center, port.plane, true, port.radius);
        Some(Volume::new(port, flow, &p, self.depth_sample))
    }
}

impl Volume {
    fn new(port: Port, flow: FanFlow, p: &Projection, sample: f32) -> Self {
        let Port {
            center,
            plane: [u, v],
            radius,
            half,
            intake,
        } = port;
        let axis = u.cross(v);
        let mut min = (f32::INFINITY, f32::INFINITY);
        let mut max = (0f32, 0f32);
        for a in [-radius, radius] {
            for b in [-radius, radius] {
                for c in [-half, half] {
                    let V(x, y, _) = p.point(center + u * a + v * b + axis * c);
                    min = (min.0.min(x), min.1.min(y));
                    max = (max.0.max(x), max.1.max(y));
                }
            }
        }
        // Transform the ellipsoid into a unit sphere. Each pixel advances
        // the ray origin by a constant step, also for orthographic views.
        let local = |q: V| V(q.dot(u) / radius, q.dot(v) / radius, q.dot(axis) / half);
        let x_step = local(p.right) * p.scale.recip();
        let y_step = local(p.up) * (-p.scale.recip());
        Self {
            flow,
            intake,
            bounds: (
                min.0 as usize,
                min.1 as usize,
                max.0.ceil() as usize,
                max.1.ceil() as usize,
            ),
            x_step,
            y_step,
            origin: x_step * (sample - p.width) + y_step * (sample - p.height),
            view: local(p.eye),
            center: local(center),
            camera_z: center.dot(p.eye),
            perspective: p.perspective,
        }
    }

    // Return the closest approach squared and the visible fraction of the
    // chord. Parameter t is millimetres toward the eye from the port centre.
    #[inline]
    pub fn visibility(&self, x: usize, y: usize, depth: f32) -> Option<(f32, f32)> {
        let plane = self.origin + self.x_step * x as f32 + self.y_step * y as f32;
        let ray = self.view - plane * (self.perspective / DIST);
        let o = plane + ray * self.camera_z - self.center;
        let inv = ray.dot(ray).recip();
        let mid = -o.dot(ray) * inv;
        let nearest = o + ray * mid;
        let d = nearest.dot(nearest);
        if d >= 1. {
            return None;
        }
        if depth == 0. {
            return Some((d, 1.));
        }
        let half = ((1. - d) * inv).sqrt();
        let z = depth - 1.;
        let surface = z * DIST / (1. + self.perspective * z) - self.camera_z;
        let visible = mid + half - surface;
        if visible <= 0. {
            return None;
        }
        Some((d, (visible / (2. * half)).min(1.)))
    }
}

#[cfg(test)]
mod tests;
