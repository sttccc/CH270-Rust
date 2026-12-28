//! Interruptible, wall-clock camera moves. Only the view owns this state.
//! There is no animation timer while the view is at rest.
use super::{Angle, Camera, Instant, Part, V, View, WIDTH, mesh, raster};
use std::{
    f32::consts::{PI, TAU},
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Lens {
    pub scale: f32,
    pub perspective: f32,
    pub spread: f32,
    pub floor: f32,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
impl Lens {
    fn interpolate(self, b: Self, t: f32) -> Self {
        Self {
            scale: mix(self.scale, b.scale, t),
            perspective: mix(self.perspective, b.perspective, t),
            spread: mix(self.spread, b.spread, t),
            floor: mix(self.floor, b.floor, t),
        }
    }
}

pub(super) struct Flight {
    start: Instant,
    duration: Duration,
    from: Camera,
    to: Camera,
    old: Part,
    next: Part,
    progress: f32,
    ease_out: bool,
}

impl Flight {
    pub(super) fn frame(&self) -> (Camera, Part) {
        let t = self.progress;
        let a = self.from;
        let b = self.to;
        if t <= 0. {
            return (a, self.old);
        }
        if t >= 1. {
            return (b, self.next);
        }
        let l = raster::lens(a);
        let r = raster::lens(b);
        let turn = (b.yaw - a.yaw + PI).rem_euclid(TAU) - PI;
        let (part, emphasis) = if self.old == self.next {
            (self.next, mix(a.emphasis, 1., t))
        } else if self.old == Part::Empty {
            (self.next, t)
        } else if self.next == Part::Empty {
            (self.old, (1. - t) * a.emphasis)
        } else if t < 0.5 {
            (self.old, (1. - 2. * t) * a.emphasis)
        } else {
            (self.next, 2. * t - 1.)
        };
        let mut lens = l.interpolate(r, t);
        // At the half-turn the near corner of a tilted PCB is closer to the
        // viewer than either endpoint. Pull back briefly to keep it in frame.
        if a.clearance == 1. && b.clearance == 1. && turn.abs() > PI * 0.5 {
            lens.scale *= 1. - 0.13 * (PI * t).sin().powi(2);
        }
        let camera = Camera {
            angle: if t < 0.5 { a.angle } else { b.angle },
            yaw: a.yaw + turn * t,
            pitch: mix(a.pitch, b.pitch, t),
            zoom: mix(a.zoom, b.zoom, t),
            offset: (
                mix(a.offset.0, b.offset.0, t),
                mix(a.offset.1, b.offset.1, t),
            ),
            exploded: b.exploded,
            lens: Some(lens),
            clearance: mix(a.clearance, b.clearance, t),
            pcb: mix(a.pcb, b.pcb, t),
            package: mix(a.package, b.package, t),
            lid_lift: mix(a.lid_lift, b.lid_lift, t),
            emphasis,
        };
        (camera, part)
    }
}

impl Camera {
    // The PCB and CPU inspection cameras roll by a quarter turn. Both the
    // drag and its inertial tail should still follow the mouse on screen.
    pub(super) fn orbit_delta(self, yaw: f32, pitch: f32) -> (f32, f32) {
        if self.pcb == 1. || self.package == 1. {
            (-pitch, yaw)
        } else {
            (yaw, pitch)
        }
    }

    pub(super) fn panel(x: i32) -> Self {
        Self {
            offset: ((x - WIDTH / 2) as f32, 0.),
            ..Default::default()
        }
    }
}

impl View {
    pub fn enable_motion(&mut self, enabled: bool) {
        self.animations = enabled;
        if !enabled {
            self.flight = None;
            self.live.pause();
        }
    }
    pub fn animating(&self) -> bool {
        self.flight.is_some()
    }
    pub fn finish_motion(&mut self) {
        self.flight = None;
    }

    pub fn advance(&mut self, now: Instant) {
        self.live.step(now);
        if let Some(f) = &mut self.flight {
            let t = now.saturating_duration_since(f.start).as_secs_f32() / f.duration.as_secs_f32();
            if t >= 1. {
                self.flight = None;
            } else {
                f.progress = if f.ease_out {
                    1. - (1. - t).powi(3)
                } else {
                    t * t * (3. - 2. * t)
                };
            }
        }
    }

    fn transition(&mut self, from: (Camera, Part), to: (Camera, Part), ms: u64) {
        // A second click starts at the pose currently on screen, without
        // snapping to the previous destination or queuing a second flight.
        let (camera, part) = self.flight.take().map_or(from, |f| f.frame());
        self.over_base = false;
        if self.animations && (camera, part) != to {
            self.flight = Some(Flight {
                start: Instant::now(),
                duration: Duration::from_millis(ms),
                from: camera,
                to: to.0,
                old: part,
                next: to.1,
                progress: 0.,
                ease_out: ms <= 200,
            });
        }
    }
    pub(super) fn goto(&mut self, camera: Camera, part: Part, ms: u64) {
        self.transition((self.camera, self.selected), (camera, part), ms);
        self.camera = camera;
        self.selected = part;
    }
    pub fn panel(&mut self, open: bool, center: i32) {
        let scene = (self.camera, self.selected);
        let panel = (Camera::panel(center), Part::Empty);
        if open {
            self.transition(scene, panel, 330);
        } else {
            self.transition(panel, scene, 330);
        }
    }
    pub fn detail_slide(&self) -> Option<(Part, f32)> {
        self.flight
            .as_ref()
            .filter(|f| f.old != f.next)
            .map(|f| (f.old, f.progress))
    }
    /// Slide on open/close, keeping the tabs in place across devices.
    pub fn inspector_pose(&self) -> Option<(Part, i32)> {
        let (previous, t) = self.detail_slide().unwrap_or((Part::Empty, 1.));
        let (part, hidden) = match (super::DETAILS.contains(&previous), self.details()) {
            (false, false) => return None,
            (false, true) => (self.selected, 1. - t),
            (true, false) => (previous, t),
            (true, true) => (self.selected, 0.),
        };
        Some((part, (384. * hidden).round() as i32))
    }
    pub fn dismiss(&mut self) -> bool {
        if self.selected == Part::Empty {
            return false;
        }
        let target = self.overview.take().unwrap_or(self.camera);
        self.goto(target, Part::Empty, 345);
        true
    }

    pub fn board_rear(&self) -> bool {
        self.camera.yaw.cos() < 0.
    }

    pub fn pcb(&self) -> bool {
        self.camera.pcb == 1.
    }

    pub fn delidded(&self) -> bool {
        self.camera.lid_lift == 1.
    }

    pub fn toggle_lid(&mut self) {
        if self.selected == Part::Cpu {
            let target = Camera {
                lid_lift: if self.delidded() { 0. } else { 1. },
                ..self.camera
            };
            self.goto(target, Part::Cpu, 385);
        }
    }

    fn aim_gpu(&mut self, pcb: bool) {
        let mut target = if pcb {
            Camera {
                yaw: 1.42,
                pitch: -0.085,
                zoom: 2.4,
                pcb: 1.,
                offset: (-182., 7.),
                ..Default::default()
            }
        } else {
            Camera {
                yaw: 1.13,
                pitch: 0.09,
                zoom: 1.48,
                ..Default::default()
            }
        };
        if !pcb {
            target.offset = raster::focus_offset(target, Part::Gpu, mesh::graphics::COOLER);
            target.offset.0 -= 180.;
        }
        self.goto(target, Part::Gpu, 480);
    }

    pub fn toggle_gpu(&mut self) {
        if self.selected == Part::Gpu {
            self.aim_gpu(!self.pcb());
        }
    }

    fn aim_board(&mut self, part: Part, rear: bool, ms: u64) {
        let (yaw, pitch, zoom) = if rear {
            (PI - 0.17, -0.14, 1.99)
        } else if part == Part::Storage {
            (0.10, -0.13, 2.04)
        } else {
            (0.16, -0.39, 2.02)
        };
        self.goto(
            Camera {
                yaw,
                pitch,
                zoom,
                offset: (-182., 12.),
                clearance: 1.,
                ..Default::default()
            },
            part,
            ms,
        );
    }

    pub fn flip_board(&mut self) {
        if matches!(self.selected, Part::Board | Part::Storage) {
            self.aim_board(self.selected, !self.board_rear(), 540);
        }
    }

    pub fn inspect(&mut self, part: Part, x: i32, y: i32) {
        if part == self.selected || part == Part::Empty {
            self.dismiss();
            return;
        }
        let origin = *self.overview.get_or_insert(self.camera);
        if part == Part::Cpu {
            self.goto(
                Camera {
                    yaw: 0.21,
                    pitch: -0.14,
                    zoom: 8.42,
                    offset: (-182., 10.),
                    package: 1.,
                    lid_lift: 1.,
                    ..Default::default()
                },
                Part::Cpu,
                560,
            );
            return;
        }
        if part == Part::Gpu {
            self.aim_gpu(true);
            return;
        }
        if matches!(part, Part::Board | Part::Storage) {
            // Preserve the active side when selecting a slot or switching tabs.
            let rear = self.board_rear() && (self.camera.clearance == 1. || x != 0 || y != 0);
            self.aim_board(part, rear, 380);
            return;
        }
        // Aim at an actual point on the part rather than enlarging a bitmap.
        // Keep the plan/elevation orientation when inspecting a dimension.
        let (mut pin, yaw, pitch, zoom) = match part {
            Part::Fan => (V(-26., -100., 23.), 0.12, -0.52, 1.90),
            Part::Memory => (V(-28., 23., -39.), 0.05, 0.045, 1.68),
            Part::Psu => (mesh::PSU_CENTER, 0.14, 0.09, 1.42),
            // Frame the whole underside, including the feet around the intake.
            Part::Bottom => (V(0., -207., 0.), 0.20, -1.09, 1.57),
            Part::Top => (V(2., 218.5, 41.), 0.19, 1.02, 1.32),
            Part::Side => (V(-131., 15., 36.), -1.08, 0.15, 1.32),
            Part::Case => (V::default(), 0.60, 0.27, 1.03),
            _ => return,
        };
        let mut target = if origin.angle == Angle::Orbit
            || part == Part::Bottom
            || super::DETAILS.contains(&part)
        {
            Camera {
                yaw,
                pitch,
                zoom,
                exploded: origin.exploded,
                ..Default::default()
            }
        } else {
            if let Some(label) = origin.angle.labels(self.layout).iter().find(|l| {
                l.part == part
                    && (l.pos.0..l.pos.0 + 132).contains(&x)
                    && (l.pos.1..l.pos.1 + 81).contains(&y)
            }) {
                pin = label.pin;
            }
            Camera {
                zoom: 1.26,
                offset: (0., 0.),
                ..origin
            }
        };
        target.offset = raster::focus_offset(target, part, pin);
        if super::DETAILS.contains(&part) {
            target.offset.0 = (target.offset.0 - 180.).max(-310.);
        }
        self.goto(target, part, 380);
    }

    pub(super) fn drag_origin(&self) -> Camera {
        let Some(flight) = &self.flight else {
            return self.camera;
        };
        let (mut pose, _) = flight.frame();
        // Camera motion may be interrupted. The assembly must never stay
        // half removed after grabbing the view during a board transition.
        if pose.package != self.camera.package {
            return self.camera;
        }
        pose.lid_lift = self.camera.lid_lift;
        if pose.clearance != self.camera.clearance || pose.pcb != self.camera.pcb {
            pose.clearance = self.camera.clearance;
            pose.pcb = self.camera.pcb;
            pose.exploded = self.camera.exploded;
            pose.lens = None;
            pose.emphasis = 1.;
            pose.angle = Angle::Orbit;
        }
        if let Some(lens) = pose.lens {
            pose.angle = Angle::Orbit;
            pose.emphasis = 1.;
            pose.exploded = lens.spread > 0.5;
        }
        pose
    }

    // On leaving a plan or elevation, keep the first few pixels of mouse
    // travel from changing the scale and perspective in a single frame.
    pub(super) fn orbit_lens(&mut self, start: Camera, distance: f32) {
        self.camera.lens = None;
        if self.animations
            && distance < 110.
            && (start.angle != Angle::Orbit || start.lens.is_some())
        {
            let t = distance / 110.;
            self.camera.lens = Some(
                raster::lens(start).interpolate(raster::lens(self.camera), t * t * (3. - 2. * t)),
            );
        }
    }

    pub(super) fn track_motion(&mut self, x: i32, y: i32, now: Instant) {
        let Some((last, px, py)) = self.last_move else {
            return;
        };
        if (x, y) == (px, py) {
            return;
        }
        let dt = now.saturating_duration_since(last).as_secs_f32().max(0.008);
        self.last_move = Some((now, x, y));
        self.velocity = ((px - x) as f32 / dt, (y - py) as f32 / dt);
    }

    pub(super) fn glide(&mut self, now: Instant) {
        if !self.animations {
            return;
        }
        let mut end = self.camera;
        end.lens = None;
        let flick = !self.pan
            && self.last_move.is_some_and(|(t, _, _)| {
                now.saturating_duration_since(t) < Duration::from_millis(65)
            });
        // Ease to rest over 165 ms. Cap travel even for a very fast flick.
        let travel = |speed: f32| (speed * 0.009 * 0.055).clamp(-0.22, 0.22);
        let (dx, dy) = end.orbit_delta(travel(self.velocity.0), travel(self.velocity.1));
        if flick && dx.abs() + dy.abs() >= 0.022 {
            end.yaw += dx;
            end.pitch = (end.pitch + dy).clamp(-1.45, 1.45);
        }
        self.goto(end, self.selected, 165);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(view: &mut View, ms: u64) {
        let start = view.flight.as_ref().unwrap().start;
        view.advance(start + Duration::from_millis(ms));
    }

    #[test]
    fn inspection_slide_preserves_plan_and_restores_clearance() {
        let mut v = View::default();
        v.align(Angle::Top);
        let original = v.camera;
        v.enable_motion(true);
        v.inspect(Part::Board, 0, 0);
        step(&mut v, 190);
        assert_eq!(v.inspector_pose(), Some((Part::Board, 192)));
        step(&mut v, 380);
        assert_eq!(v.camera.clearance, 1.);
        v.inspect(Part::Storage, 0, 0);
        step(&mut v, 190);
        assert_eq!(v.inspector_pose(), Some((Part::Storage, 0)));
        step(&mut v, 380);
        v.dismiss();
        step(&mut v, 140);
        assert!(v.inspector_pose().unwrap().1 > 0);
        step(&mut v, 345);
        assert_eq!(v.inspector_pose(), None);
        assert_eq!(v.camera, original);
    }

    #[test]
    fn dragging_during_a_board_transition_keeps_the_selected_assembly() {
        let mut v = View::default();
        v.enable_motion(true);
        v.inspect(Part::Board, 0, 0);
        step(&mut v, 177);
        v.down(200, 180, false);
        v.up(245, 160);
        assert_eq!(v.camera.clearance, 1.);
        assert!(v.dismiss());
        step(&mut v, 155);
        v.down(230, 170, false);
        v.up(290, 150);
        assert_eq!(v.camera.clearance, 0.);
        assert_eq!(v.selected, Part::Empty);
    }

    #[test]
    fn preset_turns_take_the_short_arc_and_retarget_without_snapping() {
        let mut v = View::default();
        v.enable_motion(true);
        v.camera.yaw += 4. * TAU;
        let start = v.camera;
        v.align(Angle::Top);
        step(&mut v, 210);
        let (mid, _) = v.flight.as_ref().unwrap().frame();
        assert!((mid.yaw - start.yaw).abs() < 0.3);
        assert!((mid.lens.unwrap().perspective - 0.5).abs() < 0.001);
        v.align(Angle::Left);
        assert_eq!(v.flight.as_ref().unwrap().frame().0, mid);
        step(&mut v, 500);
        assert_eq!(v.angle(), Angle::Left);
        assert!(!v.animating());
        assert_eq!(v.camera.lens, None);
    }

    #[test]
    fn chained_inspections_and_settings_return_to_exact_user_pose() {
        let mut v = View::default();
        v.camera.offset = (23., -43.);
        v.camera.zoom = 1.23;
        v.camera.exploded = true;
        let original = v.camera;
        v.enable_motion(true);
        v.inspect(Part::Cpu, 0, 0);
        step(&mut v, 280);
        let (cam, part) = v.flight.as_ref().unwrap().frame();
        assert_eq!(part, Part::Cpu);
        assert!((cam.emphasis - 0.5).abs() < 0.001);
        assert!(v.detail_slide().is_some());
        v.inspect(Part::Gpu, 0, 0);
        step(&mut v, 480);
        let gpu = v.camera;
        assert_eq!(v.selected, Part::Gpu);
        v.panel(true, 236);
        step(&mut v, 115);
        v.panel(false, 236);
        step(&mut v, 330);
        assert_eq!(v.camera, gpu);
        assert!(v.dismiss());
        step(&mut v, 345);
        assert_eq!(v.camera, original);
        assert!(!v.dismiss());
        assert!(!v.animating());
    }

    #[test]
    fn grabbing_a_moving_view_stops_the_flight_and_inertia_is_bounded() {
        let mut v = View::default();
        v.enable_motion(true);
        v.align(Angle::Top);
        step(&mut v, 210);
        v.down(10, 10, false);
        v.motion(18, 10);
        assert!(!v.animating());
        assert!(v.camera.lens.is_some());
        let yaw = v.camera.yaw;
        v.velocity = (99999., 0.);
        v.glide(v.last_move.unwrap().0);
        assert!((v.camera.yaw - yaw).abs() <= 0.221);
        step(&mut v, 165);
        assert!(v.camera.lens.is_none());
        v.cancel();
        v.toggle_explode();
        step(&mut v, 220);
        assert!((v.flight.as_ref().unwrap().frame().0.lens.unwrap().spread - 0.5).abs() < 0.001);
        v.suspend();
        assert!(!v.animating());
        v.enable_motion(false);
        v.reset();
        v.inspect(Part::Cpu, 0, 0);
        assert_eq!(v.selected, Part::Cpu);
        assert!(!v.animating());
    }
}
