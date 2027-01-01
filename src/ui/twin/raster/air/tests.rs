use super::*;
use crate::ui::twin::{Angle, Camera, HEIGHT, View, WIDTH};
use ch270::{chassis::BOTTOM_FAN, model::SideSize};

fn axis(port: &Port) -> V {
    port.plane[0].cross(port.plane[1])
}

fn near(actual: V, expected: V) {
    let d = actual - expected;
    assert!(d.dot(d) < 1e-6, "{actual:?} vs {expected:?}");
}

#[test]
fn cooler_and_gpu_mist_stop_at_the_physical_openings() {
    let p = Projection::new(Camera::default(), 480, 316);
    let port = |vent, isolated| Port::mounted(vent, FanLayout::default(), &p, isolated);
    let cold = port(Vent::CoolerIn, false).unwrap();
    let hot = port(Vent::CoolerOut, false).unwrap();
    assert!(cold.intake && !hot.intake);
    assert_eq!(Vent::CoolerIn.drive(), Vent::CoolerOut.drive());
    near(axis(&cold), Y);
    near(axis(&hot), Y);
    near(cold.center + Y * cold.half, CPU_FAN - Y * 12.);
    let bottom_half = f32::from(FanLayout::default().thickness(FanSlot::Bottom)) * 0.5;
    assert!(cold.center.1 - cold.half > BOTTOM_FAN.1 + bottom_half);
    near(hot.center - Y * hot.half, V(-26., -16.5, 15.875));

    // F4 replaces the entire tower with one rotor at the origin.
    let single = port(Vent::CoolerIn, true).unwrap();
    near(axis(&single), Z * -1.);
    near(single.center - Z * single.half, Z * 12.);
    assert!(port(Vent::CoolerOut, true).is_none());
    assert!(port(Vent::Graphics(0), true).is_none());
    for (i, hub) in graphics::FAN_CENTERS.into_iter().enumerate() {
        let cold = port(Vent::Graphics(i), false).unwrap();
        assert!(cold.intake && cold.radius < 45.);
        near(axis(&cold), X * -1.);
        near(cold.center - X * cold.half, hub + X * 8.9);
        assert!(cold.center.0 + cold.half < 146., "outside the side panel");
    }
    assert!(port(Vent::Graphics(graphics::FAN_CENTERS.len()), false).is_none());
}

#[test]
fn case_ports_keep_the_mount_axis_when_the_blades_or_frame_reverse() {
    let p = Projection::new(Camera::default(), 480, 316);
    let mut layout = FanLayout::default();
    layout.positions[FanSlot::SideMiddle as usize].installed = true;
    for slot in FanSlot::ORDER {
        let inward = match slot {
            FanSlot::TopLeft | FanSlot::TopRight => Y * -1.,
            FanSlot::Bottom => Y,
            _ => X,
        };
        for (reverse, flipped) in [(false, false), (true, false), (false, true), (true, true)] {
            layout.positions[slot as usize].reverse_blade = reverse;
            layout.positions[slot as usize].flipped = flipped;
            let port = Port::mounted(Vent::Case(slot), layout, &p, false).unwrap();
            near(port.center, fan_center(layout, slot));
            near(axis(&port), inward);
            assert_eq!(port.intake, reverse != flipped);
        }
    }
    layout.side = SideSize::Mm140;
    assert!(Port::mounted(Vent::Case(FanSlot::SideMiddle), layout, &p, false).is_none());
    layout.positions[FanSlot::Bottom as usize].installed = false;
    assert!(Port::mounted(Vent::Case(FanSlot::Bottom), layout, &p, true).is_none());
}

#[test]
fn case_mist_reach_is_measured_from_each_installed_face() {
    let p = Projection::new(Camera::default(), 480, 316);
    for (size, slot, half, radius) in [
        (SideSize::Mm120, FanSlot::SideUpper, 15., 57.),
        (SideSize::Mm140, FanSlot::SideUpper, 12.5, 66.5),
        (SideSize::Mm140, FanSlot::TopLeft, 15., 57.),
        (SideSize::Mm120, FanSlot::Bottom, 15., 57.),
    ] {
        let layout = FanLayout {
            side: size,
            ..Default::default()
        };
        for (isolated, scale) in [(false, 1.34), (true, 1.23)] {
            let port = Port::mounted(Vent::Case(slot), layout, &p, isolated).unwrap();
            let center = if isolated {
                V::default()
            } else {
                fan_center(layout, slot)
            };
            near(port.center, center);
            let expected_reach = radius * scale - 12.5;
            assert!((port.half - half - expected_reach).abs() < 1e-4);
        }
    }
}

#[test]
fn visibility_clips_the_ray_at_the_sampled_surface_in_both_lenses() {
    for angle in [Angle::Top, Angle::Orbit] {
        for sample in [0.5, 0.25] {
            let mut p = Projection::new(
                Camera {
                    angle,
                    ..Camera::default()
                },
                480,
                316,
            );
            // An off-axis sphere gives an exact 64 mm chord through its centre
            // regardless of lens or orientation. Align that ray to a pixel.
            let center = V(-41., -66., 213.);
            let V(x, y, _) = p.point(center);
            p.width += 153. + sample - x;
            p.height += 181. + sample - y;
            let port = Port {
                center,
                plane: [X, Y],
                radius: 32.,
                half: 32.,
                intake: true,
            };
            let volume = Volume::new(port, FanFlow::default(), &p, sample);
            let (x0, y0, x1, y1) = volume.bounds;
            assert!((x0..x1).contains(&153) && (y0..y1).contains(&181));
            assert!(volume.visibility(x1, 181, 0.).is_none());
            assert_eq!(volume.visibility(153, 181, 0.).unwrap().1, 1.);
            let eye = (p.eye * DIST - center * p.perspective).unit();
            let visible = |mm| volume.visibility(153, 181, p.point(center + eye * mm).2);
            assert!(visible(33.).is_none());
            for (mm, expected) in [(16., 0.25), (0., 0.5), (-16., 0.75), (-33., 1.)] {
                let (distance, fraction) = visible(mm).unwrap();
                assert!(distance < 1e-6);
                assert!(
                    (fraction - expected).abs() < 1e-4,
                    "{angle:?} {sample} {mm}"
                );
            }
        }
    }
}

#[test]
fn software_card_exposes_three_intakes_but_occludes_them_behind_the_backplate() {
    let mut view = View::default();
    view.inspect(Part::Gpu, 0, 0);
    let (w, h) = (360, 237);
    view.draw(w, h, None, None, |image| {
        assert_eq!(image.scene_depth.len(), w * h);
        for i in 0..3 {
            let volume = image.volume(Vent::Graphics(i), false).unwrap();
            let (cx, cy) = volume.flow.center;
            let x = (cx * w as f32 / WIDTH as f32) as usize;
            let y = (cy * h as f32 / HEIGHT as f32) as usize;
            let index = y * w + x;
            assert_eq!(image.ids[index], Part::Gpu);
            let (_, fraction) = volume.visibility(x, y, image.scene_depth[index]).unwrap();
            assert!(fraction > 0.95, "intake {i} visible fraction {fraction}");
        }
    });
    view.camera.yaw = -std::f32::consts::FRAC_PI_2;
    view.camera.pitch = 0.;
    view.draw(w, h, None, None, |image| {
        // The upper end of the actual card has an open grille. Test opaque
        // pixels only, and require the two solid backplate areas to be hit.
        for i in 0..3 {
            let volume = image.volume(Vent::Graphics(i), false).unwrap();
            let (x0, y0, x1, y1) = volume.bounds;
            let mut blocked = 0;
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let idx = y * w + x;
                    if matches!(image.ids[idx], Part::Gpu | Part::GpuPcb)
                        && volume.visibility(x, y, 0.).is_some()
                    {
                        assert!(volume.visibility(x, y, image.scene_depth[idx]).is_none());
                        blocked += 1;
                    }
                }
            }
            if i != 0 {
                assert!(blocked > 100, "no solid backplate over fan {i}");
            }
        }
    });
    view.toggle_gpu();
    view.draw(w, h, None, None, |image| {
        assert!(image.scene_depth.is_empty());
        for i in 0..3 {
            assert!(image.volume(Vent::Graphics(i), false).is_none());
        }
    });
    // During disassembly a depth buffer may still be present. The PCB
    // transition itself must suppress the departing cooler's mist.
    let disassembling = Projection::new(
        Camera {
            pcb: 0.25,
            card: 0.75,
            ..view.camera
        },
        w,
        h,
    );
    assert!(Port::mounted(Vent::Graphics(0), view.layout, &disassembling, false).is_none());
}
