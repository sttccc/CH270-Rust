//! Small, antialiased flow marks on the presentation frame. Keep the model,
//! picking buffers and GPU scene cache independent of the UI pulse.
use super::*;
use twin::FanFlow;

struct Arrow {
    flow: FanFlow,
    intake: bool,
    selected: bool,
}

pub(super) struct Flows {
    marker: Option<(FanSlot, f32)>,
    arrows: [Option<Arrow>; FanSlot::ORDER.len()],
}

impl Flows {
    pub(super) fn new(app: &App, image: &twin::Image) -> Self {
        let marker = app.view.fan_marker(std::time::Instant::now());
        let layout = app.settings.dynamics.fans;
        let mut arrows = FanSlot::ORDER.map(|slot| {
            let selected = slot == app.fan_slot;
            if !(selected || app.all_flows) || !layout.installed(slot) {
                return None;
            }
            Some(Arrow {
                flow: image.fan_flow(slot)?,
                intake: layout.positions[slot as usize].intake(),
                selected,
            })
        });
        arrows.sort_unstable_by(|a, b| {
            let order = |arrow: &Option<Arrow>| arrow.as_ref().map(|a| (a.selected, a.flow.depth));
            order(a)
                .partial_cmp(&order(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Self { marker, arrows }
    }

    pub(super) fn draw(&self, image: &twin::Image, pixels: &mut [u32]) {
        if let Some((slot, strength)) = self.marker {
            image.highlight_fan(pixels, slot, strength);
        }
        for arrow in self.arrows.iter().flatten() {
            arrow.draw(pixels, image.width, image.height);
        }
    }

    pub(super) fn label(&self, canvas: &Canvas) {
        let Some(a) = self.arrows.iter().flatten().find(|a| a.selected) else {
            return;
        };
        let (cx, cy) = a.flow.center;
        // Keep the text away from neighbouring arrows, even when the case
        // is viewed edge-on. The selected row still carries the direction
        // if the viewport leaves no room for a label.
        let (cx, cy) = (cx.round() as i32, cy.round() as i32);
        if !(0..PANEL.left).contains(&cx) || !(0..twin::HEIGHT).contains(&cy) {
            return;
        }
        let Some((x, y)) = [
            (cx - 26, cy + 33),
            (cx - 26, cy - 57),
            (cx + 33, cy - 12),
            (cx - 85, cy - 12),
        ]
        .into_iter()
        .find(|&(x, y)| {
            x >= 4
                && x + 56 <= PANEL.left
                && y >= 3
                && y + 27 <= twin::HEIGHT
                && self.arrows.iter().flatten().all(|other| {
                    let (u, v) = other.flow.center;
                    (u - (x + 26) as f32).abs() >= 56. || (v - (y + 12) as f32).abs() >= 42.
                })
        }) else {
            return;
        };
        let (label, ink) = if a.intake {
            ("进风", TEAL)
        } else {
            ("排风", EXHAUST)
        };
        canvas.block(x - 1, y + twin::TOP - 1, 54, 26, 13, BACK);
        canvas.block(x, y + twin::TOP, 52, 24, 12, ink);
        canvas.text((x, y + twin::TOP, 52, 24), label, 13, true, BACK, DT_CENTER);
    }
}

impl Arrow {
    fn draw(&self, pixels: &mut [u32], w: usize, h: usize) {
        let (sx, sy) = (
            w as f32 / twin::WIDTH as f32,
            h as f32 / twin::HEIGHT as f32,
        );
        let (cx, cy) = (self.flow.center.0 * sx, self.flow.center.1 * sy);
        let scale =
            sx * (self.flow.radius / 57.).clamp(0.72, 1.12) * if self.selected { 1. } else { 0.84 };
        let r = 28. * scale + 2.;
        let x0 = (cx - r) as usize;
        let x1 = ((cx + r) as usize)
            .min((PANEL.left as f32 * sx) as usize)
            .min(w);
        let y0 = (cy - r) as usize;
        let y1 = ((cy + r) as usize).min(h);
        let ink = if self.intake { 0x008c78 } else { 0xe56a20 };
        let (u, v) = self.flow.direction;
        // When looking down the spindle the projected vector is unstable.
        // Use the conventional tip (dot) and tail (cross) seen end-on.
        let axial = self.flow.toward_eye.abs() > 0.989 || (u, v) == (0., 0.);
        for y in y0..y1 {
            let dy = (y as f32 + 0.5 - cy) / scale;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5 - cx) / scale;
                let d = if axial {
                    axial_distance(dx, dy, self.flow.toward_eye > 0.)
                } else {
                    arrow_distance(dx * u + dy * v, (dy * u - dx * v).abs())
                };
                let edge = (d - 2.6) * scale;
                if edge < 2. * scale + 0.5 {
                    let px = &mut pixels[y * w + x];
                    *px = if edge <= -0.5 {
                        ink
                    } else if edge < 0.5 {
                        mix(ink, BACK, edge + 0.5)
                    } else {
                        mix(*px, BACK, (2. * scale + 0.5 - edge).min(1.))
                    };
                }
            }
        }
    }
}

// Distances to the shaft, mirrored arrowhead and two dots along the tail.
fn arrow_distance(x: f32, y: f32) -> f32 {
    let t = ((20. - x + y) * 0.5).clamp(0., 11.);
    let head = (20. - x - t).powi(2) + (y - t).powi(2);
    let dx = (x - x.clamp(-6., 20.))
        .abs()
        .min((x + 13.).abs())
        .min((x + 20.).abs());
    head.min(dx * dx + y * y).sqrt()
}

fn axial_distance(x: f32, y: f32, toward: bool) -> f32 {
    let r = (x * x + y * y).sqrt();
    let inner = if toward {
        r - 2.
    } else {
        let t = ((x.abs() + y.abs()) * 0.5).min(5.);
        ((x.abs() - t).powi(2) + (y.abs() - t).powi(2)).sqrt()
    };
    inner.min((r - 16.).abs())
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let w = (t * 256.) as u32;
    let blend = |mask| (((a & mask) * (256 - w) + (b & mask) * w) >> 8) & mask;
    blend(0xff00ff) | blend(0x00ff00)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_follow_the_axis_and_clip_to_the_model() {
        let mut arrow = Arrow {
            flow: FanFlow {
                center: (100., 60.),
                direction: (1., 0.),
                toward_eye: 0.,
                radius: 57.,
                depth: 0.,
            },
            selected: true,
            intake: true,
        };
        let w = twin::WIDTH as usize;
        let h = twin::HEIGHT as usize;
        let mut pixels = vec![0; w * h];
        for direction in [1., -1.] {
            pixels.fill(0);
            arrow.flow.direction = (direction, 0.);
            arrow.draw(&mut pixels, w, h);
            let wing = |sign: f32| pixels[70 * w + (100. + sign * 10.) as usize];
            assert_ne!(wing(direction), 0);
            assert_eq!(wing(-direction), 0);
        }
        assert!(axial_distance(5., 5., true) > 2.6);
        assert!(axial_distance(5., 5., false) < 2.6);
        for center in [(-14., 0.), (PANEL.left as f32, h as f32), (1200., -120.)] {
            arrow.flow.center = center;
            arrow.draw(&mut pixels, w, h);
        }
        assert!(
            pixels
                .chunks_exact(w)
                .all(|row| row[PANEL.left as usize..].iter().all(|&p| p == 0))
        );
    }
}
