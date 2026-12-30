//! Airflow is a visualisation of the mount, not a flow measurement. The
//! ribbons are projected in 3D but only touch the presentation buffer.
mod guide;
use super::*;
use ch270::{
    chassis::{V, fan_center},
    model::FanLayout,
};
use guide::{Guide, local};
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
                // Every wave completes a whole number of cycles per eight turns.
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
    layout: FanLayout,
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
                layout,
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

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn tint(intake: bool, interior: f32) -> u32 {
    let heat = if intake { interior } else { 1. - interior };
    if heat < 0.5 {
        mix(0x00aea6, 0x7ed9c3, heat * 2.)
    } else {
        mix(0x7ed9c3, 0xfa923d, heat * 2. - 1.)
    }
}

type Layer = ((f32, f32), f32, f32);

impl Stream {
    fn paint(&self, frame: &mut Frame) {
        let slot = self.slot;
        let hub = fan_center(self.layout, slot);
        let radius = self.layout.diameter(slot) as f32 * 0.475;
        let guide = Guide::new(self.layout, slot, frame.detail);
        let dir = if self.intake { 1. } else { -1. };
        let seed = (slot as usize + 1) as f32 * 2.17;
        let eye = self.flow.toward_eye * dir;
        let scale = frame.scale * self.flow.radius;
        let (sx, sy) = (frame.scale, frame.sy);
        let project = |p: V| {
            let V(x, y, z) = local(slot, (p - hub) * radius.recip());
            let (x, y) = self.flow.point(x, y, z * dir);
            (x * sx, y * sy)
        };
        let lanes = if frame.detail { 6 } else { 3 };
        // End-on closeups compress a whole fold into a few pixels.
        // Soften that edge so the blades remain legible under the veil.
        let edge = if frame.detail {
            0.46 - 0.32 * eye * eye
        } else {
            0.46
        };
        // Phase winds by whole turns at the clock boundary. Use arc length,
        // so the moving folds keep their speed around tight corners.
        let clock = dir * self.phase * std::f32::consts::TAU;
        let strength = if self.selected { 1. } else { 0.86 };
        for lane in 0..lanes {
            let angle = lane as f32 * std::f32::consts::TAU / lanes as f32 + 0.25;
            let mut previous: Option<[Layer; 3]> = None;
            for k in guide.knots() {
                let s = k.distance;
                let r = s / radius;
                let fade = ease((s + guide.outside) / (0.62 * guide.outside))
                    * ease((guide.inside - s) / (0.62 * guide.inside).min(111.));
                let wave = r * 3.1 - clock + seed + angle;
                let billow = (wave * 0.5 + angle).sin();
                let ripple = (r * 5.4 - clock * 1.75 + 2. * angle).sin();
                let inner = if frame.detail { 0. } else { ease(s / 69.) };
                // Converge along the narrow gap to the left of the CPU cooler.
                let pinch = if !frame.detail && slot == FanSlot::SideLower {
                    ease(s / 20.) * (1. - ease((k.position.1 + 14.) / 22.))
                } else {
                    0.
                };
                let aperture = 1. - inner;
                let flare = eye * r * 0.32 * aperture;
                let roll = if frame.detail { 0.43 } else { 0.13 };
                let (v, u) = (angle + r * roll + 0.10 * billow).sin_cos();
                let span = if frame.detail { 0.59 } else { 0.39 };
                let spread = span * (1. + flare + 0.12 * billow + 0.05 * ripple);
                let normal = k.across * u + k.depth * v;
                let across =
                    ((1. - inner * 0.57) * spread * u + 0.048 * billow) * (1. - 0.74 * pinch);
                let depth = (1. - inner * 0.56) * spread * v + 0.035 * ripple;
                let center = k.position + (k.across * across + k.depth * depth) * radius;
                let width = (if frame.detail { 0.165 } else { 0.235 })
                    * (1. + 0.14 * billow + 0.11 * ripple - 0.23 * inner)
                    * (1. - 0.4 * pinch);
                let t = if frame.detail {
                    0.
                } else {
                    ease((s / guide.inside - 0.14) * 1.18) * 0.72
                };
                let colour = tint(self.intake, t);
                let alpha = fade * strength * (0.82 + 0.34 * wave.sin() + 0.12 * ripple);
                // Feathered veil, a broad translucent fold and its soft edge.
                // Low-frequency drift carries the vapour beyond the fold.
                let layers = [
                    (
                        project(center + (k.depth * billow + k.across * ripple) * (radius * 0.105)),
                        width * 1.80,
                        0.10 + 0.045 * ripple,
                    ),
                    (project(center), width, 0.32),
                    (
                        project(center + normal * (radius * width * 0.52)),
                        width * 0.112,
                        edge,
                    ),
                ];
                let layers = layers.map(|(point, w, opacity)| (point, w, alpha * opacity));
                if let Some(last) = previous {
                    for ((a, prev_w, prev_alpha), (b, w, opacity)) in last.into_iter().zip(layers) {
                        frame.veil(
                            a,
                            b,
                            (scale * (prev_w + w) * 0.5).max(1.35),
                            (opacity + prev_alpha) * 0.5,
                            colour,
                        );
                    }
                }
                previous = Some(layers);
            }
        }
    }
}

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

    // Integrate an overlapping compact kernel along a projected curve.
    // Weight by distance, not sample count: tight bends and end-on views
    // stay transparent, and neither endpoints nor individual dots show.
    fn veil(&mut self, a: (f32, f32), b: (f32, f32), r: f32, opacity: f32, ink: u32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        let n = (length / (0.48 * r)).ceil().max(1.);
        let alpha = opacity * length / (r * n);
        if alpha < 0.003 {
            return;
        }
        let (right, top, bottom) = self.clip;
        let rr = r * r;
        let inv = rr.recip();
        // The kernel outside this radius rounds to zero in the 8-bit blend.
        let cut = rr * (0.5 / (256. * alpha)).sqrt();
        for i in 0..n as usize {
            let f = (i as f32 + 0.5) / n;
            let x = a.0 + dx * f - 0.5;
            let y = a.1 + dy * f - 0.5;
            let edge = x
                .min(right as f32 - x)
                .min(y - top as f32)
                .min(bottom as f32 - y);
            let alpha = alpha * ease((edge + 0.25 * r) / (r + 14. * self.scale));
            if alpha < 0.002 {
                continue;
            }
            let y0 = ((y - r) as usize).max(top);
            let y1 = ((y + r + 1.) as usize).min(bottom);
            for py in y0..y1 {
                let span = rr - (py as f32 - y).powi(2);
                if span <= cut {
                    continue;
                }
                let half = (span - cut).sqrt();
                let x0 = (x - half).ceil() as usize;
                let x1 = ((x + half + 1.) as usize).min(right);
                if x0 >= x1 {
                    continue;
                }
                let row = &mut self.pixels[py * self.stride..][x0..x1];
                for (i, px) in row.iter_mut().enumerate() {
                    let d = (x0 + i) as f32 - x;
                    let w = (span - d * d) * inv;
                    *px = mix(*px, ink, alpha * w * w);
                }
            }
        }
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let w = (t * 256. + 0.5) as u32;
    let blend = |mask| (((a & mask) * (256 - w) + (b & mask) * w + (mask & 0x808080)) >> 8) & mask;
    blend(0xff00ff) | blend(0x00ff00)
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn ribbons_move_on_axis_and_oblique_and_do_not_touch_controls() {
        let w = twin::WIDTH as usize;
        let h = twin::HEIGHT as usize;
        let mut pixels = vec![BACK; w * h];
        for detail in [false, true] {
            for axial in [false, true] {
                let mut stream = Stream {
                    layout: FanLayout::default(),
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
    #[test]
    fn a_flipped_fan_reverses_the_motion_and_changes_the_mouth_colour() {
        // In the side view, the two mount orientations share a physical axis.
        // Reversing time as well must recover the same silhouette.
        let (w, h) = (twin::WIDTH as usize, twin::HEIGHT as usize);
        let render = |intake: bool, phase: f32| {
            let stream = Stream {
                slot: FanSlot::SideUpper,
                intake,
                phase,
                selected: true,
                layout: FanLayout::default(),
                flow: FanFlow {
                    center: (240., 300.),
                    radius: 65.,
                    basis: [
                        V(0., 65., 0.),
                        V(0., 0., 0.),
                        V(if intake { 65. } else { -65. }, 0., 0.),
                    ],
                    ..Default::default()
                },
            };
            let mut pixels = vec![0; w * h];
            stream.paint(&mut Frame::new(&mut pixels, w, h, true));
            pixels
        };
        let intake = render(true, 0.25);
        let exhaust = render(false, 7.75);
        let forward = render(false, 0.25);
        let mask = |pixels: &[u32]| pixels.iter().map(|&c| c != 0).collect::<Vec<_>>();
        let changed = |p: &[bool], q: &[bool]| p.iter().zip(q).filter(|(a, b)| a != b).count();
        let same = changed(&mask(&intake), &mask(&exhaust));
        let opposite = changed(&mask(&intake), &mask(&forward));
        assert!(opposite > 200 && same * 4 < opposite);
        assert!(intake.iter().all(|c| c >> 16 == 0));
        assert!(exhaust.iter().any(|c| c >> 16 > 80));
        assert!(changed(&mask(&render(true, 0.)), &mask(&render(true, 8.))) < 10);
    }
}
