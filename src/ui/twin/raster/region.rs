//! Conservative bounds for a complete revolution. A new camera, layout,
//! lighting or resolution always starts with a freshly rendered frame.
use super::super::RenderKey;
use super::{Mesh, Part, Projection, V};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Rect {
    pub fn full(width: usize, height: usize) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: width,
            y1: height,
        }
    }
    pub fn empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
    pub fn expand(self, n: usize, w: usize, h: usize) -> Self {
        Self {
            x0: self.x0.saturating_sub(n),
            y0: self.y0.saturating_sub(n),
            x1: (self.x1 + n).min(w),
            y1: (self.y1 + n).min(h),
        }
    }
}

pub(super) struct Sweep {
    part: Part,
    channel: usize,
    center: V,
    extent: V,
}

impl Sweep {
    pub fn collect(mesh: &Mesh) -> Vec<Self> {
        let mut bounds = vec![(Part::Empty, 0f32, 0f32); mesh.rotors.len()];
        for face in &mesh.faces {
            let Some(index) = face.rotor.map(usize::from) else {
                continue;
            };
            let rotor = mesh.rotors[index];
            let (part, radius2, half) = &mut bounds[index];
            debug_assert!(*part == Part::Empty || *part == face.part);
            *part = face.part;
            for v in face.vertices {
                let d = v - rotor.center;
                let height = d.dot(rotor.axis);
                *half = half.max(height.abs());
                *radius2 = radius2.max(d.dot(d) - height * height);
            }
        }
        mesh.rotors
            .iter()
            .zip(bounds)
            .map(|(rotor, (part, radius2, half))| {
                let V(x, y, z) = rotor.axis;
                let span = |v: f32| half * v.abs() + (radius2 * (1. - v * v).max(0.)).sqrt();
                Self {
                    channel: rotor.drive.channel(),
                    part,
                    center: rotor.center,
                    extent: V(span(x), span(y), span(z)),
                }
            })
            .collect()
    }

    pub fn changed(
        sweeps: &[Self],
        previous: Option<RenderKey>,
        key: RenderKey,
        proj: &Projection,
        ss: usize,
    ) -> Rect {
        let (w, h) = (key.width, key.height);
        let full = Rect::full(w, h);
        let Some(mut before) = previous else {
            return full;
        };
        let old = before.frame.phases;
        before.frame.phases = key.frame.phases;
        if before != key {
            return full;
        }
        let mut rect = Rect {
            x0: w,
            y0: h,
            x1: 0,
            y1: 0,
        };
        for sweep in sweeps {
            if old[sweep.channel] == key.frame.phases[sweep.channel] || proj.hidden(sweep.part) {
                continue;
            }
            let center = sweep.center + proj.offset(sweep.part);
            let V(dx, dy, dz) = sweep.extent;
            for x in [-dx, dx] {
                for y in [-dy, dy] {
                    for z in [-dz, dz] {
                        let V(u, v, _) = proj.point(center + V(x, y, z));
                        rect.x0 = rect.x0.min((u / ss as f32).floor() as usize);
                        rect.x1 = rect.x1.max(((u / ss as f32).ceil() as usize).min(w));
                        rect.y0 = rect.y0.min((v / ss as f32).floor() as usize);
                        rect.y1 = rect.y1.max(((v / ss as f32).ceil() as usize).min(h));
                    }
                }
            }
        }
        if rect.empty() {
            return rect;
        }
        // An impeller can cast a contact shadow just outside its silhouette.
        rect.expand(Self::guard(h * ss).div_ceil(ss), w, h)
    }

    pub fn guard(height: usize) -> usize {
        2 * (height / 200).max(2) + 2
    }
}
