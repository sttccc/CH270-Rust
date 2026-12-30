//! Local fan mist follows mounting and RPM in the presentation buffer.
mod mist;
use super::*;
use mist::Mist;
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
                // Both noise layers repeat seamlessly after eight turns.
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
        let mut frame = Frame::new(
            pixels,
            image.surface_ids(),
            image.width,
            image.height,
            self.detail,
        );
        for stream in self.streams.iter().flatten() {
            stream.paint(&mut frame);
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Use the existing picking buffer so mist cannot tint the chassis rails
// or display. The frame and blades of a fan share a single part ID.
fn mist_coverage(surface: Part) -> f32 {
    match surface {
        Part::Empty => 1.,
        Part::Case | Part::Display => 0.,
        Part::Top | Part::Side | Part::Bottom => 0.70,
        _ => 0.18,
    }
}

impl Stream {
    fn paint(&self, frame: &mut Frame) {
        let f = self.flow;
        let (cx, cy) = f.center;
        let sign = if self.intake { 1. } else { -1. };
        // Project the physical inward axis once. Reversing a mount changes
        // only the direction of travel and the tint, not the fog bounds.
        let (px, py) = f.point(0., 0., sign);
        let (dx, dy) = (px - cx, py - cy);
        let len = dx.hypot(dy);
        let (ax, ay) = if len > 0.001 {
            (dx / len, dy / len)
        } else {
            (1., 0.)
        };
        let eye = f.toward_eye * sign;
        let face = ease((eye.abs() - 0.64) / 0.33);
        let extent = if frame.detail { 1.23 } else { 1.38 };
        let length = extent + (0.91 - extent) * eye * eye;
        let width = 0.72 + 0.19 * eye * eye;
        let reach = length * f.radius;
        let (right, top, bottom) = frame.clip;
        let x0 = ((cx - reach) * frame.scale) as usize;
        let x1 = (((cx + reach) * frame.scale).ceil() as usize).min(right);
        let y0 = (((cy - reach) * frame.sy) as usize).max(top);
        let y1 = (((cy + reach) * frame.sy).ceil() as usize).min(bottom);
        if x0 >= x1 || y0 >= y1 || f.radius <= 0. {
            return;
        }
        let noise = Mist::shared();
        let seed = (self.slot as usize + 1) as f32 * 43.;
        let drift = self.phase * 128. * sign;
        let ink = if self.intake { 0x00ada6 } else { 0xf78b39 };
        let strength = if frame.detail {
            0.32
        } else if self.selected {
            0.50
        } else {
            0.45
        };
        let sx = (frame.scale * f.radius).recip();
        let sy = (frame.sy * f.radius).recip();
        let (ox, oy) = (cx * frame.scale - 0.5, cy * frame.sy - 0.5);
        let il = length.recip();
        let iw = width.recip();
        for j in y0..y1 {
            let y = (j as f32 - oy) * sy;
            let start = j * frame.stride;
            let row = &mut frame.pixels[start + x0..start + x1];
            let surfaces = &frame.surfaces[start + x0..start + x1];
            for (i, (pixel, &surface)) in row.iter_mut().zip(surfaces).enumerate() {
                let x = ((x0 + i) as f32 - ox) * sx;
                let along = ax * x + ay * y;
                let across = ax * y - ay * x;
                let distance = (along * il).powi(2) + (across * iw).powi(2);
                let coverage = mist_coverage(surface);
                if distance >= 1. || coverage == 0. {
                    continue;
                }
                let radius2 = x * x + y * y;
                let mut density = 0.;
                if face < 1. {
                    density = (1. - face)
                        * noise.density(
                            along * 93. + seed,
                            across * 142. + seed,
                            drift,
                            across * iw,
                        );
                }
                if face > 0. {
                    // The axis shrinks to a point when viewed face-on.
                    // Change to inward/outward diffusion across the blades.
                    let r = radius2.sqrt();
                    let angle = y.atan2(x) * (256. / std::f32::consts::TAU);
                    density += face
                        * noise.density(
                            r * 220. + seed,
                            angle + seed,
                            drift * eye.signum(),
                            (r - 0.51) * 1.8,
                        );
                }
                let fade = ease((1. - distance) * 1.18);
                let hub = 1. - (0.26 + 0.7 * face) * (1. - ease(radius2 / 0.15));
                let alpha = (fade * hub * strength * density).min(0.45) * coverage;
                let colour = mix(ink, 0xffffff, 0.15 + 0.10 * density);
                *pixel = mix(*pixel, colour, alpha);
            }
        }
    }
}

struct Frame<'a> {
    pixels: &'a mut [u32],
    surfaces: &'a [Part],
    stride: usize,
    scale: f32,
    sy: f32,
    detail: bool,
    clip: (usize, usize, usize),
}

impl<'a> Frame<'a> {
    fn new(pixels: &'a mut [u32], surfaces: &'a [Part], w: usize, h: usize, detail: bool) -> Self {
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
            surfaces,
            stride: w,
            scale,
            sy,
            detail,
            clip,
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
    fn mist_moves_on_axis_and_oblique_and_do_not_touch_controls() {
        let w = twin::WIDTH as usize;
        let h = twin::HEIGHT as usize;
        let surfaces = vec![Part::Empty; w * h];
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
                    stream.paint(&mut Frame::new(pixels, &surfaces, w, h, detail));
                };
                render(&stream, &mut pixels);
                let first = pixels.clone();
                render(&stream, &mut pixels);
                assert_eq!(first, pixels);
                stream.phase += 0.14;
                render(&stream, &mut pixels);
                assert!(first.iter().zip(&pixels).filter(|(a, b)| a != b).count() > 100);
                let (right, top, bottom) = Frame::new(&mut pixels, &surfaces, w, h, detail).clip;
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
        let surfaces = vec![Part::Empty; w * h];
        let render = |intake: bool, phase: f32| {
            let stream = Stream {
                slot: FanSlot::SideUpper,
                intake,
                phase,
                selected: true,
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
            stream.paint(&mut Frame::new(&mut pixels, &surfaces, w, h, true));
            pixels
        };
        let intake = render(true, 0.25);
        let exhaust = render(false, 7.75);
        let forward = render(false, 0.25);
        // Threshold at comparable opacity on black for each tint. A
        // nonzero-pixel test would count the entire soft fringe as solid.
        let mask = |pixels: &[u32]| {
            pixels
                .iter()
                .map(|&c| (c >> 16) > 42 || ((c >> 8) & 255) > 33)
                .collect::<Vec<_>>()
        };
        let changed = |p: &[bool], q: &[bool]| p.iter().zip(q).filter(|(a, b)| a != b).count();
        let same = changed(&mask(&intake), &mask(&exhaust));
        let opposite = changed(&mask(&intake), &mask(&forward));
        assert!(
            opposite > 200 && same * 4 < opposite,
            "same {same}, opposite {opposite}"
        );
        assert!(intake.iter().any(|c| ((c >> 8) & 255) > (c >> 16) + 24));
        assert!(exhaust.iter().any(|c| c >> 16 > 80));
        assert!(changed(&mask(&render(true, 0.)), &mask(&render(true, 8.))) < 10);
    }

    #[test]
    fn mist_preserves_chassis_and_display_and_fades_over_hardware() {
        assert_eq!(mist_coverage(Part::Case), 0.);
        assert_eq!(mist_coverage(Part::Display), 0.);
        assert_eq!(mist_coverage(Part::Empty), 1.);
        for fan in [Part::Top, Part::Side, Part::Bottom] {
            assert!(mist_coverage(fan) < mist_coverage(Part::Empty));
            for part in [Part::Cpu, Part::Psu, Part::Gpu, Part::Board] {
                assert!(mist_coverage(part) < mist_coverage(fan));
            }
        }
    }

    #[test]
    fn mist_stays_within_one_and_a_half_radii_of_each_fan() {
        let (w, h) = (1200, 790);
        let center = (224., 312.);
        let surfaces = vec![Part::Empty; w * h];
        let mut pixels = vec![BACK; w * h];
        for (i, slot) in FanSlot::ORDER.into_iter().enumerate() {
            let r = if slot.is_side() { 70. } else { 60. };
            let eye = i as f32 * 0.4 - 1.;
            let flow = FanFlow {
                center,
                radius: r,
                toward_eye: eye,
                basis: [V::default(), V::default(), V(0.8 * r, 0.6 * r, 0.01)],
                ..Default::default()
            };
            let stream = Stream {
                slot,
                flow,
                intake: i % 2 == 0,
                selected: true,
                phase: i as f32 + 0.3,
            };
            pixels.fill(BACK);
            stream.paint(&mut Frame::new(&mut pixels, &surfaces, w, h, false));
            let mut visible = 0;
            for (idx, &c) in pixels.iter().enumerate().filter(|(_, c)| **c != BACK) {
                let x = ((idx % w) as f32 + 0.5) / 1.25 - center.0;
                let y = ((idx / w) as f32 + 0.5) / 1.25 - center.1;
                assert!(
                    x * x + y * y < (1.5 * r).powi(2),
                    "{slot:?} mist leaked to {x},{y} ({c:x})"
                );
                visible += 1;
            }
            assert!(visible > 200);
        }
    }
}
