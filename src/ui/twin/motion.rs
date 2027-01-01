//! Interruptible, wall-clock camera moves. Only the view owns this state.
//! There is no animation timer while the view is at rest.
use super::{Angle, Camera, FanSlot, Instant, Part, V, View, WIDTH, mesh, raster};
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

// Interpolate the ratio, so travelling from 1x to the 8.42x CPU close-up
// covers the same relative magnification during each half of the flight.
fn magnify(a: f32, b: f32, t: f32) -> f32 {
    if a == b { a } else { a * (b / a).powf(t) }
}

impl Lens {
    fn interpolate(self, b: Self, t: f32) -> Self {
        Self {
            scale: magnify(self.scale, b.scale, t),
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
    lenses: [Lens; 2],
    inspector_from: (Part, f32),
    progress: f32,
    start_slope: f32,
    slope: f32,
}

impl Flight {
    fn inspector(&self) -> (Part, f32) {
        let (old, visibility) = self.inspector_from;
        if super::DETAILS.contains(&self.next) {
            (self.next, mix(visibility, 1., self.progress))
        } else {
            (old, visibility * (1. - self.progress))
        }
    }

    // Carry only the component of the old velocity along the new path.
    // A reversal starts from rest. Slopes in [0, 3] keep the cubic monotone.
    fn carry(&self, current: Camera, target: Camera, duration: Duration) -> f32 {
        let delta = |a: Camera, b: Camera| {
            [
                (b.yaw - a.yaw + PI).rem_euclid(TAU) - PI,
                b.pitch - a.pitch,
                (b.zoom / a.zoom).ln(),
                (b.offset.0 - a.offset.0) / 300.,
                (b.offset.1 - a.offset.1) / 300.,
                b.clearance - a.clearance,
                b.card - a.card,
                b.pcb - a.pcb,
                b.package - a.package,
                b.lid_lift - a.lid_lift,
            ]
        };
        let outgoing = delta(self.from, self.to);
        let incoming = delta(current, target);
        let mut dot = 0.;
        let mut length_sq = 0.;
        for (u, v) in outgoing.into_iter().zip(incoming) {
            dot += u * v;
            length_sq += v * v;
        }
        let ratio = duration.as_secs_f32() / self.duration.as_secs_f32();
        (self.slope * ratio * dot / length_sq.max(1e-6)).clamp(0., 3.)
    }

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
        let [l, r] = self.lenses;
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
            zoom: magnify(a.zoom, b.zoom, t),
            offset: (
                mix(a.offset.0, b.offset.0, t),
                mix(a.offset.1, b.offset.1, t),
            ),
            exploded: b.exploded,
            lens: Some(lens),
            clearance: mix(a.clearance, b.clearance, t),
            card: mix(a.card, b.card, t),
            pcb: mix(a.pcb, b.pcb, t),
            package: mix(a.package, b.package, t),
            lid_lift: mix(a.lid_lift, b.lid_lift, t),
            emphasis,
        };
        (camera, part)
    }
}

impl Camera {
    // The card, PCB and CPU inspection cameras roll by a quarter turn. The
    // drag and its inertial tail should still follow the mouse on screen.
    pub(super) fn orbit_delta(self, yaw: f32, pitch: f32) -> (f32, f32) {
        if self.card == 1. || self.pcb == 1. || self.package == 1. {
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
            self.pulse_start = None;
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
                // Cubic Hermite curve with zero terminal velocity. Evaluate
                // from elapsed time directly, even if a timer tick was missed.
                let u = 1. - t;
                f.progress = t * t * (3. - 2. * t) + f.start_slope * t * u * u;
                f.slope = u * (6. * t + f.start_slope * (1. - 3. * t));
            }
        }
    }

    fn transition(&mut self, from: (Camera, Part), to: (Camera, Part), ms: u64) {
        self.clear_fan_hover();
        // A second click starts at the pose currently on screen, without
        // snapping to the previous destination or queuing a second flight.
        let previous = self.flight.take();
        let (camera, part) = previous.as_ref().map_or(from, Flight::frame);
        self.over_base = false;
        if self.animations && (camera, part) != to {
            let duration = Duration::from_millis(ms);
            let start_slope = if ms <= 200 {
                3. // Release inertia and mouse wheel zoom respond immediately.
            } else {
                previous
                    .as_ref()
                    .map_or(0., |f| f.carry(camera, to.0, duration))
            };
            let visible = if super::DETAILS.contains(&part) {
                1.
            } else {
                0.
            };
            let inspector_from = previous.as_ref().map_or((part, visible), Flight::inspector);
            self.flight = Some(Flight {
                start: Instant::now(),
                duration,
                from: camera,
                to: to.0,
                old: part,
                next: to.1,
                lenses: [raster::lens(camera), raster::lens(to.0)],
                inspector_from,
                progress: 0.,
                start_slope,
                slope: start_slope,
            });
        }
    }
    pub(super) fn goto(&mut self, camera: Camera, part: Part, ms: u64) {
        self.transition((self.camera, self.selected), (camera, part), ms);
        self.camera = camera;
        self.selected = part;
    }
    pub fn panel(&mut self, open: bool, center: i32) {
        self.sheet_open = open;
        self.clear_fan_hover();
        if self.active_fan.is_some() {
            self.finish_motion();
            return;
        }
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
        let (part, visible) = self
            .flight
            .as_ref()
            .map_or((self.selected, 1.), Flight::inspector);
        (super::DETAILS.contains(&part) && visible > 0.)
            .then(|| (part, (384. * (1. - visible)).round() as i32))
    }
    pub fn dismiss(&mut self) -> bool {
        if self.active_fan.is_some() {
            return self.dismiss_fan();
        }
        if self.selected == Part::Empty {
            return false;
        }
        if self.selected == Part::Gpu && self.pcb() {
            self.toggle_gpu();
            return true;
        }
        self.close_inspector();
        true
    }

    // Escape steps back inside an inspection. The close icon always leaves
    // the entire inspection, even from the PCB or a fan over an intake view.
    pub fn close_inspector(&mut self) {
        if self.active_fan.is_some() {
            self.dismiss_fan();
            if self.selected == Part::Empty {
                return;
            }
        }
        self.gpu_overview = None;
        let target = self.overview.take().unwrap_or(self.camera);
        self.goto(target, Part::Empty, 345);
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

    fn card_pose() -> Camera {
        Camera {
            yaw: 1.47,
            pitch: -0.060,
            zoom: 1.64,
            card: 1.,
            offset: (-182., 7.),
            ..Default::default()
        }
    }

    pub fn toggle_gpu(&mut self) {
        if self.selected != Part::Gpu || self.active_fan.is_some() {
            return;
        }
        // This nested return pose is independent of the original case
        // camera. Reassembling after a PCB orbit restores the user's card.
        let target = if self.pcb() {
            self.gpu_overview.take().unwrap_or_else(Self::card_pose)
        } else {
            self.gpu_overview = Some(self.camera);
            Camera {
                yaw: 1.42,
                pitch: -0.085,
                zoom: 2.4,
                pcb: 1.,
                offset: (-182., 7.),
                ..Default::default()
            }
        };
        self.goto(target, Part::Gpu, 640);
    }

    fn aim_board(&mut self, part: Part, rear: bool, ms: u64) {
        // All three inspectors share one PCB frame. Only the selected part
        // and its readouts change when moving between the front-side tabs.
        self.goto(
            Camera {
                yaw: if rear { PI - 0.14 } else { 0.14 },
                pitch: 0.10,
                zoom: 2.02,
                offset: (-182., 20.),
                clearance: 1.,
                ..Default::default()
            },
            part,
            ms,
        );
    }

    pub fn flip_board(&mut self) {
        if super::is_board_view(self.selected) {
            self.aim_board(self.selected, !self.board_rear(), 540);
        }
    }

    pub fn inspect(&mut self, part: Part, x: i32, y: i32) {
        // Selecting the parent tab while inspecting a rotor is a single
        // Back action. Avoid applying the same-part toggle a second time.
        if self.active_fan.is_some() && self.fan_parent.is_some_and(|(_, parent)| parent == part) {
            self.dismiss_fan();
            return;
        }
        self.leave_fan_for_inspection();
        if part == self.selected || part == Part::Empty {
            self.dismiss();
            return;
        }
        self.gpu_overview = None;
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
            self.goto(Self::card_pose(), Part::Gpu, 480);
            return;
        }
        if super::is_board_view(part) {
            // DIMMs are on the front even when arriving from a rear M.2 slot.
            let rear = part != Part::Memory
                && self.board_rear()
                && (self.camera.clearance == 1. || x != 0 || y != 0);
            let flip = self.camera.clearance == 1. && rear != self.board_rear();
            self.aim_board(part, rear, if flip { 540 } else { 380 });
            return;
        }
        // Aim at an actual point on the part rather than enlarging a bitmap.
        // Keep the plan/elevation orientation when inspecting a dimension.
        let (mut pin, yaw, pitch, zoom) = match part {
            Part::Fan => (V(-26., -100., 23.), 0.12, -0.52, 1.90),
            Part::Psu => (mesh::PSU_CENTER, 0.14, 0.09, 1.42),
            // Frame the whole underside, including the feet around the intake.
            Part::Bottom => (V(0., -207., 0.), 0.20, -1.09, 1.57),
            Part::Top => (
                (mesh::TOP_FANS[0] + mesh::TOP_FANS[1]) * 0.5,
                0.19,
                1.02,
                1.32,
            ),
            Part::Side => (
                (mesh::fan_center(self.layout, FanSlot::SideUpper)
                    + mesh::fan_center(self.layout, FanSlot::SideLower))
                    * 0.5,
                -1.08,
                0.15,
                1.32,
            ),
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
        if pose.clearance != self.camera.clearance
            || pose.pcb != self.camera.pcb
            || pose.card != self.camera.card
        {
            pose.clearance = self.camera.clearance;
            pose.card = self.camera.card;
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
        // Time-weighted low-pass filter, independent of pointer polling rate.
        // exp_m1 retains sub-millisecond movement and supports batched messages.
        const TAU_S: f32 = 0.028;
        let dt = now.saturating_duration_since(last).as_secs_f32();
        let alpha = -(-dt / TAU_S).exp_m1();
        let gain = if dt == 0. { TAU_S.recip() } else { alpha / dt };
        self.last_move = Some((now, x, y));
        self.velocity = (
            (1. - alpha) * self.velocity.0 + (px - x) as f32 * gain,
            (1. - alpha) * self.velocity.1 + (y - py) as f32 * gain,
        );
    }

    pub(super) fn glide(&mut self, now: Instant) {
        if !self.animations {
            return;
        }
        let mut end = self.camera;
        end.lens = None;
        if !self.pan
            && let Some((last, _, _)) = self.last_move
        {
            // A short pause before release progressively suppresses inertia.
            // Cap the total angle, preserving direction on diagonal flicks.
            let age = now.saturating_duration_since(last).as_secs_f32();
            let fade = ((0.065 - age) / 0.049).clamp(0., 1.);
            let (vx, vy) = end.orbit_delta(self.velocity.0, self.velocity.1);
            let speed = vx.hypot(vy);
            let travel = (speed * 0.009 * 0.055).min(0.22) * fade;
            if travel >= 0.022 {
                end.yaw += vx * (travel / speed);
                end.pitch = (end.pitch + vy * (travel / speed)).clamp(-1.45, 1.45);
            }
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
    fn gpu_assembly_remembers_its_own_camera_and_the_original_case() {
        let mut v = View::default();
        v.align(Angle::Top);
        let case = v.camera;
        v.inspect(Part::Gpu, 0, 0);
        assert!(!v.pcb());
        assert_eq!(v.camera.card, 1.);
        v.down(266, 300, false);
        v.up(323, 318);
        v.zoom(120, 273, 301);
        let card = v.camera;
        assert_ne!(card, View::card_pose());
        v.inspect_fan(mesh::Drive::Gpu(2));
        assert!(v.active_fan.is_none());
        assert_eq!(v.selected, Part::Gpu);
        assert_eq!(v.camera, card);

        v.enable_motion(true);
        v.toggle_gpu();
        step(&mut v, 320);
        let midway = v.flight.as_ref().unwrap().frame().0;
        assert_eq!((midway.card, midway.pcb), (0.5, 0.5));
        assert!(v.dismiss());
        assert_eq!(v.flight.as_ref().unwrap().frame().0, midway);
        step(&mut v, 640);
        assert_eq!(v.camera, card);
        v.toggle_gpu();
        step(&mut v, 640);
        v.camera.yaw += 1.3;
        assert!(v.dismiss());
        assert_eq!(v.camera, card);
        assert!(v.dismiss());
        assert_eq!(v.camera, case);
        assert_eq!(v.selected, Part::Empty);
    }

    #[test]
    fn interrupted_inspector_never_jumps_to_either_edge() {
        let mut v = View::default();
        v.enable_motion(true);
        v.inspect(Part::Cpu, 0, 0);
        step(&mut v, 140);
        let (_, partial) = v.inspector_pose().unwrap();
        assert!((1..384).contains(&partial));
        v.inspect(Part::Gpu, 0, 0);
        assert_eq!(v.inspector_pose(), Some((Part::Gpu, partial)));
        step(&mut v, 180);
        let current = v.inspector_pose().unwrap();
        assert!(current.1 < partial);
        v.dismiss();
        assert_eq!(v.inspector_pose(), Some(current));
        step(&mut v, 150);
        let closing = v.inspector_pose().unwrap().1;
        assert!(closing > current.1);
        v.inspect(Part::Board, 0, 0);
        assert_eq!(v.inspector_pose(), Some((Part::Board, closing)));
        step(&mut v, 380);
        assert_eq!(v.inspector_pose(), Some((Part::Board, 0)));
    }

    #[test]
    fn retarget_keeps_forward_angular_velocity_and_cannot_overshoot() {
        let mut v = View::default();
        v.enable_motion(true);
        let start = v.camera;
        v.goto(
            Camera {
                yaw: start.yaw + 1.,
                ..start
            },
            Part::Empty,
            500,
        );
        step(&mut v, 249);
        let before = v.flight.as_ref().unwrap().frame().0.yaw;
        step(&mut v, 250);
        let at = v.flight.as_ref().unwrap().frame().0.yaw;
        let target = start.yaw + 1.5;
        v.goto(
            Camera {
                yaw: target,
                ..start
            },
            Part::Empty,
            420,
        );
        step(&mut v, 1);
        let after = v.flight.as_ref().unwrap().frame().0.yaw;
        assert!(((after - at) - (at - before)).abs() < 0.00002);
        let mut last = after;
        for ms in 2..420 {
            step(&mut v, ms);
            let yaw = v.flight.as_ref().unwrap().frame().0.yaw;
            assert!(yaw >= last && yaw <= target);
            last = yaw;
        }
    }

    #[test]
    fn detail_zoom_tracks_elapsed_time_at_any_frame_cadence() {
        let mut v = View::default();
        v.enable_motion(true);
        let start = v.camera;
        v.inspect(Part::Cpu, 0, 0);
        let target = v.camera;
        for cadence in [4, 8, 16, 33, 80, 280] {
            let mut trial = View::default();
            trial.enable_motion(true);
            trial.inspect(Part::Cpu, 0, 0);
            for ms in (0..280).step_by(cadence) {
                step(&mut trial, ms);
            }
            step(&mut trial, 280);
            let mid = trial.flight.as_ref().unwrap().frame().0;
            assert!((mid.zoom.powi(2) - start.zoom * target.zoom).abs() < 1e-5);
            let expected = raster::lens(start).scale * raster::lens(target).scale;
            assert!((raster::lens(mid).scale.powi(2) - expected).abs() < 1e-5);
            step(&mut trial, 640);
            assert!(!trial.animating());
            assert_eq!(trial.camera, target);
        }
    }

    #[test]
    fn pointer_rate_does_not_change_release_distance() {
        let flick = |stride: u64, pause: u64| {
            let mut v = View::default();
            v.enable_motion(true);
            v.down(0, 0, false);
            let start = v.last_move.unwrap().0;
            // One pixel every four milliseconds, coalesced at slower rates.
            for ms in (stride..=160).step_by(stride as usize) {
                v.track_motion((ms / 4) as i32, 0, start + Duration::from_millis(ms));
            }
            let yaw = v.camera.yaw;
            v.glide(start + Duration::from_millis(160 + pause));
            yaw - v.camera.yaw
        };
        let fast = flick(1, 0);
        assert!((0.12..0.13).contains(&fast));
        for stride in [4, 8, 16, 32, 40] {
            assert!((fast - flick(stride, 0)).abs() < 1e-5);
        }
        assert!((0.01..fast).contains(&flick(8, 40)));
        assert_eq!(flick(8, 70), 0.);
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
