//! Airflow is a visualisation of the mount, not a flow measurement. The
//! particles are projected in 3D but only touch the presentation buffer.
use super::*;
use std::time::Instant;
use twin::FanFlow;

const SLOTS: usize = FanSlot::ORDER.len();

#[derive(Clone, Copy)]
enum Scope {
    Layout(FanSlot, bool),
    Detail(FanSlot),
}

impl Scope {
    fn current(a: &App) -> Option<Self> {
        match a.panel {
            Panel::Fans => Some(Self::Layout(a.fan_slot, a.all_flows)),
            Panel::Closed | Panel::View => {
                a.view.active_fan.and_then(Drive::slot).map(Self::Detail)
            }
            _ => None,
        }
    }

    fn shows(self, slot: FanSlot) -> bool {
        match self {
            Self::Layout(selected, all) => all || selected == slot,
            Self::Detail(selected) => selected == slot,
        }
    }
}

// Maintain phase separately from the rotor mesh. This lets unbound slots
// demonstrate orientation in the editor without inventing a tachometer value.
#[derive(Default)]
pub(in crate::ui) struct FlowMotion {
    phase: [f32; SLOTS],
    rate: [f32; SLOTS],
    last: Option<Instant>,
}

impl FlowMotion {
    pub(in crate::ui) fn sync(app: &mut App, visible: bool) {
        let d = &app.settings.dynamics;
        let Some(scope) =
            Scope::current(app).filter(|_| visible && d.spin && app.view.motion_allowed())
        else {
            app.flow_motion.pause();
            return;
        };
        let rates = FanSlot::ORDER.map(|slot| {
            if !scope.shows(slot) || !d.fans.installed(slot) {
                return 0.;
            }
            rate(
                d.header(slot)
                    .map(|key| app.status.snapshot.fans.get(key).copied()),
            )
        });
        let m = &mut app.flow_motion;
        m.rate = rates;
        if rates.iter().any(|&r| r > 0.) {
            m.last.get_or_insert_with(Instant::now);
        } else {
            m.pause();
        }
    }

    pub(in crate::ui) fn pause(&mut self) {
        self.last = None;
    }

    pub(in crate::ui) fn moving(&self) -> bool {
        self.last.is_some()
    }

    pub(in crate::ui) fn advance(&mut self, now: Instant) {
        let Some(last) = self.last else { return };
        self.last = Some(now);
        let dt = now.saturating_duration_since(last).as_secs_f32();
        if dt <= 0.25 {
            for (phase, rate) in self.phase.iter_mut().zip(self.rate) {
                // Each streak runs at an integer multiple of 1/8 speed.
                *phase = (*phase + dt * rate) % 8.;
            }
        }
    }
}

// Unbound, offline and measured zero are three different states.
fn rate(binding: Option<Option<u16>>) -> f32 {
    match binding {
        None => 0.68,
        Some(Some(rpm @ 1..=9999)) => (rpm as f32 / 1500.).clamp(0.24, 1.35),
        Some(_) => 0.,
    }
}

struct Stream {
    flow: FanFlow,
    phase: f32,
    slot: FanSlot,
    intake: bool,
    selected: bool,
}

pub(super) struct Flows {
    marker: Option<(FanSlot, f32)>,
    streams: [Option<Stream>; SLOTS],
    detail: bool,
}

impl Flows {
    pub(super) fn new(a: &App, image: &twin::Image) -> Option<Self> {
        let scope = Scope::current(a)?;
        let detail = matches!(scope, Scope::Detail(_));
        let layout = a.settings.dynamics.fans;
        let mut streams = [const { None }; SLOTS];
        for (i, slot) in FanSlot::ORDER.into_iter().enumerate() {
            if !scope.shows(slot) || !layout.installed(slot) {
                continue;
            }
            let intake = layout.positions[slot as usize].intake();
            let flow = if detail {
                image.isolated_flow(slot, intake)
            } else {
                image.fan_flow(slot)
            };
            streams[i] = flow.map(|flow| Stream {
                flow,
                phase: a.flow_motion.phase[i],
                slot,
                intake,
                selected: detail || slot == a.fan_slot,
            });
        }
        streams.sort_unstable_by(|a, b| {
            let order = |s: &Option<Stream>| s.as_ref().map(|s| (s.selected, s.flow.depth));
            order(a)
                .partial_cmp(&order(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Some(Self {
            marker: a.view.fan_marker(Instant::now()),
            streams,
            detail,
        })
    }

    pub(super) fn draw(&self, image: &twin::Image, pixels: &mut [u32]) {
        if let Some((slot, strength)) = self.marker {
            image.highlight_fan(pixels, slot, strength);
        }
        let mut frame = Frame::new(pixels, image.width, image.height, self.detail);
        for stream in self.streams.iter().flatten() {
            stream.paint(&mut frame);
        }
    }
}

// A gently twisting bundle through the annulus of the fan. Perspective and
// a little radial spread make the motion readable even on axis. The head and
// tail use the same curve; fading at both ends hides the respawn.
impl Stream {
    fn paint(&self, frame: &mut Frame) {
        let flow = self.flow;
        let detail = frame.detail;
        let count = if detail {
            60
        } else if self.selected {
            39
        } else {
            26
        };
        let palette = if self.intake { INTAKE } else { EXHAUST_FLOW };
        let size = if detail {
            1.64
        } else {
            (flow.radius / 60.).sqrt().clamp(0.8, 1.25) * 1.32
        } * frame.scale;
        let seed = (self.slot as usize + 1) as f32;
        let axis = flow.toward_eye;
        let spread = axis * axis * axis * 0.35;
        let length = if detail { 1.03 } else { 1.24 };
        let weight = if self.selected { 1. } else { 0.9 };
        for i in 0..count {
            let idx = i as f32;
            let speed = (7 + i % 3) as f32 * 0.125;
            let t = (idx * 0.56984 + seed * 0.297 + self.phase * speed).fract();
            let fade = (t.min(1. - t) * 5.).min(1.);
            let radius = 0.29 + (idx * 0.43845 + seed * 0.731).fract() * 0.49;
            let theta = idx * 2.39996 + seed * 1.382;
            let point = |time: f32| {
                let z = 2. * time - 1.;
                let r = radius * (1. + z * spread + z * z * 0.09);
                let (v, u) = (theta + z * (0.13 + 0.18 * radius)).sin_cos();
                let (x, y) = flow.point(r * u, r * v, z * length);
                (x * frame.scale, y * frame.sy)
            };
            let head = point(t);
            let tail = point((t - 0.14 * speed).max(0.));
            let variation = (idx * 0.75488 + seed * 0.491).fract();
            let width = size * (0.91 + variation * 0.61) * (0.94 + 0.2 * axis * (2. * t - 1.));
            let alpha = fade * weight * (0.81 + 0.19 * variation);
            frame.streak(tail, head, width, alpha, palette);
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    glow: u32,
    body: u32,
    tip: u32,
}

const INTAKE: Palette = Palette {
    glow: 0x00ebca,
    body: 0x007f74,
    tip: 0xd5fff8,
};
const EXHAUST_FLOW: Palette = Palette {
    glow: 0xffb552,
    body: 0xf47a21,
    tip: 0xfff6c9,
};

struct Frame<'a> {
    pixels: &'a mut [u32],
    stride: usize,
    scale: f32,
    sy: f32,
    detail: bool,
    clip: (usize, usize, usize),
}

impl<'a> Frame<'a> {
    fn new(pixels: &'a mut [u32], w: usize, h: usize, detail: bool) -> Self {
        let scale = w as f32 / twin::WIDTH as f32;
        let sy = h as f32 / twin::HEIGHT as f32;
        // Keep the single fan title, face controls and inspector clear.
        let clip = if detail {
            (
                (574. * scale) as usize,
                (96. * sy) as usize,
                (532. * sy) as usize,
            )
        } else {
            ((PANEL.left as f32 * scale) as usize, 0, h)
        };
        Self {
            pixels,
            stride: w,
            scale,
            sy,
            detail,
            clip,
        }
    }

    // Smooth tapered stroke, diffuse outer glow and a bright moving bead.
    // Only visit the small bounds of each streak. No per-frame allocation.
    fn streak(&mut self, tail: (f32, f32), head: (f32, f32), r: f32, alpha: f32, ink: Palette) {
        let (x, y) = tail;
        let (u, v) = head;
        let (dx, dy) = (u - x, v - y);
        let inv = (dx * dx + dy * dy).max(0.001).recip();
        let pad = 3.5 * r + 1.;
        let (right, top, bottom) = self.clip;
        let x0 = (x.min(u) - pad) as usize;
        let x1 = ((x.max(u) + pad) as usize).min(right);
        let y0 = ((y.min(v) - pad) as usize).max(top);
        let y1 = ((y.max(v) + pad) as usize).min(bottom);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for py in y0..y1 {
            let ly = py as f32 + 0.5 - y;
            let row = &mut self.pixels[py * self.stride..][x0..x1];
            for (i, px) in row.iter_mut().enumerate() {
                let lx = (x0 + i) as f32 + 0.5 - x;
                let f = ((lx * dx + ly * dy) * inv).clamp(0., 1.);
                let d2 = (lx - dx * f).powi(2) + (ly - dy * f).powi(2);
                if d2 >= 12.25 * r * r {
                    continue;
                }
                let dist = d2.sqrt();
                let head_distance = ((lx - dx).powi(2) + (ly - dy).powi(2)).sqrt();
                let intensity = alpha * f;
                let halo = (1. - dist / (3.5 * r)).powi(2) * intensity * 0.63;
                let width = r * (0.20 + 0.50 * f) + (1.68 * r - head_distance).max(0.) * 0.82;
                let stroke = (width + 0.5 - dist).clamp(0., 1.) * intensity;
                let bead = (0.72 * r + 0.45 - head_distance).clamp(0., 1.) * alpha;
                *px = mix(
                    mix(mix(*px, ink.glow, halo), ink.body, stroke),
                    ink.tip,
                    bead,
                );
            }
        }
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let w = (t * 256.) as u32;
    let blend = |mask| (((a & mask) * (256 - w) + (b & mask) * w) >> 8) & mask;
    blend(0xff00ff) | blend(0x00ff00)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ch270::chassis::V;
    use std::time::Duration;

    #[test]
    fn unbound_fans_demonstrate_direction_while_stopped_or_missing_channels_freeze() {
        assert!(rate(None) > 0.);
        assert_eq!(rate(Some(None)), 0.);
        assert_eq!(rate(Some(Some(0))), 0.);
        assert_eq!(rate(Some(Some(10_000))), 0.);
        assert!(rate(Some(Some(690))) < rate(Some(Some(1380))));
        let now = Instant::now();
        let mut motion = FlowMotion {
            last: Some(now),
            ..Default::default()
        };
        motion.rate[0] = rate(Some(Some(900)));
        motion.advance(now + Duration::from_millis(100));
        let before = motion.phase;
        assert!((before[0] - 0.06).abs() < 0.0001);
        assert!(before[1..].iter().all(|&v| v == 0.));
        motion.advance(now + Duration::from_secs(60));
        assert_eq!(motion.phase, before);
        motion.pause();
        assert!(!motion.moving());
        motion.advance(now + Duration::from_millis(60_050));
        assert_eq!(motion.phase, before);
    }

    #[test]
    fn flow_scope_keeps_empty_and_isolated_selections_independent() {
        let layout = Settings::default().dynamics.fans;
        let count = |scope: Scope| {
            FanSlot::ORDER
                .into_iter()
                .filter(|&slot| scope.shows(slot) && layout.installed(slot))
                .count()
        };
        assert_eq!(count(Scope::Layout(FanSlot::SideMiddle, false)), 0);
        assert_eq!(
            count(Scope::Layout(FanSlot::SideMiddle, true)),
            layout.count()
        );
        assert_eq!(count(Scope::Detail(FanSlot::TopLeft)), 1);
    }

    #[test]
    fn particles_move_on_axis_and_oblique_and_do_not_touch_controls() {
        let w = twin::WIDTH as usize;
        let h = twin::HEIGHT as usize;
        let mut pixels = vec![BACK; w * h];
        for detail in [false, true] {
            for axial in [false, true] {
                let mut stream = Stream {
                    flow: FanFlow {
                        center: (235., 260.),
                        radius: 60.,
                        toward_eye: if axial { 1. } else { 0. },
                        basis: if axial {
                            [V(60., 0., 0.), V(0., 60., 0.), V(0., 0., 0.)]
                        } else {
                            [V(0., 60., 0.), V(0., 0., 0.), V(60., 0., 0.)]
                        },
                        ..Default::default()
                    },
                    phase: 0.1,
                    slot: FanSlot::TopLeft,
                    intake: false,
                    selected: true,
                };
                let render = |stream: &Stream, pixels: &mut [u32]| {
                    pixels.fill(BACK);
                    stream.paint(&mut Frame::new(pixels, w, h, detail));
                };
                render(&stream, &mut pixels);
                let first = pixels.clone();
                render(&stream, &mut pixels);
                assert_eq!(first, pixels);
                stream.phase += 0.14;
                render(&stream, &mut pixels);
                assert!(first.iter().zip(&pixels).filter(|(a, b)| a != b).count() > 100);
                let (right, top, bottom) = Frame::new(&mut pixels, w, h, detail).clip;
                for center in [
                    (-15., 0.),
                    (right as f32, top as f32),
                    (right as f32, bottom as f32),
                    (1500., 100.),
                ] {
                    stream.flow.center = center;
                    render(&stream, &mut pixels);
                    for (i, row) in pixels.chunks_exact(w).enumerate() {
                        let outside = if (top..bottom).contains(&i) {
                            &row[right..]
                        } else {
                            row
                        };
                        assert!(outside.iter().all(|&px| px == BACK));
                    }
                }
            }
        }
    }
}
