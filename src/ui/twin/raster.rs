//! Software triangle rasterizer. A depth buffer resolves opaque geometry and
//! an ID buffer supports mouse picking. The panes are composited afterwards.
//! Rotor motion and thermal tint share the same state as the GPU path.
pub(in crate::ui) mod air;
mod fan_pick;
pub(super) mod gpu;
mod lighting;
mod region;

use super::{
    Angle, Camera, HEIGHT, Part, WIDTH, live,
    mesh::{Face, Mesh, V, ZONES, board, graphics, processor},
    segments,
};

#[derive(Default)]
pub(in crate::ui) struct Image {
    pub(in crate::ui) angle: Angle,
    pub(in crate::ui) labels: Vec<super::Label>,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    ids: Vec<Part>,
    // Resolved at the same subpixel as the visible ID, only for mist views.
    pub(in crate::ui) scene_depth: Vec<f32>,
    depth_sample: f32,
    fan_map: fan_pick::FanMap,
    // Conservative mask, cleared on the next full render.
    visible: u16,
    spots: Vec<Spot>,
    base_edge: Vec<(usize, u32)>,
    display_rows: std::ops::Range<usize>,
    // None after a redraw. A cached (None, false) is a dark display.
    display_overlay: Option<(Option<[u16; 4]>, bool)>,
    pub anchors: [Option<(i32, i32)>; 4],
    pub board_tags: Vec<(&'static str, i32, i32)>,
    pub pcb_pins: [Option<(i32, i32)>; 4],
    pub gpu_pins: [Option<(i32, i32)>; 4],
    pub cpu_pins: [Option<(i32, i32)>; 4],
    pub board_pins: [Option<(i32, i32)>; 4],
}
struct Spot {
    pixel: usize,
    base: u32,
    column: usize,
    digit: usize,
    bit: u8,
    coverage: u32,
}
impl Image {
    /// The three front M.2 positions stack vertically on the upright board.
    /// Place their 76 × 40 captions on the inward side of each slot marker.
    pub(in crate::ui) fn slot_caption(x: i32, y: i32) -> (i32, i32) {
        (if x < 290 { x + 28 } else { x - 104 }, y - 20)
    }

    /// Frontmost part at each output pixel, resolved by either renderer.
    pub(in crate::ui) fn surface_ids(&self) -> &[Part] {
        &self.ids
    }

    fn label_at(&self, x: i32, y: i32) -> Option<&super::Label> {
        self.labels.iter().find(|label| label.contains(x, y))
    }
    pub(in crate::ui) fn placed_labels(
        &self,
        menu_bottom: Option<i32>,
    ) -> impl Iterator<Item = super::Label> + '_ {
        let mut next = menu_bottom.map(|v| v + 30 - super::TOP);
        self.labels.iter().copied().map(move |mut label| {
            if let Some(y) = &mut next
                && label.pos.0 > WIDTH / 2
            {
                label.pos.1 = label.pos.1.max(*y);
                *y = label.pos.1 + 116;
            }
            label
        })
    }
    // Keep the ungrouped surface ID for picking fans and backplates.
    fn surface(&self, x: i32, y: i32) -> Part {
        if self.width == 0
            || self.height == 0
            || !(0..WIDTH).contains(&x)
            || !(0..HEIGHT).contains(&y)
        {
            return Part::Empty;
        }
        self.ids[y as usize * self.height / HEIGHT as usize * self.width
            + x as usize * self.width / WIDTH as usize]
    }
    pub(super) fn pick(&self, x: i32, y: i32, labels: bool) -> Part {
        if labels && let Some(label) = self.label_at(x, y) {
            return label.part;
        }
        self.surface(x, y).selection()
    }
    // Locate the closest visible pixel of each part. Visit the rows nearest
    // the projection first, narrowing the search as soon as a match is found.
    // This also works when multiple fans share a picking ID or a pin is hidden.
    fn locate_labels(&mut self, proj: &Projection, ss: usize) {
        let step = ss as f32;
        for (j, tag) in self.labels.iter().enumerate() {
            if self.visible & (1 << tag.part as u8) == 0 {
                self.anchors[j] = None;
                continue;
            }
            let screen = proj.point(tag.pin + proj.offset(tag.part));
            let x = (screen.0 - 0.5) / step;
            let y = (screen.1 - 0.5) / step;
            let mid = (y.round() as usize).min(self.height - 1);
            let mut best = f32::INFINITY;
            let mut found = None;
            for d in 0..=mid.max(self.height - 1 - mid) {
                if (d as f32 - 0.51).max(0.).powi(2) > best {
                    break;
                }
                for row in [
                    mid.checked_sub(d),
                    (d != 0 && mid + d < self.height).then_some(mid + d),
                ]
                .into_iter()
                .flatten()
                {
                    let dy = (row as f32 - y).powi(2);
                    if dy > best {
                        continue;
                    }
                    let radius = (best - dy).sqrt() + 1.;
                    let left = ((x - radius) as usize).min(self.width);
                    let right = ((x + radius + 1.) as usize).min(self.width);
                    let line = &self.ids[row * self.width..(row + 1) * self.width];
                    for (offset, &part) in line[left..right].iter().enumerate() {
                        if part != tag.part {
                            continue;
                        }
                        let col = left + offset;
                        let dist = (col as f32 - x).powi(2) + dy;
                        if dist < best || (dist == best && Some((row, col)) < found) {
                            best = dist;
                            found = Some((row, col));
                        }
                    }
                }
            }
            self.anchors[j] = found.map(|(row, col)| {
                (
                    ((col as f32 + 0.5 / step) * WIDTH as f32 / self.width as f32) as i32,
                    ((row as f32 + 0.5 / step) * HEIGHT as f32 / self.height as f32) as i32,
                )
            });
        }
    }

    // Both backends use the same visible pixels for hover and digits.
    // Only rows intersecting the display need to query neighbouring IDs
    // and recover a world-space position from the depth buffer.
    fn display_row(
        &mut self,
        y: usize,
        proj: &Projection,
        ss: usize,
        quick: bool,
        part: impl Fn(usize, usize) -> Part,
        depth: impl Fn(usize, f32, f32) -> f32,
    ) {
        // Both rasterizers visit rows containing the display in increasing Y.
        if self.display_rows.is_empty() {
            self.display_rows.start = y;
        }
        self.display_rows.end = y + 1;
        let edge = (2 * self.width / WIDTH as usize).max(1);
        let shift = proj.offset(Part::Display);
        let v = (y * ss) as f32 + 0.5;
        for x in 0..self.width {
            let index = y * self.width + x;
            if self.ids[index] != Part::Display {
                continue;
            }
            let c = self.pixels[index];
            if !quick
                && x >= edge
                && x + edge < self.width
                && y >= edge
                && y + edge < self.height
                && [(x - edge, y), (x + edge, y), (x, y - edge), (x, y + edge)]
                    .into_iter()
                    .any(|(x, y)| part(x, y) != Part::Display)
            {
                self.base_edge.push((index, c));
            }
            let u = (x * ss) as f32 + 0.5;
            let z = depth(x, u, v);
            if z.is_finite()
                && let Some(s) = spot(proj.world(u, v, z) - shift, index, c)
            {
                self.spots.push(s);
            }
        }
    }

    pub(super) fn update(&mut self, values: Option<[u16; 4]>, highlight: bool) {
        if self.display_rows.is_empty() || self.display_overlay == Some((values, highlight)) {
            return;
        }
        self.display_overlay = Some((values, highlight));
        for &(pixel, original) in &self.base_edge {
            self.pixels[pixel] = if highlight {
                crate::ui::ACCENT
            } else {
                original
            };
        }
        let masks = values.map_or([[0; 4]; 4], |data| data.map(digit_masks));
        for s in &self.spots {
            self.pixels[s.pixel] = if masks[s.column][s.digit] & s.bit != 0 {
                mix(s.base, 0xe2fffe, s.coverage)
            } else {
                s.base
            }
        }
    }
}

fn digit_masks(value: u16) -> [u8; 4] {
    let mut digits = [0; 4];
    let mut n = value.min(9999);
    for digit in &mut digits {
        *digit = segments(b'0' + (n % 10) as u8);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    digits
}

#[test]
fn digit_masks_preserve_zero_blank_leading_digits_and_clamp() {
    for value in 0..=u16::MAX {
        let mut expected = [0; 4];
        for (digit, byte) in expected
            .iter_mut()
            .zip(value.min(9999).to_string().bytes().rev())
        {
            *digit = segments(byte);
        }
        assert_eq!(digit_masks(value), expected);
    }
}

struct Projection {
    perspective: f32,
    emphasis: f32,
    right: V,
    up: V,
    eye: V,
    width: f32,
    height: f32,
    scale: f32,
    spread: f32,
    clearance: f32,
    card: f32,
    pcb: f32,
    cooler_opacity: f32,
    package: f32,
    lid_lift: f32,
}
const DIST: f32 = 1660.;
impl Projection {
    fn new(camera: Camera, w: usize, h: usize) -> Self {
        let (s, c) = camera.yaw.sin_cos();
        let (a, b) = camera.pitch.sin_cos();
        let k = h as f32 / HEIGHT as f32;
        let fit = h as f32 / 560. * camera.zoom;
        // Both the graphics card and AM5 package sit a quarter turn from
        // their usual orientation in the I/O-down case.
        let graphics = camera.card + camera.pcb;
        // Give the heatsink time to lift away from the board before it
        // fades. Use the same weight for reassembly and interrupted flights.
        let fade = ((camera.pcb - 0.20) / 0.66).clamp(0., 1.);
        let (sin, cos) = ((graphics + camera.package) * std::f32::consts::FRAC_PI_2).sin_cos();
        let right = V(c, 0., -s);
        let up = V(-s * a, b, -c * a);
        // In the installed case +Y runs from the I/O edge to the DIMMs.
        // Turn the orbit frame with the PCB as it clears the case. Yaw then
        // flips the board left-to-right, keeping the top edge up on both sides.
        let (turn, align) = (camera.clearance * std::f32::consts::FRAC_PI_2).sin_cos();
        let board_axis = |V(x, y, z)| V(x * align - y * turn, x * turn + y * align, z);
        let mut projection = Self {
            perspective: if camera.angle == Angle::Orbit { 1. } else { 0. },
            // Keep the titanium finish visible while inspecting the whole PCB.
            emphasis: camera.emphasis
                * (1. - 0.76 * camera.clearance - graphics - camera.package).max(0.),
            right: board_axis(right * cos + up * sin),
            up: board_axis(up * cos - right * sin),
            eye: board_axis(V(s * b, a, c * b)),
            width: w as f32 * 0.5 + camera.offset.0 * k,
            height: h as f32 * super::CENTER_Y + camera.offset.1 * k,
            scale: fit * if camera.exploded { 0.694 } else { 0.91 },
            spread: if camera.exploded { 1. } else { 0. },
            clearance: camera.clearance,
            card: camera.card,
            pcb: camera.pcb,
            cooler_opacity: 1. - fade * fade * (3. - 2. * fade),
            package: camera.package,
            lid_lift: camera.lid_lift,
        };
        if let Some(lens) = camera.lens {
            projection.scale = lens.scale * k;
            projection.perspective = lens.perspective;
            projection.spread = lens.spread;
            if camera.clearance == 1. || graphics == 1. || camera.package == 1. {
                return projection;
            }
            // A tilted case can occupy more height than either endpoint.
            // Fit the moving envelope while preserving intentional zoom.
            let (rx, ry, rz) = (
                148. + 163. * lens.spread,
                243. + 102. * lens.spread,
                113. + 89. * lens.spread,
            );
            for x in [-rx, rx] {
                for y in [-ry, ry] {
                    for z in [-rz, rz] {
                        let p = V(x, y, z);
                        let d = 1. - lens.perspective * p.dot(projection.eye) / DIST;
                        let v = p.dot(projection.up);
                        let limit = if v > 0. { 0.457 } else { 0.49 };
                        let max_scale =
                            h as f32 * limit * d * camera.zoom.max(1.) / v.abs().max(1.);
                        projection.scale = projection.scale.min(max_scale);
                    }
                }
            }
            // Relax the case fit continuously as the board leaves the chassis.
            projection.scale += (camera.clearance + graphics + camera.package.powi(2))
                * (lens.scale * k - projection.scale);
            return projection;
        }
        // Exact orthogonal bases keep the same mm/pixel at every depth.
        // Both views use +Z for the glass side (down in plan, right in elevation).
        if camera.angle != Angle::Orbit {
            let (right, up, eye, scale) = match camera.angle {
                Angle::Top => (V(1., 0., 0.), V(0., 0., -1.), V(0., 1., 0.), 1.48),
                Angle::Left => (V(0., 0., 1.), V(0., 1., 0.), V(-1., 0., 0.), 1.01),
                Angle::Orbit => unreachable!(),
            };
            return Self {
                right,
                up,
                eye,
                scale: if camera.exploded {
                    projection.scale
                } else {
                    fit * scale
                },
                ..projection
            };
        }
        if camera.clearance == 1. || graphics == 1. || camera.package == 1. {
            return projection;
        }
        // Keep all eight corners in view when orbiting at normal zoom.
        let (rx, ry, rz) = if camera.exploded {
            (311., 345., 202.)
        } else {
            (148., 243., 113.)
        };
        for x in [-rx, rx] {
            for y in [-ry, ry] {
                for z in [-rz, rz] {
                    let p = V(x, y, z);
                    let screen_y =
                        p.dot(projection.up).abs() * DIST / (DIST - p.dot(projection.eye));
                    let limit = if camera.exploded {
                        302.
                    } else if p.dot(projection.up) > 0. {
                        249.
                    } else {
                        269.
                    };
                    projection.scale = projection.scale.min(fit * limit / screen_y);
                }
            }
        }
        projection
    }
    fn hidden(&self, part: Part) -> bool {
        if self.lid_lift == 1. && part == Part::CpuLid {
            return true;
        }
        if self.cooler_opacity == 0. && part == Part::Gpu {
            return true;
        }
        // In a direct flight between isolated views the weights still sum
        // to one. Do not bring the case fans back between those two views.
        let isolated = self.isolation();
        if isolated >= 1. - f32::EPSILON {
            return match part {
                Part::CpuLid | Part::CpuPackage => self.package == 0. && self.clearance == 0.,
                Part::Board | Part::Storage | Part::Memory => self.clearance == 0.,
                Part::GpuPcb => self.card == 0. && self.pcb == 0.,
                Part::Gpu => self.card == 0.,
                _ => true,
            };
        }
        part == Part::Case && self.spread.max(isolated) > 0.01
    }
    fn isolation(&self) -> f32 {
        self.clearance + self.card + self.pcb + self.package
    }
    fn fading_cooler(&self) -> bool {
        self.card + self.pcb >= 1. - f32::EPSILON
            && self.cooler_opacity > 0.
            && self.cooler_opacity < 1.
    }
    fn offset(&self, part: Part) -> V {
        // Centre the PCB itself on the orbit axis so the underside can be
        // inspected without the rest of the enclosure passing in front of it.
        let shift = match part {
            Part::Cpu | Part::Fan => V(-310., 0., 0.),
            Part::Gpu | Part::GpuPcb => V(310., 0., 0.),
            Part::Side => V(-200., 0., 0.),
            Part::Bottom | Part::Display => V(0., -175., 0.),
            Part::Psu | Part::Top => V(0., 170., 0.),
            _ => V::default(),
        };
        let separate = match part {
            Part::GpuPcb => V::default(),
            // Lift the cooler off the PCB before sliding it below the
            // board. The same curve runs backwards during reassembly.
            Part::Gpu => V(95., 0., -244. * self.pcb),
            Part::Top | Part::Psu => V(0., 255., 0.),
            Part::Display | Part::Bottom => V(0., -280., 0.),
            _ => V(-285., 0., 260.),
        };
        let lift = match part {
            Part::CpuPackage | Part::CpuLid => V::default(),
            Part::Cpu | Part::Fan => V(-210., -185., 120.),
            Part::Top | Part::Psu => V(-130., 290., 0.),
            _ => V(365., 0., -130.),
        };
        let cap = if part == Part::CpuLid {
            // First lift away from the dies, then slide the cover to the left.
            V(0., -83. * self.lid_lift.powi(2), 24. * self.lid_lift)
        } else {
            V::default()
        };
        let card = if matches!(part, Part::Gpu | Part::GpuPcb) {
            V::default()
        } else {
            separate
        };
        part.shift() * self.spread
            + (shift - board::CENTER) * self.clearance
            + (card - graphics::ASSEMBLY) * self.card
            + (separate - graphics::CENTER) * self.pcb
            + (lift - processor::CENTER) * self.package
            + cap
    }
    // Interpolate perspective in homogeneous coordinates. Its depth stays
    // monotonic even at the orthographic end, so picking and LEDs never pop.
    fn point(&self, p: V) -> V {
        let z = p.dot(self.eye) / DIST;
        let w = 1. / (1. - self.perspective * z);
        V(
            self.width + p.dot(self.right) * self.scale * w,
            self.height - p.dot(self.up) * self.scale * w,
            1. + z * w,
        )
    }
    fn world(&self, x: f32, y: f32, depth: f32) -> V {
        let u = (x - self.width) / self.scale;
        let v = (self.height - y) / self.scale;
        let z = depth - 1.;
        (self.right * u + self.up * v + self.eye * (z * DIST)) * (1. / (1. + self.perspective * z))
    }
    fn light(&self, face: &Face, focus: Part, tints: [Option<u32>; ZONES]) -> u32 {
        let mut normal = face.normal;
        let to_eye =
            self.eye * DIST - (face.vertices[0] + self.offset(face.part)) * self.perspective;
        if normal.dot(to_eye) < 0. {
            normal = normal * (-1.);
        }
        let finish = face.finish();
        let col = if face.color >> 24 == 0 {
            self.illuminate(finish, normal, to_eye.unit(), face.vertices[0])
        } else {
            finish.base & 0xffffff
        };
        let weight = u32::from(face.thermal_weight());
        if weight > 0
            && face.color >> 24 == 0
            && let Some(tint) = face.zone.and_then(|zone| tints[zone as usize])
        {
            let amount = weight as f32 * (0.73 + ((col >> 8) & 255) as f32 / 765.);
            return mix(col, tint, amount.round() as u32);
        }
        if face.part == focus {
            mix(col, 0x00d4b4, (100. * self.emphasis) as u32)
        } else if focus != Part::Empty && face.color >> 24 == 0 {
            mix(col, 0xc1cfd6, (67. * self.emphasis) as u32)
        } else {
            col
        }
    }
}

pub(super) fn lens(camera: Camera) -> super::motion::Lens {
    camera.lens.unwrap_or_else(|| {
        let proj = Projection::new(camera, WIDTH as usize, HEIGHT as usize);
        super::motion::Lens {
            scale: proj.scale,
            perspective: proj.perspective,
            spread: proj.spread,
            floor: if camera.angle == Angle::Top { 0. } else { 1. },
        }
    })
}
pub(super) fn focus_offset(camera: Camera, part: Part, pin: V) -> (f32, f32) {
    let proj = Projection::new(camera, WIDTH as usize, HEIGHT as usize);
    let point = proj.point(pin + proj.offset(part));
    (
        (proj.width - point.0).clamp(-260., 260.),
        (proj.height - point.1).clamp(-195., 195.),
    )
}

fn mix(a: u32, b: u32, t: u32) -> u32 {
    let rb = ((a & 0xff00ff) * (256 - t) + (b & 0xff00ff) * t) >> 8;
    let g = ((a & 0x00ff00) * (256 - t) + (b & 0x00ff00) * t) >> 8;
    (rb & 0xff00ff) | (g & 0x00ff00)
}

#[derive(Clone)]
struct Buffer {
    w: usize,
    h: usize,
    color: Vec<u32>,
    depth: Vec<f32>,
    id: Vec<Part>,
}
impl Buffer {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            color: vec![0; w * h],
            depth: vec![0.; w * h],
            id: vec![Part::Empty; w * h],
        }
    }
    // Interpolate reciprocal distance in perspective, linear depth in orthographic views.
    fn triangle(&mut self, [a, b, c]: [V; 3], part: Part, colors: [u32; 3], alpha: u32) {
        let [color, second, third] = colors;
        let smooth = color != second || color != third;
        let V(x, y, z) = a;
        let V(dx, dy, dz) = b - a;
        let V(ex, ey, ez) = c - a;
        let det = dx * ey - dy * ex;
        if det.abs() < 0.0001 {
            return;
        }
        let ix0 = x.min(b.0).min(c.0) as usize;
        let iy0 = y.min(b.1).min(c.1) as usize;
        let ix1 = (x.max(b.0).max(c.0).ceil() as usize).min(self.w);
        let iy1 = (y.max(b.1).max(c.1).ceil() as usize).min(self.h);
        if ix0 >= ix1 || iy0 >= iy1 {
            return;
        }
        let (ux, uy, vx, vy) = (ey / det, -ex / det, -dy / det, dx / det);
        let x0 = ix0 as f32 + 0.5 - x;
        for iy in iy0..iy1 {
            let y0 = iy as f32 + 0.5 - y;
            let (mut u, mut v) = (x0 * ux + y0 * uy, x0 * vx + y0 * vy);
            let row = iy * self.w;
            for i in row + ix0..row + ix1 {
                if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 {
                    let w = z + u * dz + v * ez;
                    if w > self.depth[i] {
                        if alpha == 0 {
                            self.depth[i] = w;
                            self.id[i] = part;
                            self.color[i] = if smooth {
                                let channel = |shift: u32| {
                                    let f = |c: u32| ((c >> shift) & 255) as f32;
                                    let a = f(color);
                                    (a + u * (f(second) - a) + v * (f(third) - a))
                                        .round()
                                        .clamp(0., 255.) as u32
                                };
                                channel(16) << 16 | channel(8) << 8 | channel(0)
                            } else {
                                color
                            };
                        } else {
                            self.color[i] = mix(self.color[i], color, alpha);
                        }
                    }
                }
                u += ux;
                v += vx;
            }
        }
    }
    fn shade(&mut self, ss: usize, focus: Part, proj: &Projection, quick: bool, solo: bool) {
        let offsets = std::array::from_fn::<_, 16, _>(|i| proj.offset(gpu::PARTS[i]));
        // Contact shadows on the interior. Sample neighbouring depths at
        // two radii; distant silhouettes should not shadow the whole case.
        let r = (self.h / 200).max(2);
        let outer = 2 * r;
        let taps = [
            r,
            r * self.w,
            outer + outer * self.w,
            outer * self.w - outer,
        ];
        // Approximate the GPU volume with a smooth, camera-independent
        // enclosure falloff. No extra per-frame 3D allocation on software.
        let t = (proj.spread.max(proj.isolation()) / 0.18).clamp(0., 1.);
        let assembled = 1. - t * t * (3. - 2. * t);
        let steps = if quick { &taps[..2] } else { &taps[..] };
        let weight = if quick { 38. } else { 19. };
        for y in outer..self.h.saturating_sub(outer) {
            for x in outer..self.w.saturating_sub(outer) {
                let i = y * self.w + x;
                let part = self.id[i];
                if part == Part::Empty {
                    continue;
                }
                let z = self.depth[i];
                let mut sum = 0;
                for &step in steps {
                    for j in [i - step, i + step] {
                        let d = self.depth[j] - z;
                        let occlusion =
                            ((d - 0.0018) * 340.).clamp(0., 1.) * ((0.065 - d) * 46.).clamp(0., 1.);
                        sum += (weight * occlusion) as u32;
                    }
                }
                // Recessed areas receive less light than the glass-side trim.
                let p = proj.world(x as f32 + 0.5, y as f32 + 0.5, z) - offsets[part as usize];
                let broad = (0.5 + (p.0 * 0.75 - p.1 * 0.45) / 370.).clamp(0., 1.);
                let paint =
                    ((((self.color[i] >> 8) & 255) as f32 / 255. - 0.52) * 2.5).clamp(0., 1.);
                let mut shade = ((110. - p.2) * 0.27 + (180. - p.1) * 0.032).clamp(0., 60.)
                    + 16. * broad * paint;
                // Match exterior fill in scene.hlsl without lifting contact shadows.
                if matches!(part, Part::Case | Part::Display) {
                    shade *= 1. - 0.55 * paint;
                }
                if solo {
                    shade *= 0.20;
                    self.color[i] = mix(self.color[i], 0xffffff, (paint * 54.) as u32);
                } else if assembled > 0. && part != Part::Display {
                    let inside = ((105. - p.2) / 87.).clamp(0., 1.)
                        * ((146. - p.0.abs()) / 22.).clamp(0., 1.)
                        * ((235. - (p.1 - 30.).abs()) / 49.).clamp(0., 1.);
                    shade += assembled * (inside * 65. + if part == Part::Case { 3. } else { 10. });
                }
                sum += shade as u32;
                if sum > 0 {
                    self.color[i] = mix(self.color[i], 0x0f2331, sum.min(220));
                }
                if part == focus
                    && [i - ss, i + ss, i - ss * self.w, i + ss * self.w]
                        .iter()
                        .any(|&j| self.id[j] != part)
                {
                    self.color[i] = mix(self.color[i], 0x00a78e, (256. * proj.emphasis) as u32);
                }
            }
        }
    }
}

// Intersect a pixel ray with the horizontal plane underneath the feet.
fn floor_contact(proj: &Projection, x: f32, y: f32) -> f32 {
    let q =
        proj.right * ((x - proj.width) / proj.scale) + proj.up * ((proj.height - y) / proj.scale);
    let ray = proj.eye - q * (proj.perspective / DIST);
    if ray.1 <= 0.001 {
        return 0.;
    }
    let V(u, _, v) = q - ray * ((q.1 + 243.) / ray.1);
    let (u, v) = (u.abs(), v.abs());
    let broad = (u - 106.).max(0.).powi(2) + (v - 72.).max(0.).powi(2);
    let pad = ((u - 128.5).abs() - 15.5).max(0.).powi(2) + ((v - 96.5).abs() - 12.).max(0.).powi(2);
    0.38 * (1. - broad / (118. * 118.)).max(0.).powi(2)
        + 0.50 * (1. - pad / (16. * 16.)).max(0.).powi(2)
}

#[test]
fn contact_shadow_tracks_feet_and_excludes_the_floor_outside_the_case() {
    for yaw in [0., 0.44, -0.62, 1.3, 2.7] {
        let camera = Camera {
            yaw,
            pitch: 0.32,
            zoom: 1.4,
            offset: (34., -20.),
            ..Default::default()
        };
        let p = Projection::new(camera, 1200, 790);
        let contact = |x, z| {
            let V(u, v, _) = p.point(V(x, -243., z));
            floor_contact(&p, u, v)
        };
        for x in [-128.5, 128.5] {
            for z in [-96.5, 96.5] {
                assert!(contact(x, z) > 0.7);
            }
        }
        assert_eq!(contact(340., 0.), 0.);
        assert!(contact(0., 0.) < 0.4);
    }
}

// A radial studio wash, faint registration grid and a projected floor.
fn background(x: f32, y: f32, camera: Camera, proj: &Projection, pixel: (usize, usize)) -> u32 {
    let dx = x - WIDTH as f32 * 0.5 - camera.offset.0;
    let dy = y - HEIGHT as f32 * super::CENTER_Y - camera.offset.1;
    let t = (1. - (dx / 481.).powi(2) - (dy / 412.).powi(2)).max(0.);
    let mut c = mix(0xffffff, 0xe0eef0, (t * 220.) as u32);
    if y < 460. {
        let dot = ((x + 16.) % 32. - 16.).abs().max((y % 32. - 16.).abs());
        if dot < 0.94 {
            c = mix(c, 0x7aaba9, 35);
        }
    } else {
        let d = (y - 460.) / (HEIGHT as f32 - 460.);
        let dist = |a: f32| (a - a.round()).abs();
        let line = dist(dx / (22. + 70. * d)).min(dist(38. / (1. + 2.8 * d)) * 0.5);
        if line < 0.029 {
            c = mix(
                c,
                0x82ada9,
                ((0.029 - line) * 840. * d * (1. - d) * 3.) as u32,
            );
        }
    }
    let floor = camera
        .lens
        .map_or(if camera.angle == Angle::Top { 0. } else { 1. }, |l| {
            l.floor
        });
    if floor > 0. && proj.eye.1 > 0. && (dy > 0. || proj.eye.1 > 0.65) {
        let fade = floor
            * (1. - 3. * proj.spread.max(proj.isolation())).max(0.)
            * (proj.eye.1 * 12.).min(1.);
        let shadow = floor_contact(proj, pixel.0 as f32, pixel.1 as f32);
        c = mix(c, 0x20323e, (shadow * fade * 256.) as u32);
    }
    c
}

// Record seven-segment coordinates on the actual visible display surface.
// Covered pixels have another part or a different depth and never light up.
fn spot(p: V, pixel: usize, base: u32) -> Option<Spot> {
    if (p.2 - 111.8).abs() > 0.18 || (p.1 + 200.).abs() > 7. {
        return None;
    }
    let y = p.1 + 200.;
    for (column, x) in [-60., -18., 23., 68.].into_iter().enumerate() {
        let left = x - p.0;
        if !(0.0..35.).contains(&left) {
            continue;
        }
        let digit = (left / 8.75) as usize;
        let u = left % 8.75 - 4.375;
        let h = (y.abs() - 5.55).abs().min(y.abs()).max(u.abs() - 2.7);
        let v = (u.abs() - 2.75).abs().max((y.abs() - 2.8).abs() - 2.2);
        let bit = if h < v {
            if y > 2.8 {
                0
            } else if y < -2.8 {
                3
            } else {
                6
            }
        } else if u < 0. {
            if y > 0. { 1 } else { 2 }
        } else if y > 0. {
            5
        } else {
            4
        };
        let coverage = ((1.25 - h.min(v)) * 270.).clamp(0., 256.) as u32;
        if coverage > 0 {
            return Some(Spot {
                pixel,
                base,
                column,
                digit,
                bit: 1 << bit,
                coverage,
            });
        }
    }
    None
}

fn software_samples(width: usize, height: usize, quick: bool) -> usize {
    if quick || width * height > 1_350_000 {
        1
    } else {
        2
    }
}

// A small cross filter for native-resolution software frames. Read from the
// raster buffer while resolving into Image, without another full-sized copy.
fn soften_edge(pixels: &[u32], i: usize, stride: usize) -> u32 {
    let center = pixels[i];
    let neighbours = [
        pixels[i - 1],
        pixels[i + 1],
        pixels[i - stride],
        pixels[i + stride],
    ];
    // Mix 3/4 centre and 1/16 of each neighbour. Separate the packed
    // channels during addition to prevent carries from bleeding into green.
    let channel = |mask: u32| {
        let sum = neighbours
            .into_iter()
            .fold(12 * (center & mask), |a, c| a + (c & mask));
        ((sum + (0x080808 & mask)) >> 4) & mask
    };
    channel(0xff00ff) | channel(0x00ff00)
}

#[test]
fn native_edge_filter_preserves_solid_colours_and_channel_boundaries() {
    for color in [0, 0xffffff, 0x9f205c] {
        assert_eq!(soften_edge(&[color; 9], 4, 3), color);
    }
    let mut pixels = [0x00ff00; 9];
    pixels[4] = 0xff00ff;
    assert_eq!(soften_edge(&pixels, 4, 3), 0xbf40bf);
}

// In the CPU fallback a stationary camera may have live rotors for hours.
// Cache the opaque depth/color/ID buffers without blades. Reapply blades,
// contact shadows and glass in that order so no previous angle leaves trails.
#[derive(Default)]
pub(super) struct Software {
    layer: Option<Layer>,
}

struct Layer {
    key: super::RenderKey,
    base: Buffer,
    blades: Vec<Face>,
    glass: Vec<([V; 3], u32, u32)>,
}

impl Layer {
    fn bake(scene: &Mesh, proj: &Projection, key: super::RenderKey, ss: usize) -> Self {
        let (w, h) = (key.width * ss, key.height * ss);
        let mut base = Buffer::new(w, h);
        let mut glass = vec![];
        let mut blades = vec![];
        for face in &scene.faces {
            if proj.hidden(face.part) {
                continue;
            }
            if face.rotor.is_some() {
                blades.push(*face);
                continue;
            }
            let delta = proj.offset(face.part);
            let tri = face.vertices.map(|v| proj.point(v + delta));
            let alpha = face.color >> 24;
            if alpha == 0 || alpha == 255 {
                let colors = if face.has_smooth_normals() {
                    let normals = scene.normals(face);
                    std::array::from_fn(|i| {
                        let mut vertex = *face;
                        vertex.normal = normals[i];
                        vertex.vertices[0] = face.vertices[i];
                        proj.light(&vertex, key.selected, key.frame.tints)
                    })
                } else {
                    [proj.light(face, key.selected, key.frame.tints); 3]
                };
                base.triangle(tri, face.part, colors, 0);
            } else {
                let rgb = proj.light(face, key.selected, key.frame.tints);
                glass.push((tri, rgb, proj.opacity(face.color, face.finish())));
            }
        }
        let sx = WIDTH as f32 / w as f32;
        let sy = HEIGHT as f32 / h as f32;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if base.id[i] == Part::Empty {
                    base.color[i] =
                        background(x as f32 * sx, y as f32 * sy, key.camera, proj, (x, y));
                }
            }
        }
        glass.sort_unstable_by(|a, b| {
            let depth = |t: [V; 3]| t[0].2 + t[1].2 + t[2].2;
            depth(a.0).total_cmp(&depth(b.0))
        });
        Self {
            key,
            base,
            blades,
            glass,
        }
    }
}

impl Software {
    pub fn render(&mut self, scene: &Mesh, key: super::RenderKey) -> Image {
        let super::RenderKey {
            camera: cam,
            selected: focus,
            width,
            height,
            quick,
            spinning,
            frame,
            ..
        } = key;
        // Keep full shading at native resolution during continuous motion.
        // Restore supersampling once there are no animated inputs.
        let reuse = spinning && !quick;
        let ss = software_samples(width, height, quick || reuse);
        let (w, h) = (width * ss, height * ss);
        let proj = Projection::new(cam, w, h);
        let mut fixed = key;
        fixed.frame.phases.fill(0.);
        let (mut fb, blades, glass);
        let layer;
        if reuse {
            if self.layer.as_ref().is_none_or(|l| l.key != fixed) {
                self.layer = Some(Layer::bake(scene, &proj, fixed, ss));
            }
            let cached = self.layer.as_ref().unwrap();
            fb = cached.base.clone();
            blades = &cached.blades;
            glass = &cached.glass;
        } else {
            self.layer = None;
            layer = Layer::bake(scene, &proj, fixed, ss);
            fb = layer.base;
            blades = &layer.blades;
            glass = &layer.glass;
        }
        let spins = frame.spins(&scene.rotors);
        for face in blades {
            let spin = spins[face.rotor.unwrap() as usize];
            let delta = proj.offset(face.part);
            let vertices = face.vertices.map(|p| spin.point(p));
            let tri = vertices.map(|v| proj.point(v + delta));
            let normals = scene.normals(face);
            let rgb = std::array::from_fn(|i| {
                let mut rotated = *face;
                rotated.vertices[0] = vertices[i];
                rotated.normal = spin.vector(normals[i]);
                proj.light(&rotated, focus, frame.tints)
            });
            fb.triangle(tri, face.part, rgb, 0);
        }
        fb.shade(ss, focus, &proj, quick, scene.rotors.len() == 1);
        for &(tri, rgb, alpha) in glass {
            fb.triangle(tri, Part::Case, [rgb; 3], alpha);
        }
        if proj.fading_cooler() {
            // Fade the entire depth-tested assembly as a single layer.
            // Blending each fin separately would make the stack opaque.
            let under = Projection {
                cooler_opacity: 0.,
                ..proj
            };
            let mut pcb = Layer::bake(scene, &under, fixed, ss).base;
            pcb.shade(ss, focus, &under, quick, false);
            let alpha = (proj.cooler_opacity * 256.).round() as u32;
            for (i, part) in fb.id.iter_mut().enumerate() {
                if *part == Part::Gpu {
                    fb.color[i] = mix(pcb.color[i], fb.color[i], alpha);
                    *part = pcb.id[i];
                }
            }
        }
        finish(Image::default(), key, scene.layout, ss, &proj, |x, y| {
            let i = y * ss * w + x * ss;
            // Only soften a moving camera. The cached rotor layer must
            // never smear blade pixels into a different, stationary part.
            let c = if quick && x > 0 && y > 0 && x + 1 < w && y + 1 < h {
                soften_edge(&fb.color, i, w)
            } else if ss == 1 {
                fb.color[i]
            } else {
                let p = mix(fb.color[i], fb.color[i + 1], 128);
                let q = mix(fb.color[i + w], fb.color[i + w + 1], 128);
                mix(p, q, 128)
            };
            (c, fb.id[i], fb.depth[i])
        })
    }
}

#[cfg(test)]
fn render(
    scene: &Mesh,
    camera: Camera,
    selected: Part,
    width: usize,
    height: usize,
    quick: bool,
    frame: live::Frame,
) -> Image {
    Software::default().render(
        scene,
        super::RenderKey {
            quality: Default::default(),
            camera,
            selected,
            width,
            height,
            quick,
            spinning: false,
            airflow: false,
            frame,
        },
    )
}

// Resolve the software frame and build only the small dynamic overlays.
fn finish(
    reuse: Image,
    key: super::RenderKey,
    layout: ch270::model::FanLayout,
    ss: usize,
    proj: &Projection,
    sample: impl Fn(usize, usize) -> (u32, Part, f32),
) -> Image {
    let mut out = prepare(reuse, key, layout);
    out.depth_sample = 0.5 / ss as f32;
    for y in 0..key.height {
        let mut display = false;
        for x in 0..key.width {
            let (c, part, depth) = sample(x, y);
            let index = y * key.width + x;
            out.pixels[index] = c;
            out.ids[index] = part;
            if key.airflow {
                out.scene_depth[index] = depth;
            }
            out.visible |= 1u16 << (part as u8);
            display |= part == Part::Display;
        }
        if display {
            out.display_row(
                y,
                proj,
                ss,
                key.quick,
                |x, y| sample(x, y).1,
                |x, _, _| sample(x, y).2,
            );
        }
    }
    annotate(out, proj, ss)
}

fn prepare(mut reuse: Image, key: super::RenderKey, layout: ch270::model::FanLayout) -> Image {
    let super::RenderKey {
        width,
        height,
        camera: cam,
        ..
    } = key;
    // Dimensions are unchanged for almost every frame of a camera move.
    reuse.pixels.resize(width * height, 0);
    reuse.ids.resize(width * height, Part::Empty);
    if key.airflow {
        reuse.scene_depth.resize(width * height, 0.);
    } else {
        reuse.scene_depth = Vec::new();
    }
    reuse.spots.clear();
    reuse.base_edge.clear();
    Image {
        angle: cam.angle,
        fan_map: fan_pick::FanMap::new(layout, cam),
        labels: cam.angle.labels(layout),
        width,
        height,
        pixels: reuse.pixels,
        ids: reuse.ids,
        scene_depth: reuse.scene_depth,
        spots: reuse.spots,
        base_edge: reuse.base_edge,
        ..Default::default()
    }
}

// Reserve the full caption even before a disk is bound. Motion, new names
// and fresh sensor values must not move a visible marker or its hit area.
fn board_tag_extent(name: &str, x: i32) -> (i32, i32, i32) {
    if super::slot_index(name).is_some() {
        let (left, _) = Image::slot_caption(x, 0);
        ((x - 25).min(left), (x + 25).max(left + 76), 20)
    } else {
        (x - 20, x + 20, 11)
    }
}

// Shared by the software rasterizer and the packed GPU readback. Labels
// and all click targets are determined from the same depth-tested IDs.
fn annotate(mut out: Image, proj: &Projection, ss: usize) -> Image {
    let sx = WIDTH as f32 / (out.width * ss) as f32;
    let sy = HEIGHT as f32 / (out.height * ss) as f32;
    out.locate_labels(proj, ss);
    // Use the exact projection and ID buffer behind the visible surface.
    // Do not draw through the PCB or allow foreshortened labels to overlap.
    if proj.clearance == 1. && proj.eye.2.abs() > 0.48 {
        let mut tag = |part, point, text: &'static str| {
            let v = proj.point(point + proj.offset(part));
            let (x, y) = ((v.0 * sx).round() as i32, (v.1 * sy).round() as i32);
            let (left, right, half) = board_tag_extent(text, x);
            if (38..548).contains(&x)
                && (112 - super::TOP + half..HEIGHT - half).contains(&y)
                && out.pick(x, y, false) == part
                && out.board_tags.iter().all(|&(name, u, v)| {
                    let (l, r, h) = board_tag_extent(name, u);
                    left >= r + 3 || l >= right + 3 || (v - y).abs() >= h + half + 2
                })
            {
                out.board_tags.push((text, x, y));
            }
        };
        if proj.eye.2 > 0. {
            tag(Part::Board, board::CHIPSET + V(0., 5., 11.5), "B850");
            tag(Part::Board, board::IO + V(19., 25., 35.), "← I/O");
            for (p, name) in board::FRONT_M2.into_iter().zip(["M2_1", "M2_2", "M2_3"]) {
                tag(Part::Storage, p, name);
            }
        } else {
            tag(Part::Storage, board::REAR_M2, "M2_4");
        }
    }
    let pin = |image: &Image, p: V, part: Part| {
        let v = proj.point(p + proj.offset(part));
        let (x, y) = ((v.0 * sx).round() as i32, (v.1 * sy).round() as i32);
        ((18..562).contains(&x)
            && (60..HEIGHT - 48).contains(&y)
            && image.pick(x, y, false) == part.selection())
        .then_some((x, y))
    };
    if proj.pcb == 1. && proj.eye.0 > 0.3 {
        out.pcb_pins = graphics::landmarks().map(|p| pin(&out, p, Part::GpuPcb));
    }
    if proj.card == 1. && proj.eye.0 > 0.3 {
        out.gpu_pins = graphics::cooler_landmarks()
            .map(|p| pin(&out, p, Part::Gpu).filter(|&(x, y)| out.surface(x, y) == Part::Gpu));
    }
    if proj.package == 1. && proj.eye.2 > 0.3 {
        if proj.lid_lift == 1. {
            out.cpu_pins = processor::contacts().map(|p| pin(&out, p, Part::CpuPackage));
        } else if proj.lid_lift == 0. {
            out.cpu_pins[0] = pin(&out, processor::CENTER + V(-10., -10., 3.6), Part::CpuLid);
        }
    }
    if proj.clearance == 1. && proj.eye.2 > 0.48 {
        let mut pins = [None; 4];
        for (i, (part, p)) in board::thermal_contacts().into_iter().enumerate() {
            if let Some((x, y)) = pin(&out, p, part)
                && (65..525).contains(&x)
                && y + super::TOP >= 139
                && pins
                    .iter()
                    .flatten()
                    .all(|&(u, v): &(i32, i32)| (u - x).abs() > 104 || (v - y).abs() > 53)
                && out.board_tags.iter().all(|&(name, u, v)| {
                    let (left, right, half) = board_tag_extent(name, u);
                    name == "B850"
                        || x + 53 <= left
                        || x - 53 >= right
                        || (v - y).abs() >= half + 28
                })
            {
                pins[i] = Some((x, y));
            }
        }
        out.board_pins = pins;
    }
    out
}

#[test]
fn horizontal_card_keeps_the_case_hidden_through_disassembly() {
    let mut view = super::View::default();
    view.inspect(Part::Gpu, 0, 0);
    let card = view.camera;
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let front = Projection::new(card, w, h);
    assert!(front.eye.0 > 0.98);
    let center = graphics::ASSEMBLY + front.offset(Part::Gpu);
    for x in [-25., 25.] {
        for y in [-150.25, 150.25] {
            for z in [-60., 60.] {
                let p = front.point(center + V(x, y, z));
                assert!(
                    (10.0..574.).contains(&p.0) && (150.0..480.).contains(&p.1),
                    "{p:?}"
                );
            }
        }
    }
    let mut opacity = 1.;
    for frame in 0..=40 {
        let t = frame as f32 / 40.;
        let proj = Projection::new(
            Camera {
                card: 1. - t,
                pcb: t,
                ..card
            },
            w,
            h,
        );
        assert!(proj.hidden(Part::Side) && proj.hidden(Part::Fan));
        assert!(!proj.hidden(Part::GpuPcb));
        assert_eq!(proj.hidden(Part::Gpu), proj.cooler_opacity == 0.);
        assert!(proj.cooler_opacity <= opacity);
        opacity = proj.cooler_opacity;
        let separation = proj.offset(Part::Gpu) - proj.offset(Part::GpuPcb);
        assert!((separation.0 - 95. * t).abs() < 1e-4);
        assert!((separation.2 + 244. * t * t).abs() < 1e-4);
    }
    assert_eq!(opacity, 0.);
}

#[test]
fn moving_cooler_blends_as_a_group_over_the_bare_board() {
    let mut view = super::View::default();
    view.inspect(Part::Gpu, 0, 0);
    let cam = Camera {
        card: 0.5,
        pcb: 0.5,
        ..view.camera
    };
    let mesh = ch270::chassis::case();
    let (w, h) = (480, 316);
    let frame = live::Frame::default();
    let image = render(&mesh, cam, Part::Gpu, w, h, true, frame);
    assert!(image.ids.contains(&Part::GpuPcb));
    assert!(!image.ids.contains(&Part::Gpu));
    assert!(
        image
            .ids
            .iter()
            .all(|id| matches!(id, Part::Empty | Part::GpuPcb))
    );
    assert_eq!(image.gpu_pins, [None; 4]);
    assert_eq!(image.pcb_pins, [None; 4]);
    // Blended fins must remain visible in front of the empty background.
    assert!(
        image
            .pixels
            .iter()
            .zip(&image.ids)
            .any(|(&c, &id)| { id == Part::Empty && (c & 255) < 190 })
    );
}

#[test]
fn direct_board_cpu_flights_keep_the_case_out_of_the_way() {
    use super::View;
    for (from, to) in [(Part::Board, Part::Cpu), (Part::Cpu, Part::Board)] {
        let mut v = View::default();
        v.inspect(from, 0, 0);
        v.enable_motion(true);
        v.inspect(to, 0, 0);
        let start = std::time::Instant::now();
        for ms in (0..=560).step_by(10) {
            v.advance(start + std::time::Duration::from_millis(ms));
            let pose = v.flight.as_ref().map_or(v.camera, |f| f.frame().0);
            let proj = Projection::new(pose, WIDTH as usize, HEIGHT as usize);
            assert!(!proj.hidden(Part::CpuPackage));
            for p in [Part::Case, Part::Side, Part::Cpu, Part::Fan, Part::GpuPcb] {
                assert!(proj.hidden(p), "{p:?} reappeared after {ms} ms");
            }
        }
    }
}

#[test]
fn memory_entry_turns_the_installed_board_upright_in_frame() {
    for angle in [Angle::Orbit, Angle::Top, Angle::Left] {
        let mut view = super::View::default();
        view.align(angle);
        view.enable_motion(true);
        view.inspect(Part::Memory, 0, 0);
        let start = std::time::Instant::now();
        for ms in (0..=380).step_by(10) {
            view.advance(start + std::time::Duration::from_millis(ms));
            let camera = view.flight.as_ref().map_or(view.camera, |f| f.frame().0);
            let projection = Projection::new(camera, WIDTH as usize, HEIGHT as usize);
            let right = view
                .inspector_pose()
                .map_or(WIDTH, |(_, shift)| 579 + shift);
            for x in [-122., 122.] {
                for y in [-122., 122.] {
                    let corner = board::CENTER + V(x, y, 0.);
                    let V(u, v, _) = projection.point(corner + projection.offset(Part::Board));
                    assert!(
                        (0.0..right as f32).contains(&u) && (0.0..HEIGHT as f32).contains(&v),
                        "{angle:?} clipped at {ms} ms ({u}, {v})"
                    );
                }
            }
        }
    }
}

#[test]
fn flipping_the_board_keeps_every_corner_out_of_the_inspector_and_toolbar() {
    use super::View;
    let mut v = View::default();
    let mesh = super::mesh::case();
    let points: Vec<_> = mesh
        .faces
        .iter()
        .filter(|f| matches!(f.part, Part::Board | Part::Storage | Part::Memory))
        .flat_map(|f| f.vertices)
        .collect();
    for part in [Part::Board, Part::Memory, Part::Storage] {
        v.enable_motion(false);
        v.inspect(part, 0, 0);
        v.enable_motion(true);
        v.flip_board();
        let start = std::time::Instant::now();
        for ms in (0..=540).step_by(30) {
            v.advance(start + std::time::Duration::from_millis(ms));
            let pose = v.flight.as_ref().map_or(v.camera, |f| f.frame().0);
            let proj = Projection::new(pose, WIDTH as usize, HEIGHT as usize);
            // Down the upright PCB is +X in the original case, including
            // when the rear is visible. Its expansion slots stay below CPU.
            assert!(proj.up.0 < -0.95);
            for &p in &points {
                let V(x, y, _) = proj.point(p + proj.offset(Part::Board));
                assert!(
                    (0.0..579.).contains(&x) && (45.0..HEIGHT as f32).contains(&y),
                    "{part:?} flip clipped at {ms} ms ({x}, {y})"
                );
            }
        }
        v.dismiss();
    }
}

#[test]
fn perspective_transition_preserves_depth_and_fits_the_enclosure() {
    use super::motion::Lens;
    for step in 0..=20 {
        let t = step as f32 / 20.;
        let cam = Camera {
            yaw: 0.44 * (1. - t),
            pitch: 0.25 + (std::f32::consts::FRAC_PI_2 - 0.25) * t,
            lens: Some(Lens {
                scale: 1. + 0.67 * t,
                perspective: 1. - t,
                spread: 0.,
                floor: 1. - t,
            }),
            ..Default::default()
        };
        let proj = Projection::new(cam, WIDTH as usize, HEIGHT as usize);
        for x in [-148., 148.] {
            for y in [-243., 243.] {
                for z in [-113., 113.] {
                    let p = V(x, y, z);
                    let V(u, v, d) = proj.point(p);
                    assert!((0.0..WIDTH as f32).contains(&u) && (0.0..HEIGHT as f32).contains(&v));
                    let delta = proj.world(u, v, d) - p;
                    assert!(delta.dot(delta) < 1e-5);
                }
            }
        }
    }
}
