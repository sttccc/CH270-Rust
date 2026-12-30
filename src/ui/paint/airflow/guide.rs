//! Guides in chassis millimetres. The ends overlap softly in open space.
//! Each mount owns its own path so a missing fan cannot supply a plume
//! and a stopped fan never borrows a neighbour's animation clock.
use super::{FanLayout, FanSlot, V, fan_center};

const STEPS: usize = 12;
const SEGMENTS: usize = 5;

#[derive(Default, Copy, Clone)]
pub(super) struct Knot {
    pub position: V,
    pub across: V,
    pub depth: V,
    pub distance: f32,
}

pub(super) struct Guide {
    knots: [Knot; STEPS * SEGMENTS + 1],
    len: usize,
    pub outside: f32,
    pub inside: f32,
}

impl Guide {
    pub fn knots(&self) -> &[Knot] {
        &self.knots[..self.len]
    }

    fn bend(&mut self, b: V, c: V, d: V) {
        let a = self.knots[self.len - 1].position;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1. - t;
            let p = a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t);
            let tangent = ((b - a) * (u * u) + (c - b) * (2. * u * t) + (d - c) * (t * t)).unit();
            let across = V(-tangent.1, tangent.0, 0.).unit();
            let prev = self.knots[self.len - 1];
            let delta = p - prev.position;
            self.inside = prev.distance + delta.dot(delta).sqrt();
            self.knots[self.len] = Knot {
                position: p,
                across,
                depth: tangent.cross(across),
                distance: self.inside,
            };
            self.len += 1;
        }
    }

    pub fn new(layout: FanLayout, slot: FanSlot, detail: bool) -> Self {
        use FanSlot::*;
        let hub = fan_center(layout, slot);
        let V(_, y, z) = hub;
        let axis = match slot {
            TopLeft | TopRight => V(0., -1., 0.),
            Bottom => V(0., 1., 0.),
            _ => V(1., 0., 0.),
        };
        let outside = if detail {
            76.
        } else if slot.is_side() {
            151.
        } else {
            107.
        };
        let mut g = Self {
            knots: [Knot::default(); STEPS * SEGMENTS + 1],
            len: 1,
            outside,
            inside: 0.,
        };
        g.knots[0] = Knot {
            position: hub - axis * outside,
            across: V(-axis.1, axis.0, 0.),
            depth: V(0., 0., 1.),
            distance: -outside,
        };
        g.bend(
            hub - axis * (outside * 2. / 3.),
            hub - axis * (outside / 3.),
            hub,
        );
        if detail {
            g.bend(hub + axis * 25., hub + axis * 51., hub + axis * 76.);
            return g;
        }
        match slot {
            TopLeft => g.bend(V(-58., 178., 41.), V(-54., 150., 41.), V(-102., 118., 40.)),
            TopRight => g.bend(V(62., 169., 41.), V(48., 158., 86.), V(44., 67., 76.)),
            SideUpper => g.bend(V(-84., y, z), V(-58., 161., 41.), V(-58., 201., 41.)),
            SideMiddle => {
                g.bend(V(-99., 15., 41.), V(-111., 61., 27.), V(-58., 61., 27.));
                g.bend(V(-5., 61., 27.), V(12., 70., 46.), V(39., 158., 46.));
            }
            SideLower => {
                // Rise in the narrow channel to the left of the CPU tower.
                g.bend(
                    V(-107., y, z),
                    V(-104., y + 4., z + 4.),
                    V(-104., y + 29., z + 4.),
                );
                g.bend(
                    V(-104., y + 53., z + 4.),
                    V(-111., 10., z + 4.),
                    V(-78., 13., 42.),
                );
                g.bend(V(-16., 20., 42.), V(13., 17., 46.), V(24., 95., 46.));
                g.bend(V(28., 126., 46.), V(38., 141., 45.), V(40., 189., 41.));
            }
            Bottom => {
                // Turn below the cooler, then pass on the glass side of the GPU.
                g.bend(V(-19., -122., 8.), V(2., -130., 56.), V(24., -130., 69.));
                g.bend(V(46., -130., 82.), V(76., -113., 79.), V(76., -60., 77.));
                g.bend(V(76., 30., 74.), V(78., 110., 76.), V(81., 150., 75.));
                g.bend(V(82., 166., 74.), V(85., 172., 51.), V(85., 196., 45.));
            }
        }
        g
    }
}

// Convert world displacements back to the mount basis of FanFlow::point.
// Flipping the blades reverses the phase, never the guide itself.
pub(super) fn local(slot: FanSlot, V(x, y, z): V) -> V {
    match slot {
        FanSlot::TopLeft | FanSlot::TopRight => V(x, z, -y),
        FanSlot::Bottom => V(x, -z, y),
        _ => V(y, z, x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ch270::model::SideSize;

    #[test]
    fn paths_enter_the_mounted_aperture_and_advance_by_arc_length() {
        for side in [SideSize::Mm120, SideSize::Mm140] {
            let layout = FanLayout {
                side,
                ..Default::default()
            };
            for slot in FanSlot::ORDER.into_iter().filter(|&s| layout.fits(s)) {
                let hub = fan_center(layout, slot);
                for detail in [false, true] {
                    let guide = Guide::new(layout, slot, detail);
                    let knots = guide.knots();
                    let aperture = knots[STEPS];
                    assert!(aperture.distance.abs() < 0.001);
                    assert!((aperture.position - hub).dot(aperture.position - hub) < 0.001);
                    assert!(knots.windows(2).all(|p| p[0].distance < p[1].distance));
                    for k in knots {
                        let V(x, y, z) = local(slot, k.position - hub);
                        if k.distance <= 0.001 || detail {
                            assert!(x.abs() + y.abs() < 0.001);
                            assert!((z - k.distance).abs() < 0.001);
                        }
                        assert!(k.across.dot(k.depth).abs() < 0.001);
                        assert!((k.depth.dot(k.depth) - 1.).abs() < 0.001);
                    }
                }
            }
        }
    }
}
