//! Local fan mist follows mounting and RPM in the presentation buffer.
mod mist;
use super::*;
use mist::Mist;
use std::time::Instant;
use twin::{Vent, Volume};

const CHANNELS: usize = Drive::Psu.channel();
// The tower fan drives two separate volumes on opposite sides of its fins.
const STREAMS: usize = CHANNELS + 1;

fn vents() -> impl Iterator<Item = Vent> {
    FanSlot::ORDER.into_iter().map(Vent::Case).chain([
        Vent::CoolerIn,
        Vent::CoolerOut,
        Vent::Graphics(0),
        Vent::Graphics(1),
        Vent::Graphics(2),
    ])
}

#[derive(Clone, Copy)]
enum Scope {
    Home,
    Layout(FanSlot, bool),
    Detail(Drive),
    Card,
}

impl Scope {
    fn current(a: &App) -> Option<Self> {
        match a.panel {
            Panel::Fans => Some(Self::Layout(a.fan_slot, a.all_flows)),
            Panel::Closed | Panel::View => match a.view.active_fan {
                Some(d @ (Drive::Header(_) | Drive::Cpu)) => Some(Self::Detail(d)),
                None if a.view.shows_home_airflow() => Some(Self::Home),
                None if a.view.selected == Part::Gpu && !a.view.pcb() => Some(Self::Card),
                _ => None,
            },
            _ => None,
        }
    }

    fn shows(self, vent: Vent) -> bool {
        match self {
            Self::Home => true,
            Self::Layout(selected, all) => all || vent == Vent::Case(selected),
            Self::Detail(drive) => drive == vent.drive() && vent != Vent::CoolerOut,
            Self::Card => matches!(vent, Vent::Graphics(_)),
        }
    }
}

// Maintain phase separately from the rotor mesh. This lets unbound slots
// demonstrate orientation in the editor without inventing a tachometer value.
#[derive(Default)]
pub(in crate::ui) struct FlowMotion {
    phase: [f32; CHANNELS],
    rate: [f32; CHANNELS],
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
        let mut rates = [0.; CHANNELS];
        for vent in vents().filter(|&v| scope.shows(v)) {
            let drive = vent.drive();
            let unbound = if let Vent::Case(s) = vent {
                if !d.fans.installed(s) {
                    continue;
                }
                d.header(s).is_none()
            } else {
                false
            };
            rates[drive.channel()] = rate(
                (!unbound).then(|| fan_info::reading(&app.settings, &app.status.snapshot, drive)),
            );
        }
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
    volume: Volume,
    phase: f32,
    vent: Vent,
    selected: bool,
}

pub(super) struct Flows {
    marker: Option<(FanSlot, f32)>,
    streams: [Option<Stream>; STREAMS],
    scope: Scope,
}

impl Flows {
    pub(super) fn new(a: &App, image: &twin::Image) -> Option<Self> {
        let scope = Scope::current(a)?;
        let detail = matches!(scope, Scope::Detail(_));
        let mut streams = [const { None }; STREAMS];
        for (i, vent) in vents().enumerate() {
            if !scope.shows(vent) {
                continue;
            }
            streams[i] = image.volume(vent, detail).map(|volume| Stream {
                volume,
                phase: a.flow_motion.phase[vent.drive().channel()],
                vent,
                selected: detail || matches!(scope,Scope::Layout(s,_) if vent==Vent::Case(s)),
            });
        }
        streams.sort_unstable_by(|a, b| {
            let depth = |s: &Option<Stream>| s.as_ref().map_or(0., |s| s.volume.flow.depth);
            depth(a).total_cmp(&depth(b))
        });
        Some(Self {
            marker: a.view.fan_marker(Instant::now()),
            streams,
            scope,
        })
    }

    pub(super) fn draw(&self, image: &twin::Image, pixels: &mut [u32]) {
        if let Some((slot, strength)) = self.marker {
            image.highlight_fan(pixels, slot, strength);
        }
        let mut frame = Frame::new(image, pixels, self.scope);
        for stream in self.streams.iter().flatten() {
            stream.paint(&mut frame);
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Only blend the visible portion. Preserve legibility on the LED and rails.
fn mist_coverage(surface: Part) -> f32 {
    match surface {
        Part::Empty => 1.,
        Part::Case | Part::Display => 0.,
        _ => 0.7,
    }
}

impl Stream {
    fn paint(&self, frame: &mut Frame) {
        let f = self.volume.flow;
        let (cx, cy) = f.center;
        // Case axes point inwards. The two tower ports both point up,
        // including the warm outlet. A card's axis points into its shroud.
        let sign = if matches!(self.vent, Vent::Case(_)) && !self.volume.intake {
            -1.
        } else {
            1.
        };
        let (px, py) = f.point(0., 0., 1.);
        let (dx, dy) = (px - cx, py - cy);
        let len = dx.hypot(dy);
        let (ax, ay) = if len > 0.001 {
            (dx / len, dy / len)
        } else {
            (1., 0.)
        };
        let eye = f.toward_eye;
        let face = ease((eye.abs() - 0.64) / 0.33);
        let (right, top, bottom) = frame.clip;
        let (x0, y0, x1, y1) = self.volume.bounds;
        let (x1, y0, y1) = (x1.min(right), y0.max(top), y1.min(bottom));
        if x0 >= x1 || y0 >= y1 || f.radius <= 0. {
            return;
        }
        let noise = Mist::shared();
        let seed = (self.vent.drive().channel() + 1) as f32 * 43.;
        let drift = self.phase * 128. * sign;
        let ink = if self.volume.intake {
            0x00ada6
        } else {
            0xf78b39
        };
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
        for j in y0..y1 {
            let y = (j as f32 - oy) * sy;
            let start = j * frame.stride;
            let row = &mut frame.pixels[start + x0..start + x1];
            let surfaces = &frame.surfaces[start + x0..start + x1];
            for (i, (pixel, &surface)) in row.iter_mut().zip(surfaces).enumerate() {
                let Some((distance, visibility)) =
                    self.volume
                        .visibility(x0 + i, j, frame.depth[start + x0 + i])
                else {
                    continue;
                };
                let coverage = mist_coverage(surface);
                if coverage == 0. {
                    continue;
                }
                let x = ((x0 + i) as f32 - ox) * sx;
                let along = ax * x + ay * y;
                let across = ax * y - ay * x;
                let radius2 = x * x + y * y;
                let mut density = 0.;
                if face < 1. {
                    density = (1. - face)
                        * noise.density(along * 93. + seed, across * 142. + seed, drift, across);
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
                let hub = if self.vent == Vent::CoolerOut {
                    1.
                } else {
                    1. - (0.26 + 0.7 * face) * (1. - ease(radius2 / 0.15))
                };
                let alpha = (fade * hub * strength * density).min(0.45) * coverage * visibility;
                let colour = mix(ink, 0xffffff, 0.15 + 0.10 * density);
                *pixel = mix(*pixel, colour, alpha);
            }
        }
    }
}

struct Frame<'a> {
    pixels: &'a mut [u32],
    surfaces: &'a [Part],
    depth: &'a [f32],
    stride: usize,
    scale: f32,
    sy: f32,
    detail: bool,
    clip: (usize, usize, usize),
}

impl<'a> Frame<'a> {
    fn new(image: &'a twin::Image, pixels: &'a mut [u32], scope: Scope) -> Self {
        let (w, h) = (image.width, image.height);
        let detail = matches!(scope, Scope::Detail(_));
        let scale = w as f32 / twin::WIDTH as f32;
        let sy = h as f32 / twin::HEIGHT as f32;
        // Keep the single fan title, face controls and inspector clear.
        let clip = match scope {
            Scope::Home => (w, 0, h),
            Scope::Layout(..) => ((PANEL.left as f32 * scale) as usize, 0, h),
            Scope::Card => ((574. * scale) as usize, 0, h),
            Scope::Detail(_) => (
                (574. * scale) as usize,
                (96. * sy) as usize,
                (532. * sy) as usize,
            ),
        };
        Self {
            pixels,
            surfaces: image.surface_ids(),
            depth: &image.scene_depth,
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
                .filter(|&slot| scope.shows(Vent::Case(slot)) && layout.installed(slot))
                .count()
        };
        assert_eq!(count(Scope::Layout(FanSlot::SideMiddle, false)), 0);
        assert_eq!(
            count(Scope::Layout(FanSlot::SideMiddle, true)),
            layout.count()
        );
        assert_eq!(
            count(Scope::Detail(Vent::Case(FanSlot::TopLeft).drive())),
            1
        );
    }

    #[test]
    fn assembled_and_isolated_hardware_show_only_their_actual_ports() {
        let layout = Scope::Layout(FanSlot::Bottom, true);
        assert_eq!(vents().count(), STREAMS);
        for v in vents() {
            assert!(layout.shows(v));
            assert!(Scope::Home.shows(v));
            assert_eq!(Scope::Card.shows(v), matches!(v, Vent::Graphics(_)));
            assert_eq!(Scope::Detail(Drive::Cpu).shows(v), v == Vent::CoolerIn);
            assert_eq!(
                Scope::Layout(FanSlot::Bottom, false).shows(v),
                v == Vent::Case(FanSlot::Bottom)
            );
            assert!(v.drive().channel() < CHANNELS);
        }
        assert_eq!(Vent::CoolerIn.drive(), Vent::CoolerOut.drive());
        assert_ne!(Vent::Graphics(0).drive(), Vent::Graphics(1).drive());
    }

    fn render(image: &twin::Image, stream: &Stream, scope: Scope) -> Vec<u32> {
        let mut pixels = vec![0; image.width * image.height];
        stream.paint(&mut Frame::new(image, &mut pixels, scope));
        pixels
    }

    #[test]
    fn mist_moves_on_axis_and_oblique_and_does_not_touch_controls_or_foreground() {
        let slot = FanSlot::TopLeft;
        for (vent, scope) in [
            (Vent::Case(slot), Scope::Detail(Vent::Case(slot).drive())),
            (Vent::CoolerIn, Scope::Detail(Drive::Cpu)),
            (Vent::CoolerOut, Scope::Layout(slot, true)),
            (Vent::Graphics(1), Scope::Card),
        ] {
            for yaw in [0., std::f32::consts::FRAC_PI_2] {
                let mut image = twin::Image::mist_fixture(yaw, 0., 400);
                let mut stream = Stream {
                    volume: image
                        .volume(vent, matches!(scope, Scope::Detail(_)))
                        .unwrap(),
                    vent,
                    phase: 0.1,
                    selected: true,
                };
                let first = render(&image, &stream, scope);
                assert_eq!(first, render(&image, &stream, scope));
                stream.phase += 0.14;
                let mut pixels = render(&image, &stream, scope);
                assert!(
                    first.iter().zip(&pixels).filter(|(a, b)| a != b).count() > 100,
                    "{vent:?} {yaw}"
                );
                let (right, top, bottom) = Frame::new(&image, &mut pixels, scope).clip;
                for (i, row) in pixels.chunks_exact(image.width).enumerate() {
                    let outside = if (top..bottom).contains(&i) {
                        &row[right..]
                    } else {
                        row
                    };
                    assert!(outside.iter().all(|&c| c == 0));
                }
                image.scene_depth.fill(1.8);
                assert!(render(&image, &stream, scope).iter().all(|&c| c == 0));
            }
        }
    }

    #[test]
    fn a_flipped_fan_reverses_the_motion_and_changes_the_mouth_colour() {
        let image = twin::Image::mist_fixture(std::f32::consts::FRAC_PI_2, 0., 240);
        let vent = Vent::Case(FanSlot::SideUpper);
        let render = |intake: bool, phase: f32| {
            let mut volume = image.volume(vent, true).unwrap();
            volume.intake = intake;
            let stream = Stream {
                vent,
                phase,
                volume,
                selected: true,
            };
            render(&image, &stream, Scope::Detail(vent.drive()))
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
        for part in [
            Part::Top,
            Part::Side,
            Part::Bottom,
            Part::Cpu,
            Part::Psu,
            Part::Gpu,
            Part::Board,
        ] {
            assert!(mist_coverage(part) < mist_coverage(Part::Empty));
        }
    }

    #[test]
    fn home_flow_reaches_the_right_half_but_respects_the_layout_divider() {
        let image = twin::Image::mist_fixture(0., 0., 720);
        let vent = Vent::Case(FanSlot::TopRight);
        let stream = Stream {
            vent,
            phase: 0.2,
            selected: false,
            volume: image.volume(vent, false).unwrap(),
        };
        let home = render(&image, &stream, Scope::Home);
        assert!(home.iter().filter(|&&c| c != 0).count() > 100);
        let layout = render(&image, &stream, Scope::Layout(FanSlot::TopRight, true));
        assert!(layout.iter().all(|&c| c == 0));
    }

    #[test]
    fn local_mist_does_not_span_the_case() {
        let image = twin::Image::mist_fixture(-0.76, 0.29, 236);
        for vent in vents() {
            let Some(volume) = image.volume(vent, false) else {
                continue;
            };
            let f = volume.flow;
            let stream = Stream {
                vent,
                phase: 0.3,
                volume,
                selected: false,
            };
            let pixels = render(&image, &stream, Scope::Layout(FanSlot::TopLeft, true));
            let mut visible = 0;
            for (idx, _) in pixels.iter().enumerate().filter(|(_, c)| **c != 0) {
                let x = (idx % image.width) as f32 + 0.5 - f.center.0;
                let y = (idx / image.width) as f32 + 0.5 - f.center.1;
                let radius = if matches!(vent, Vent::Case(_)) {
                    f.radius / 0.84
                } else {
                    f.radius
                };
                assert!(
                    x * x + y * y < (1.5 * radius).powi(2),
                    "{vent:?} leaked to {x},{y}"
                );
                visible += 1;
            }
            assert!(visible > 80, "{vent:?} {visible}");
        }
    }
}
