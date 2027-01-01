use super::*;
use ch270::model::{CpuField, Metrics, Unit};

fn fixture() -> Snapshot {
    Snapshot {
        cpu: Some(Metrics {
            temp_c: 44.,
            watts: 36,
            usage: 2,
            mhz: 5321,
        }),
        gpu: Some(Metrics {
            temp_c: 50.,
            watts: 87,
            usage: 73,
            mhz: 2700,
        }),
        fans: [("CPU".into(), 1105), ("Pump".into(), 2100)].into(),
        ..Default::default()
    }
}

#[test]
fn suspended_view_drops_the_scene_but_keeps_pose_and_selection() {
    let mut v = View::new(false);
    v.selected = Part::Psu;
    v.align(Angle::Left);
    v.draw(480, 316, None, None, |_| {});
    assert!(v.cache.borrow().mesh.is_some());
    let before = v.cache.borrow().image.pixels.clone();
    v.down(470, 300, false);
    v.suspend();
    assert!(!v.dragging());
    assert!(v.cache.borrow().mesh.is_none());
    assert!(v.cache.borrow().last.is_none());
    assert!(v.cache.borrow().image.pixels.is_empty());
    assert_eq!(v.angle(), Angle::Left);
    assert_eq!(v.selected, Part::Psu);
    v.draw(480, 316, None, None, |img| assert_eq!(img.pixels, before));
    assert!(!v.using_gpu());
}

#[test]
fn unavailable_gpu_keeps_leds_and_picking_working_until_the_next_resume() {
    let mut v = View::new(true);
    v.cache.get_mut().gpu_failed = true;
    let mut lit = vec![];
    v.draw(480, 316, None, Some([44, 36, 2, 1105]), |img| {
        assert_eq!(img.pick(430, 605 - TOP, false), Part::Display);
        lit = img.pixels.clone();
    });
    v.draw(480, 316, None, None, |img| assert_ne!(img.pixels, lit));
    assert!(!v.using_gpu());
    assert!(v.cache.borrow().gpu_failed);
    v.suspend();
    assert!(!v.cache.borrow().gpu_failed);
}

#[test]
fn changing_temperature_and_fan_motion_do_not_retain_stale_pixels() {
    let mesh = mesh::case();
    let mut software = raster::Software::default();
    let mut key = RenderKey {
        quality: Quality::default(),
        camera: Camera {
            pitch: 0.7,
            ..Default::default()
        },
        width: 480,
        height: 316,
        quick: false,
        selected: Part::Empty,
        spinning: true,
        airflow: false,
        frame: live::Frame::default(),
    };
    let mut draw = |key| software.render(&mesh, key).pixels;
    let base = draw(key);
    key.frame.phases[mesh::Drive::Header(0).channel()] = 0.2;
    let spun = draw(key);
    assert_ne!(base, spun);
    assert_eq!(spun, raster::Software::default().render(&mesh, key).pixels);
    key.frame.phases[mesh::Drive::Header(0).channel()] = 0.;
    assert_eq!(base, draw(key));
    key.frame.tints[0] = Some(thermal_color(85.));
    let hot = draw(key);
    assert_ne!(base, hot);
    key.frame.tints[0] = None;
    assert_eq!(base, draw(key));
}

#[test]
fn one_tachometer_moves_only_its_own_visible_gpu_fan() {
    let mut view = View::default();
    view.inspect(Part::Gpu, 0, 0);
    let mesh = mesh::case();
    let mut renderer = raster::Software::default();
    let mut key = RenderKey {
        quality: Quality::default(),
        camera: view.camera,
        selected: view.selected,
        quick: false,
        spinning: true,
        airflow: false,
        width: 480,
        height: 316,
        frame: Default::default(),
    };
    let base = renderer.render(&mesh, key);
    let mut right_edge = key.width;
    for i in 0..3 {
        key.frame.phases.fill(0.);
        key.frame.phases[mesh::Drive::Gpu(i).channel()] = 0.26;
        let spun = renderer.render(&mesh, key);
        let columns: Vec<_> = base
            .pixels
            .iter()
            .zip(&spun.pixels)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(idx, _)| idx % key.width)
            .collect();
        assert!(
            columns.len() > 100,
            "GPU fan {} has no visible motion",
            i + 1
        );
        assert!(
            *columns.iter().max().unwrap() < right_edge,
            "GPU rotor masks overlap or are out of order"
        );
        right_edge = *columns.iter().min().unwrap();
    }
}

#[test]
fn each_temperature_changes_visible_geometry_on_its_inspection_page() {
    use mesh::Zone::*;
    let mesh = mesh::case();
    for (part, zone) in [
        (Part::Cpu, Cpu),
        (Part::Cpu, Ccd1),
        (Part::Cpu, Ccd2),
        (Part::Cpu, Iod),
        (Part::Board, Socket),
        (Part::Gpu, Gpu),
        (Part::Gpu, Vram),
        (Part::Board, Vrm),
        (Part::Board, Chipset),
        (Part::Storage, M2_1),
        (Part::Storage, M2_2),
        (Part::Storage, M2_3),
        (Part::Storage, M2_4),
        (Part::Memory, Memory),
    ] {
        let mut view = View::default();
        view.inspect(part, 0, 0);
        if part == Part::Gpu {
            view.toggle_gpu();
        }
        if zone == M2_4 {
            view.flip_board();
        }
        if zone == Cpu {
            view.toggle_lid();
        }
        let mut key = RenderKey {
            quality: Quality::default(),
            camera: view.camera,
            selected: part,
            quick: true,
            spinning: false,
            airflow: false,
            width: 480,
            height: 316,
            frame: Default::default(),
        };
        let mut renderer = raster::Software::default();
        let original = renderer.render(&mesh, key);
        key.frame.tints[zone as usize] = Some(thermal_color(89.));
        let hot = renderer.render(&mesh, key);
        let left = original
            .pixels
            .iter()
            .zip(hot.pixels)
            .enumerate()
            .filter(|(i, (a, b))| i % key.width < 292 && **a != *b)
            .count();
        assert!(
            left > 20,
            "{zone:?} was hidden behind another surface or the details pane"
        );
    }
}

#[test]
fn processor_contacts_track_the_visible_face_and_the_lid() {
    let mut v = View::default();
    v.align(Angle::Top);
    let original = v.camera;
    v.inspect(Part::Cpu, 0, 0);
    assert!(v.delidded());
    for (w, h) in [(480, 316), (960, 632), (1200, 790)] {
        v.draw(w, h, None, None, |img| {
            assert!(
                img.cpu_pins.iter().all(Option::is_some),
                "{:?}",
                img.cpu_pins
            );
            let [_, iod, first, second] = img.cpu_pins.map(Option::unwrap);
            assert!(first.0 < second.0 && first.1 > iod.1 && second.1 > iod.1);
            for (x, y) in [first, second, iod] {
                assert_eq!(img.pick(x, y, false), Part::Cpu);
            }
        });
    }
    v.toggle_lid();
    v.draw(960, 632, None, None, |img| {
        assert!(img.cpu_pins[0].is_some());
        assert_eq!(img.cpu_pins[1..], [None; 3]);
    });
    v.toggle_lid();
    v.zoom(120, 298, 315);
    assert!(v.camera.zoom > 8.42);
    v.down(300, 300, false);
    v.up(300, 650);
    v.draw(480, 316, None, None, |img| {
        assert_eq!(img.cpu_pins, [None; 4])
    });
    assert!(v.dismiss());
    assert_eq!(v.camera, original);
}

#[test]
fn inspecting_a_card_opens_the_fans_before_the_pcb_and_restores_both_cameras() {
    let mut v = View::default();
    v.toggle_explode();
    let original = v.camera;
    v.inspect(Part::Gpu, 0, 0);
    assert!(!v.pcb());
    assert_eq!(v.camera.card, 1.);
    v.down(302, 310, false);
    v.up(344, 290);
    let card = v.camera;
    v.toggle_gpu();
    assert!(v.pcb());
    for (w, h) in [(480, 316), (960, 632), (1200, 790)] {
        v.draw(w, h, None, None, |img| {
            for (x, y) in img.pcb_pins.map(Option::unwrap) {
                assert!((30..555).contains(&x));
                assert!((196..570).contains(&(y + TOP)));
                assert_eq!(img.pick(x, y, false), Part::Gpu);
            }
        });
    }
    let front = v.camera;
    v.down(300, 300, false);
    v.up(340, 300);
    assert_eq!(v.camera.yaw, front.yaw);
    assert!(v.camera.pitch < front.pitch);
    v.down(300, 300, false);
    v.up(300, 650);
    v.draw(480, 316, None, None, |img| {
        assert_eq!(img.pcb_pins, [None; 4])
    });
    v.toggle_gpu();
    assert!(!v.pcb());
    assert_eq!(v.selected, Part::Gpu);
    v.toggle_gpu();
    assert_eq!(v.camera, front);
    assert!(v.dismiss());
    assert_eq!(v.camera, card);
    assert!(v.dismiss());
    assert_eq!(v.camera, original);
}

#[test]
fn closing_pcb_skips_reassembly_but_escape_still_restores_the_custom_card() {
    let mut v = View::default();
    v.align(Angle::Left);
    let case = v.camera;
    v.inspect(Part::Gpu, 0, 0);
    v.zoom(120, 340, 290);
    let card = v.camera;
    v.toggle_gpu();
    assert!(v.dismiss());
    assert_eq!(v.camera, card);
    v.toggle_gpu();
    v.close_inspector();
    assert_eq!((v.camera, v.selected), (case, Part::Empty));
    assert!(v.gpu_overview.is_none() && v.overview.is_none());
    assert!(!v.dismiss());
}

#[test]
fn sheet_hardware_targets_match_visible_surfaces_at_both_scales() {
    let mut v = View::default();
    v.align(Angle::Top);
    let original = v.camera;
    v.inspect(Part::Gpu, 0, 0);
    v.toggle_gpu();
    let pcb = v.camera;
    for (w, h) in [(480, 316), (1200, 790)] {
        v.panel(true, 236);
        v.draw(w, h, Some(236), None, |_| {});
        assert_eq!(v.overlay_target(10, 12, None), None);
        let mut gpu = false;
        let mut cpu = false;
        let mut display = false;
        let mut fan = false;
        for y in (0..HEIGHT).step_by(4) {
            for x in (0..472).step_by(4) {
                match v.overlay_target(x, y, None) {
                    Some(Target::Part(Part::Gpu)) => gpu = true,
                    Some(Target::Part(Part::Cpu)) => cpu = true,
                    Some(Target::Part(Part::Display)) => display = true,
                    Some(Target::Fan(Drive::Gpu(_))) => panic!("GPU fan must stay on the card"),
                    Some(Target::Fan(_)) => fan = true,
                    _ => {}
                }
            }
        }
        assert!(
            cpu && gpu && display && fan,
            "{w}: {cpu} {gpu} {display} {fan}"
        );
        v.panel(false, 236);
        v.focus_target(Target::Part(Part::Gpu));
        assert_eq!(v.camera, pcb);
    }
    v.panel(true, 236);
    v.fan_editor(Some(FanSlot::TopLeft));
    assert_eq!(v.overlay_target(236, 330, None), None);
    v.fan_editor(None);
    v.panel(false, 236);
    v.focus_target(Target::Part(Part::Cpu));
    assert_eq!(v.selected, Part::Cpu);
    v.close_inspector();
    assert_eq!(v.camera, original);
}

#[test]
fn menu_links_follow_the_visible_labels_and_never_pick_through_details() {
    let mut v = View::default();
    let menu = Some(crate::ui::VIEW_MENU.bottom);
    v.draw(480, 316, None, None, |_| {});
    // The right labels move down as rows are added to the view menu.
    // Check the actual label bounds and hit its centre, not a stale screen Y.
    let gpu = v
        .cache
        .borrow()
        .image
        .placed_labels(menu)
        .find(|label| label.part == Part::Gpu)
        .unwrap();
    assert!(gpu.pos.1 + TOP >= crate::ui::VIEW_MENU.bottom);
    assert!(gpu.pos.1 + 81 <= HEIGHT);
    assert_eq!(
        v.overlay_target(gpu.pos.0 + 66, gpu.pos.1 + 40, menu),
        Some(Target::Part(Part::Gpu))
    );
    assert_eq!(
        v.overlay_target(820, 541 - TOP, menu),
        Some(Target::Fan(Drive::Cpu))
    );
    v.align(Angle::Top);
    v.draw(480, 316, None, None, |_| {});
    assert_eq!(
        v.overlay_target(94, 470 - TOP, menu),
        Some(Target::Fan(Drive::Header(FanSlot::TopLeft as usize)))
    );
    v.inspect(Part::Gpu, 0, 0);
    assert_eq!(v.overlay_target(94, 470 - TOP, menu), None);
}

#[test]
fn direct_fan_selection_and_cycle_use_the_same_installed_positions() {
    let mut v = View::default();
    let original = v.camera;
    let mut settings = Settings::default();
    settings.dynamics.fans.positions[FanSlot::TopLeft as usize].installed = false;
    v.synchronize(&settings, &fixture(), true);
    let options: Vec<_> = v.installed_fans().collect();
    v.fan_editor(Some(FanSlot::TopLeft));
    assert_eq!(v.editor_target(), None);
    v.fan_editor(Some(FanSlot::TopRight));
    assert_eq!(
        v.editor_target(),
        Some(Target::Fan(Drive::Header(FanSlot::TopRight as usize)))
    );
    v.fan_editor(None);
    assert!(!options.contains(&Drive::Header(FanSlot::TopLeft as usize)));
    assert!(options.iter().all(|d| !matches!(d, Drive::Gpu(_))));
    v.focus_target(Target::Fan(Drive::Cpu));
    for (i, &d) in options.iter().enumerate() {
        v.focus_target(Target::Fan(d));
        assert_eq!(v.active_fan, Some(d));
        v.cycle_fan(1);
        assert_eq!(v.active_fan, Some(options[(i + 1) % options.len()]));
    }
    v.close_inspector();
    assert_eq!(
        (v.camera, v.selected, v.active_fan),
        (original, Part::Empty, None)
    );
}

#[test]
fn gpu_rotors_stay_on_the_card_and_can_be_dragged() {
    let mut view = View::default();
    view.align(Angle::Left);
    let home = view.camera;
    view.inspect(Part::Gpu, 0, 0);
    let card = view.camera;
    for (width, height) in [(480, 316), (1200, 790)] {
        view.draw(width, height, None, None, |_| {});
        for pin in &view.gpu_pins()[..3] {
            let (x, y) = pin.unwrap();
            assert!(view.on_card_rotor(x, y));
            assert_eq!(view.hover(Some((x, y))), None);
            view.down(x, y, false);
            assert!(!view.up(x, y));
            assert_eq!(view.active_fan, None);
            assert_eq!(view.selected, Part::Gpu);
            assert_eq!(view.camera, card);
        }
    }
    let (x, y) = view.gpu_pins()[1].unwrap();
    view.down(x, y, false);
    assert!(!view.up(x + 24, y + 32));
    assert_ne!(view.camera, card);
    assert_eq!(view.selected, Part::Gpu);
    assert!(view.dismiss());
    assert_eq!(view.camera, home);
}

#[test]
fn cycling_through_installed_fans_skips_gpu_channels() {
    let mut view = View::default();
    view.inspect_fan(Drive::Cpu);
    for (delta, expected) in [
        (1, Drive::Psu),
        (1, Drive::Header(FanSlot::TopLeft as usize)),
        (-1, Drive::Psu),
        (-1, Drive::Cpu),
        (-1, Drive::Header(FanSlot::Bottom as usize)),
    ] {
        view.cycle_fan(delta);
        assert_eq!(view.active_fan, Some(expected));
        view.draw(480, 316, None, None, |_| {});
        assert_eq!(view.cache.borrow().sample, Some(expected));
    }
}

#[test]
fn gpu_card_only_animates_channels_reporting_nonzero_rpm() {
    let mut view = View::default();
    view.inspect(Part::Gpu, 0, 0);
    let settings = Settings::default();
    let mut snap = fixture();
    snap.gpu_detail.rpm = [Some(1111), Some(0), None];
    view.enable_motion(true);
    view.synchronize(&settings, &snap, true);
    view.advance(Instant::now() + std::time::Duration::from_millis(30));
    assert!(view.fan_phase(Drive::Gpu(0)) > 0.);
    assert_eq!(view.fan_phase(Drive::Gpu(1)), 0.);
    assert_eq!(view.fan_phase(Drive::Gpu(2)), 0.);
    assert_eq!(view.fan_phase(Drive::Psu), 0.);
    snap.gpu_detail.rpm[0] = None;
    view.synchronize(&settings, &snap, true);
    assert!(!view.spinning());
}

#[test]
fn case_fan_hint_stops_repainting_and_layout_reconciles_the_selection() {
    use std::time::Duration;
    let mut v = View::default();
    let snap = fixture();
    let mut s = Settings::default();
    s.dynamics.fans.positions[FanSlot::SideMiddle as usize].installed = true;
    v.synchronize(&s, &snap, true);
    v.align(Angle::Left);
    let origin = v.camera;
    v.draw(480, 316, None, None, |_| {});
    let point = (815, 274);
    v.enable_motion(true);
    assert_eq!(v.hover(Some(point)), Some(true));
    assert_eq!(
        v.hover_fan,
        Some(Drive::Header(FanSlot::SideMiddle as usize))
    );
    assert_eq!(v.fan_hint(), None);
    assert!(v.hover_tick(Instant::now() + Duration::from_millis(90)));
    assert!(!v.hover_tick(Instant::now() + Duration::from_millis(310)));
    assert_eq!(v.fan_hint(), Some(point));
    assert_eq!(v.hover(None), Some(false));
    assert_eq!(v.fan_hint(), None);
    assert!(!v.hover_tick(Instant::now() + Duration::from_millis(150)));
    assert_eq!(v.hover_fan, None);
    v.enable_motion(false);
    v.down(point.0, point.1, false);
    assert!(!v.up(point.0, point.1));
    for slot in [FanSlot::SideMiddle, FanSlot::SideLower, FanSlot::Bottom] {
        assert_eq!(v.active_fan.and_then(Drive::slot), Some(slot));
        v.cycle_fan(1);
    }
    assert_eq!(v.active_fan, Some(Drive::Cpu));
    v.cycle_fan(-3);
    v.flip_fan();
    assert!(v.fan_pose().3 < 0.);
    v.panel(true, 265);
    v.fan_editor(Some(FanSlot::SideMiddle));
    v.fan_editor(None);
    v.panel(false, 265);
    assert_eq!(
        v.active_fan.and_then(Drive::slot),
        Some(FanSlot::SideMiddle)
    );
    s.dynamics.fans.side = ch270::model::SideSize::Mm140;
    v.synchronize(&s, &snap, true);
    assert_eq!(v.active_fan, None);
    assert_eq!(v.camera, origin);
    v.inspect_fan(Drive::Header(FanSlot::SideMiddle as usize));
    assert_eq!(v.active_fan, None);
}

#[test]
fn clicking_a_dimm_opens_the_whole_board_and_restores_the_case() {
    let mut v = View::default();
    let original = v.camera;
    let mut dimm = None;
    v.draw(480, 316, None, None, |img| {
        dimm = img
            .surface_ids()
            .iter()
            .position(|&part| part == Part::Memory)
            .map(|i| ((i % 480) as i32 * 2, (i / 480) as i32 * 2));
    });
    let (x, y) = dimm.expect("visible DIMM in case");
    v.down(x, y, false);
    assert!(!v.up(x, y));
    assert_eq!(v.inspector_pose(), Some((Part::Memory, 0)));
    assert!(!v.board_rear());
    let front = v.camera;
    v.draw(480, 316, None, None, |img| {
        assert!(img.surface_ids().iter().all(|id| matches!(
            id,
            Part::Empty
                | Part::Board
                | Part::Memory
                | Part::Storage
                | Part::CpuPackage
                | Part::CpuLid
        )));
        assert!(img.board_pins[3].is_some());
        assert_eq!(img.board_tags.len(), 5);
    });
    v.inspect(Part::Board, 0, 0);
    assert_eq!(v.camera, front);
    v.flip_board();
    assert!(v.board_rear());
    v.focus_target(Target::Part(Part::Memory));
    assert_eq!(v.camera, front);
    v.flip_board();
    v.focus_target(Target::Part(Part::Memory));
    assert_eq!(v.camera, front);
    assert!(v.dismiss());
    assert_eq!(v.camera, original);
}

#[test]
fn motherboard_and_slots_stay_pickable_on_the_correct_side_at_multiple_scales() {
    fn check_slots(view: &View) {
        for &(name, x, y) in &view.cache.borrow().image.board_tags {
            let Some(slot) = slot_index(name) else {
                continue;
            };
            let (cx, cy) = Image::slot_caption(x, y);
            for p in [(x, y), (cx, cy), (cx + 75, cy + 39)] {
                assert_eq!(view.slot_at(p.0, p.1), Some(slot));
            }
        }
    }

    let mut v = View::default();
    v.toggle_explode();
    let original = v.camera;
    v.inspect(Part::Board, 0, 0);
    let board = v.camera;
    let mut rear_slot = (0, 0);
    for (w, h) in [(480, 316), (960, 632), (1200, 790)] {
        for part in [Part::Board, Part::Memory, Part::Storage] {
            if part != v.selected {
                v.inspect(part, 0, 0);
            }
            assert!(!v.board_rear());
            assert_eq!(v.camera, board);
            assert_eq!(v.selected, part);
            v.draw(w, h, None, None, |img| {
                let tags = &img.board_tags;
                assert!(
                    img.board_pins.iter().all(Option::is_some),
                    "{:?} {tags:?}",
                    img.board_pins
                );
                let [cpu, _, _, memory] = img.board_pins.map(Option::unwrap);
                assert_eq!(img.pick(cpu.0, cpu.1, false), Part::Cpu);
                assert_eq!(img.pick(memory.0, memory.1, false), Part::Memory);
                assert!(memory.0 > cpu.0 + 104 && (memory.1 - cpu.1).abs() < 25);
                assert_eq!(tags.len(), 5, "{tags:?}");
                let lookup = |label: &str| {
                    let &(_, x, y) = tags.iter().find(|t| t.0 == label).unwrap();
                    let id = if label.starts_with("M2_") {
                        Part::Storage
                    } else {
                        Part::Board
                    };
                    assert_eq!(img.pick(x, y, false), id);
                    (x, y)
                };
                let ports = lookup("← I/O");
                let chip = lookup("B850");
                let slots = [lookup("M2_1"), lookup("M2_2"), lookup("M2_3")];
                assert!(ports.0 < cpu.0 && chip.0 > cpu.0);
                assert!(slots.windows(2).all(|s| s[1].1 - s[0].1 >= 40));
                assert!(
                    slots
                        .iter()
                        .all(|&(x, y)| ports.0 < x && x < chip.0 && cpu.1 < y)
                );
                assert!(chip.1 > slots[0].1 && chip.1 < slots[2].1);
            });
            let pins = v.cache.borrow().image.board_pins;
            let (x, y) = pins[3].unwrap();
            assert_eq!(v.board_target(x, y), Some(Part::Memory));
            check_slots(&v);
            v.flip_board();
            assert!(v.board_rear());
            assert_eq!(v.selected, part);
            v.draw(w, h, None, None, |img| {
                assert_eq!(img.board_tags.len(), 1);
                assert_eq!(img.board_pins, [None; 4]);
                let (name, x, y) = img.board_tags[0];
                assert_eq!(name, "M2_4");
                assert!(x > 298 && y > 325, "back slot must be at lower right");
                assert_eq!(img.pick(x, y, false), Part::Storage);
                rear_slot = (x, y);
            });
            check_slots(&v);
            v.flip_board();
        }
    }
    v.inspect(Part::Board, 0, 0);
    v.flip_board();
    v.draw(1200, 790, None, None, |_| {});
    v.down(rear_slot.0, rear_slot.1, false);
    assert!(!v.up(rear_slot.0, rear_slot.1));
    assert!(v.board_rear());
    assert_eq!(v.selected, Part::Storage);
    assert!(v.dismiss());
    assert_eq!(v.camera, original);
}

#[test]
fn no_telemetry_animates_only_the_psu_on_the_rendered_model() {
    let mut v = View::default();
    v.enable_motion(true);
    v.synchronize(&Settings::default(), &Snapshot::default(), true);
    let now = Instant::now();
    let mut pixels = vec![];
    v.draw(480, 316, None, None, |img| pixels = img.pixels.clone());
    v.advance(now + std::time::Duration::from_millis(80));
    v.draw(480, 316, None, None, |img| {
        let mut changed = 0;
        for (i, (&a, &b)) in pixels.iter().zip(&img.pixels).enumerate() {
            if a != b {
                changed += 1;
                let (x, y) = (2 * (i % 480) as i32, 2 * (i / 480) as i32);
                assert_eq!(img.pick(x, y, false), Part::Psu);
            }
        }
        assert!(
            changed > 100,
            "PSU blades must be visible through the grille"
        );
    });
}

#[test]
fn model_preferences_do_not_change_the_base_or_wake_an_inactive_view() {
    let mut view = View::default();
    let snap = fixture();
    let mut settings = Settings::default();
    let led = display(&settings, &snap);
    settings.dynamics.headers[2] = Some("CPU".into());
    view.enable_motion(true);
    view.synchronize(&settings, &snap, false);
    assert!(!view.spinning());
    view.synchronize(&settings, &snap, true);
    assert!(view.spinning());
    view.suspend();
    assert!(!view.spinning());
    view.enable_motion(false);
    view.synchronize(&settings, &snap, true);
    assert!(!view.spinning());
    settings.dynamics.spin = false;
    settings.dynamics.thermal = false;
    assert_eq!(led, display(&settings, &snap));
}

#[test]
fn base_matches_fixed_fields_and_units() {
    let mut s = Settings::default();
    let snap = fixture();
    assert_eq!(display(&s, &snap), Some([44, 36, 2, 1105]));
    s.fan = "Pump".into();
    assert_eq!(display(&s, &snap), Some([44, 36, 2, 2100]));
    s.cpu_field = CpuField::Clock;
    assert_eq!(display(&s, &snap), Some([44, 36, 2, 5321]));
    s.mode = Mode::Gpu;
    s.unit = Unit::F;
    assert_eq!(display(&s, &snap), Some([122, 87, 73, 2700]));
    s.enabled = false;
    assert_eq!(display(&s, &snap), None);
}

#[test]
fn unknown_telemetry_does_not_become_a_measurement() {
    let mut s = Settings::default();
    let mut snap = fixture();
    snap.fans.clear();
    assert_eq!(readings(&s, &snap)[3], None);
    assert_eq!(display(&s, &snap), Some([44, 36, 2, 0]));
    s.cpu_field = CpuField::Clock;
    snap.cpu.as_mut().unwrap().mhz = 0;
    assert_eq!(display(&s, &snap), None);
    assert_eq!(display(&s, &Snapshot::default()), None);
    s.mode = Mode::Psu;
    assert_eq!(readings(&s, &snap), [None; 4]);
    assert_eq!(display(&s, &snap), Some([0; 4]));
}

#[test]
fn labels_and_gestures_only_change_the_view() {
    let mut v = View::default();
    v.draw(480, 316, None, None, |_| {});
    for tag in Angle::Orbit.labels(v.layout) {
        v.dismiss();
        let (x, y) = tag.pos;
        v.down(x + 8, y + 8, false);
        v.up(x + 8, y + 8);
        assert_eq!(v.selected, tag.part);
        assert_eq!(
            v.labels_visible(),
            !DETAILS.contains(&tag.part) && v.active_fan.is_none()
        );
    }
    v.dismiss();
    let selected = v.selected;
    v.down(300, 240, false);
    v.motion(320, 242);
    v.up(300, 240);
    assert_eq!(v.selected, selected);
    v.down(301, 202, true);
    v.up(390, 370);
    assert_ne!(v.camera.offset, (0., 0.));
    v.zoom(120000, 54, 65);
    assert_eq!(v.camera.zoom, 2.25);
    v.zoom(-120000, 54, 65);
    assert_eq!(v.camera.zoom, 0.64);
    v.toggle_explode();
    assert!(v.exploded());
    v.hide_labels = true;
    v.reset();
    assert_eq!(v.camera, Camera::default());
    assert_eq!(v.selected, Part::Empty);
    assert!(!v.hide_labels);
}

#[test]
fn geometry_is_finite_and_case_dimensions_are_in_millimetres() {
    for detail in [Detail::Overview, Detail::Full] {
        let scene = mesh::case_detailed(Default::default(), detail);
        let mut extent = V::default();
        for f in &scene.faces {
            assert!((f.normal.dot(f.normal) - 1.).abs() < 0.001);
            for n in scene.normals(f) {
                assert!((n.dot(n) - 1.).abs() < 0.001);
            }
            for v in f.vertices {
                assert!(v.dot(v).is_finite());
                if matches!(f.part, Part::Case | Part::Display) {
                    extent = V(
                        extent.0.max(v.0.abs()),
                        extent.1.max(v.1.abs()),
                        extent.2.max(v.2.abs()),
                    );
                }
            }
        }
        assert_eq!((extent.0, extent.1), (148., 243.));
        assert_eq!(extent.2, 112.5);
    }
}

#[test]
fn air_can_reach_the_bottom_fan_through_the_grille_and_base() {
    // Project every surface below the rotor frame onto its central 90 mm square.
    // A grille texture painted on an unbroken plinth must fail this check.
    for detail in [Detail::Overview, Detail::Full] {
        let mesh = mesh::case_detailed(Default::default(), detail);
        let underside =
            mesh::BOTTOM_FAN.1 - f32::from(mesh.layout.thickness(FanSlot::Bottom)) * 0.5;
        let below: Vec<_> = mesh
            .faces
            .iter()
            .filter(|f| f.normal.1.abs() > 0.001 && f.vertices.iter().all(|v| v.1 < underside))
            .collect();
        let mut open = 0;
        for x in -45..45 {
            for z in -45..45 {
                let p = mesh::BOTTOM_FAN + V(x as f32 + 0.37, 0., z as f32 + 0.22);
                let mut blocked = false;
                for f in &below {
                    let [a, b, c] = f.vertices;
                    if [(a, b), (b, c), (c, a)]
                        .iter()
                        .all(|&(u, v)| (v - u).cross(p - u).1 * f.normal.1 >= 0.)
                    {
                        assert_eq!(f.part, Part::Bottom, "base blocks the intake at {p:?}");
                        blocked = true;
                    }
                }
                open += usize::from(!blocked);
            }
        }
        assert!((4500..6900).contains(&open), "{open}/8100 open samples");
    }
}

#[test]
fn inspecting_the_intake_shows_the_moving_rotor_through_the_filter() {
    let mut v = View::default();
    v.inspect(Part::Bottom, 0, 0);
    assert!(v.camera.pitch < 0.);
    assert!(!v.labels_visible());
    let mesh = mesh::case();
    let mut renderer = raster::Software::default();
    let mut key = RenderKey {
        quality: Quality::default(),
        camera: v.camera,
        selected: v.selected,
        quick: false,
        spinning: true,
        airflow: false,
        width: 480,
        height: 316,
        frame: Default::default(),
    };
    let still = renderer.render(&mesh, key);
    key.frame.phases[mesh::Drive::Header(4).channel()] = 0.26;
    let moving = renderer.render(&mesh, key);
    let changed = still
        .pixels
        .iter()
        .zip(&moving.pixels)
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 100,
        "only {changed} rotor pixels visible from below"
    );
    assert!(v.dismiss());
    assert!(v.labels_visible());
    assert_eq!(v.camera, Camera::default());
}

#[test]
fn installed_atx_envelope_and_fan_rows_match_both_views() {
    for detail in [Detail::Overview, Detail::Full] {
        let scene = mesh::case_detailed(Default::default(), detail);
        let bounds = |part: Part| {
            let mut lo = V(f32::MAX, f32::MAX, f32::MAX);
            let mut hi = lo * (-1.);
            for v in scene
                .faces
                .iter()
                .filter(|f| f.part == part)
                .flat_map(|f| f.vertices)
            {
                lo = V(lo.0.min(v.0), lo.1.min(v.1), lo.2.min(v.2));
                hi = V(hi.0.max(v.0), hi.1.max(v.1), hi.2.max(v.2));
            }
            (lo, hi)
        };
        let (p, q) = bounds(Part::Psu);
        let size = q - p;
        assert_eq!((size.0, size.1, size.2), (150., 140., 86.));
        let (top, t) = bounds(Part::Top);
        let (side, s) = bounds(Part::Side);
        for (v, expected) in [
            (t - top, V(240., 30., 120.)),
            (s - side, V(30., 360., 120.)),
        ] {
            assert!((v - expected).dot(v - expected) < 0.00001);
        }
        assert!((p.0 - top.0).abs() < 0.001);
        assert!(q.2 < top.2 && q.2 < side.2 && q.1 < top.1);
        assert!((top.2 - side.2).abs() < 0.001 && (t.2 - s.2).abs() < 0.001);
        for part in [
            Part::Board,
            Part::Memory,
            Part::Cpu,
            Part::CpuPackage,
            Part::CpuLid,
            Part::Gpu,
            Part::GpuPcb,
            Part::Fan,
            Part::Bottom,
        ] {
            let (lo, hi) = bounds(part);
            assert!(
                q.0 < lo.0 || p.0 > hi.0 || q.1 < lo.1 || p.1 > hi.1 || q.2 < lo.2 || p.2 > hi.2,
                "PSU intersects {part:?}"
            );
        }
    }
}

#[test]
fn layout_changes_rebuild_geometry_and_remove_stale_pins() {
    let mut v = View::default();
    let mut s = Settings::default();
    let snap = fixture();
    let led = display(&s, &snap);
    v.align(Angle::Left);
    let mid = FanSlot::SideMiddle;
    s.dynamics.fans.positions[mid as usize].installed = true;
    for size in [ch270::model::SideSize::Mm120, ch270::model::SideSize::Mm140] {
        s.dynamics.fans.side = size;
        v.synchronize(&s, &snap, true);
        let n = if size == ch270::model::SideSize::Mm120 {
            3
        } else {
            2
        };
        v.draw(480, 316, None, led, |img| {
            assert_eq!(img.labels.len(), n + 1);
            let mut last_y = 0;
            for (i, label) in img.labels.iter().enumerate().skip(1) {
                let (x, y) = img.anchors[i].unwrap();
                assert!(y > last_y);
                assert_eq!(img.pick(x, y, false), Part::Side);
                assert!(s.dynamics.fans.installed(label.slot.unwrap()));
                last_y = y;
            }
        });
        assert_eq!(v.cache.borrow().mesh.as_ref().unwrap().rotors.len(), 8 + n);
    }
    v.inspect(Part::Side, 0, 0);
    for spec in &mut s.dynamics.fans.positions {
        spec.installed = false;
    }
    v.synchronize(&s, &snap, true);
    assert_eq!(v.selected, Part::Empty);
    v.draw(480, 316, None, led, |img| {
        assert_eq!(img.labels.len(), 1);
        assert_ne!(img.pick(795, 135, true), Part::Side);
    });
    let cache = v.cache.borrow();
    let mesh = cache.mesh.as_ref().unwrap();
    assert!(
        mesh.faces
            .iter()
            .all(|f| !matches!(f.part, Part::Side | Part::Bottom | Part::Top))
    );
    assert_eq!(mesh.rotors.len(), 5);
    assert_eq!(display(&s, &snap), led);
}

#[test]
fn close_up_ignores_non_visible_rotors_and_does_not_reuse_deleted_geometry() {
    let mut v = View::default();
    let mut settings = Settings::default();
    let snap = Snapshot {
        fans: [("Fan A".into(), 900)].into(),
        ..Default::default()
    };
    let slot = FanSlot::SideUpper;
    v.enable_motion(true);
    v.inspect_fan(Drive::Header(slot as usize));
    v.synchronize(&settings, &snap, true);
    assert!(!v.spinning());
    v.draw(480, 316, Some(236), None, |_| {});
    assert_eq!(v.cache.borrow().mesh.as_ref().unwrap().rotors.len(), 1);
    settings.dynamics.set_header(slot, Some("Fan A".into()));
    v.synchronize(&settings, &snap, true);
    assert!(v.spinning());
    v.advance(Instant::now() + std::time::Duration::from_millis(30));
    assert!(v.fan_phase(mesh::Drive::Header(slot as usize)) > 0.);
    assert_eq!(v.fan_phase(mesh::Drive::Psu), 0.);
    settings.dynamics.fans.positions[slot as usize].installed = false;
    v.synchronize(&settings, &snap, true);
    v.draw(480, 316, Some(236), None, |_| {});
    let cache = v.cache.borrow();
    let scene = cache.mesh.as_ref().unwrap();
    assert!(scene.rotors.iter().any(|r| r.drive == mesh::Drive::Psu));
    assert!(
        !scene
            .rotors
            .iter()
            .any(|r| r.drive == mesh::Drive::Header(slot as usize))
    );
}

#[test]
fn fan_detail_shows_four_distinct_combinations_and_returns_to_the_case() {
    let mut v = View::default();
    let mut s = Settings::default();
    let slot = FanSlot::SideUpper;
    let mut variants = Vec::new();
    for (reverse, flipped, intake) in [
        (false, false, false),
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        let spec = &mut s.dynamics.fans.positions[slot as usize];
        spec.reverse_blade = reverse;
        spec.flipped = flipped;
        assert_eq!(spec.intake(), intake);
        v.focus_target(Target::Fan(Drive::Header(slot as usize)));
        v.synchronize(&s, &Snapshot::default(), true);
        v.draw(384, 253, Some(236), None, |img| {
            for old in &variants {
                assert!(&img.pixels != old);
            }
            variants.push(img.pixels.clone());
        });
        let cache = v.cache.borrow();
        let mesh = cache.mesh.as_ref().unwrap();
        assert_eq!(mesh.rotors.len(), 1);
        let axis = mesh.rotors[0].axis;
        assert_eq!(axis.2, if flipped { -1. } else { 1. });
        // The leading edge changes axial side with the blade pitch.
        let edge = mesh
            .faces
            .iter()
            .find(|f| f.rotor.is_some())
            .unwrap()
            .vertices[0];
        assert_eq!(axis.dot(edge) < 0., reverse);
    }
    v.dismiss_fan();
    v.draw(384, 253, None, None, |img| {
        assert!(img.anchors[0].is_some())
    });
    assert_eq!(v.cache.borrow().mesh.as_ref().unwrap().rotors.len(), 10);
}

#[test]
fn fan_layout_pulse_follows_selection_not_rotor_speed_or_telemetry() {
    use std::time::Duration;
    let mut v = View::default();
    let mut s = Settings::default();
    s.dynamics.spin = false;
    let snap = fixture();
    v.enable_motion(true);
    v.panel(true, 236);
    let slot = FanSlot::TopRight;
    v.fan_editor(Some(slot));
    v.synchronize(&s, &snap, true);
    assert!(v.pulsing() && !v.spinning());
    let start = v.pulse_start.unwrap();
    assert_eq!(v.fan_marker(start), Some((slot, 1.)));
    v.synchronize(&s, &snap, true);
    assert!(v.fan_marker(start + Duration::from_millis(700)).unwrap().1 < 0.01);
    v.suspend();
    assert!(!v.pulsing());
    v.synchronize(&s, &snap, false);
    assert!(!v.pulsing());
    v.synchronize(&s, &snap, true);
    assert!(v.pulsing());
    s.dynamics.fans.positions[slot as usize].installed = false;
    v.synchronize(&s, &snap, true);
    assert!(v.fan_marker(start).is_none() && !v.pulsing());
    v.fan_editor(Some(FanSlot::Bottom));
    v.synchronize(&s, &snap, true);
    assert!(v.pulsing());
    v.enable_motion(false);
    assert!(!v.pulsing());
    assert_eq!(v.fan_marker(start), Some((FanSlot::Bottom, 1.)));
    v.fan_editor(None);
    assert!(v.fan_marker(start).is_none());
}

#[test]
fn fan_layout_shows_whole_case_and_highlights_only_the_selected_aperture() {
    use ch270::model::SideSize;
    let mut v = View::default();
    let mut s = Settings::default();
    s.dynamics.fans.positions[FanSlot::SideMiddle as usize].installed = true;
    v.inspect_fan(Drive::Header(FanSlot::SideUpper as usize));
    v.flip_fan();
    let before = v.camera;
    v.panel(true, 236);
    for (size, slots) in [
        (SideSize::Mm120, &FanSlot::TOP[..]),
        (SideSize::Mm120, &FanSlot::SIDE[..]),
        (SideSize::Mm120, &[FanSlot::Bottom][..]),
        (SideSize::Mm140, &FanSlot::SIDE[..]),
    ] {
        s.dynamics.fans.side = size;
        let mut marked = vec![false; 480 * 316];
        let mut previous = None;
        for &slot in slots {
            v.fan_editor(Some(slot));
            v.synchronize(&s, &fixture(), true);
            assert_eq!(v.sample_drive(), None);
            v.draw(480, 316, Some(236), None, |img| {
                let mut bright = img.pixels.clone();
                let mut dim = bright.clone();
                img.highlight_fan(&mut bright, slot, 1.);
                img.highlight_fan(&mut dim, slot, 0.);
                let mut count = 0;
                for (i, (&a, b)) in bright.iter().zip(dim).enumerate() {
                    if a != b {
                        assert!(i % 480 < 236 && !marked[i], "misplaced marker at {slot:?}");
                        marked[i] = true;
                        count += 1;
                    }
                }
                if s.dynamics.fans.installed(slot) {
                    assert!(count > 800, "{slot:?} {size:?}: {count}");
                } else {
                    assert_eq!(count, 0);
                }
            });
            let cache = v.cache.borrow();
            let flow = cache.image.fan_flow(slot);
            assert_eq!(flow.is_some(), s.dynamics.fans.installed(slot));
            if let Some(flow) = flow {
                let (x, y) = (flow.center.0.round() as i32, flow.center.1.round() as i32);
                assert_eq!(
                    v.editor_slot_at(x, y),
                    Some(slot),
                    "{slot:?} {size:?} {x} {y}"
                );
                assert!(!v.editor_background(x, y));
            }
            assert!(v.editor_background(2, 2));
            assert_eq!(v.editor_slot_at(2, 2), None);
            assert!(cache.mesh.as_ref().unwrap().rotors.len() >= 10);
            let camera = cache.last.unwrap().camera;
            if let Some(last) = previous {
                assert_eq!(camera, last);
            }
            previous = Some(camera);
        }
    }
    v.fan_editor(None);
    v.panel(false, 236);
    // The active side fan changed from 120 to 140 mm. Preserve the
    // apparent diameter, custom pose and selected face on return.
    assert!((before.zoom * 120. - v.camera.zoom * 140.).abs() < 0.01);
    assert_eq!(
        Camera {
            zoom: v.camera.zoom,
            ..before
        },
        v.camera
    );
    assert_eq!(
        v.sample_drive(),
        Some(Drive::Header(FanSlot::SideUpper as usize))
    );
}

#[test]
fn editor_navigation_is_independent_of_the_inspected_fan_and_its_face() {
    let mut v = View::default();
    let drive = Drive::Header(FanSlot::SideLower as usize);
    v.inspect_fan(drive);
    v.flip_fan();
    let before = v.camera;
    v.panel(true, 236);
    v.fan_editor(Some(FanSlot::SideLower));
    let side = v.editor_pose().unwrap();
    v.down(185, 320, false);
    assert!(v.editor_up(186, 321));
    v.keep_editor_angle();
    v.fan_editor(Some(FanSlot::TopRight));
    assert_eq!(v.editor_pose(), Some(side));
    v.reset_editor_angle();
    let top = v.editor_pose().unwrap();
    assert_ne!(side, top);
    v.overview_editor_angle();
    let overview = v.editor_pose().unwrap();
    assert_ne!(top, overview);
    v.down(175, 280, false);
    assert!(v.motion(210, 320));
    assert!(!v.editor_up(210, 320));
    let rotated = v.editor_pose().unwrap();
    assert_ne!(rotated.yaw, overview.yaw);
    assert_ne!(rotated.pitch, overview.pitch);
    v.draw(480, 316, Some(236), None, |_| {});
    {
        let cache = v.cache.borrow();
        let mut hardware = 0;
        for x in (0..458).step_by(8) {
            for y in (0..HEIGHT).step_by(8) {
                let part = cache.image.pick(x, y, false);
                assert_eq!(
                    v.pick(x, y),
                    part,
                    "hidden labels must not intercept hardware clicks"
                );
                if !matches!(part, Part::Top | Part::Side | Part::Bottom | Part::Empty) {
                    assert_eq!(v.editor_slot_at(x, y), None, "{part:?}");
                    assert!(!v.editor_background(x, y), "{part:?}");
                    hardware += 1;
                }
            }
        }
        assert!(hardware > 100);
    }
    v.zoom(120, 236, 320);
    let zoomed = v.editor_pose().unwrap();
    assert!(zoomed.zoom > rotated.zoom);
    assert!(zoomed.offset.0.abs() < 0.01);
    v.down(220, 245, true);
    assert!(!v.editor_up(236, 258));
    let panned = v.editor_pose().unwrap();
    assert_eq!(panned.yaw, rotated.yaw);
    assert_eq!(panned.offset.0, zoomed.offset.0 + 16.);
    let slot = FanSlot::SideLower;
    let mut hub = (0., 0.);
    v.draw(480, 316, Some(236), None, |image| {
        hub = image.fan_flow(slot).unwrap().center;
    });
    let (x, y) = (hub.0.round() as i32, hub.1.round() as i32);
    assert_eq!(v.editor_slot_at(x, y), Some(slot));
    assert_eq!(v.editor_flow_at(x, y, true), Some(slot));
    assert_eq!(v.editor_flow_at(x, y, false), None);
    v.down(220, 245, false);
    v.cancel();
    assert!(!v.editor_up(220, 245));
    v.reset_editor_angle();
    assert_eq!(v.editor_pose(), Some(top));
    v.overview_editor_angle();
    v.fan_editor(None);
    v.panel(false, 236);
    assert_eq!(before, v.camera);
    assert_eq!(v.sample_drive(), Some(drive));
    assert!(!v.editor_background(2, 2));
    assert_eq!(v.editor_slot_at(236, 320), None);
    v.fan_editor(Some(FanSlot::SideLower));
    assert_eq!(v.editor_pose(), Some(side));
}

#[test]
fn plan_and_left_pins_land_on_their_parts_and_keep_the_drawing_orientation() {
    let mut v = View::default();
    for angle in [Angle::Top, Angle::Left] {
        v.align(angle);
        v.draw(WIDTH as usize, HEIGHT as usize, None, None, |img| {
            for (tag, pos) in img.labels.iter().zip(img.anchors) {
                let (x, y) = pos.expect("visible part in orthographic view");
                assert_eq!(img.pick(x, y, false), tag.part);
                assert_eq!(img.pick(tag.pos.0 + 5, tag.pos.1 + 10, true), tag.part);
            }
            let (px, py) = img.anchors[0].unwrap();
            let (ax, ay) = img.anchors[1].unwrap();
            let (bx, by) = img.anchors[2].unwrap();
            if angle == Angle::Top {
                assert!(py < ay && ax < bx && (ay - by).abs() <= 1);
            } else {
                assert!(px < ax && ay < by && (ax - bx).abs() <= 1);
            }
        });
        v.down(410, 270, true);
        v.up(430, 285);
        assert_eq!(v.angle(), angle);
        v.down(410, 270, false);
        v.up(430, 285);
        assert_eq!(v.angle(), Angle::Orbit);
    }
}

#[test]
fn visible_parts_can_be_picked_and_leds_reuse_the_camera() {
    let mut v = View::default();
    let w = WIDTH as usize;
    let h = HEIGHT as usize;
    let mut dark = vec![];
    v.draw(w, h, None, None, |img| {
        assert_eq!(img.pixels.len(), w * h);
        for (tag, pos) in img.labels.iter().zip(img.anchors) {
            let (x, y) = pos.expect("expected visible part");
            assert_eq!(img.pick(x, y, false), tag.part);
        }
        dark = img.pixels.clone();
    });
    v.draw(w, h, None, Some([44, 36, 2, 1105]), |img| {
        let changes = img
            .pixels
            .iter()
            .zip(&dark)
            .enumerate()
            .filter(|(_, (a, b))| a != b);
        let mut lit = 0;
        for (i, _) in changes {
            assert_eq!(
                img.pick((i % w) as i32, (i / w) as i32, false),
                Part::Display
            );
            lit += 1;
        }
        assert!(lit > 100);
    });
    v.draw(w, h, None, None, |img| assert_eq!(img.pixels, dark));
    v.down(300, 200, false);
    v.up(300, 2000);
    assert_eq!(v.camera.pitch, 1.45);
    v.toggle_explode();
    v.draw(w / 4, h / 4, None, None, |image| {
        assert!(image.anchors.iter().any(Option::is_some))
    });
}

#[test]
fn only_clicking_the_visible_base_opens_settings() {
    let mut v = View::default();
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    for exploded in [false, true] {
        v.reset();
        if exploded {
            v.toggle_explode();
        }
        v.selected = Part::Cpu;
        let camera = v.camera;
        let mut base = None;
        v.draw(w, h, None, None, |img| {
            base = (0..HEIGHT)
                .rev()
                .find(|&y| img.pick(WIDTH / 2, y, false) == Part::Display);
        });
        let (x, y) = (WIDTH / 2, base.expect("base visible while off"));
        v.down(x, y, false);
        assert!(v.up(x, y));
        assert!(!v.dragging());
        assert!(!v.up(x, y));
        v.draw(w, h, Some(236), Some([44, 36, 2, 1105]), |img| {
            assert!((0..HEIGHT).any(|y| img.pick(236, y, false) == Part::Display));
        });
        v.draw(w, h, None, Some([44, 36, 2, 1105]), |img| {
            assert_eq!(img.pick(x, y, false), Part::Display);
        });
        assert_eq!(v.camera, camera);
        assert_eq!(v.selected, Part::Cpu);
        v.down(x, y, true);
        assert!(!v.up(x, y));
        v.down(x, y, false);
        v.motion(x + 15, y);
        assert!(!v.up(x, y));
        v.down(x, y, false);
        v.cancel();
        assert!(!v.up(x, y));
        v.down(4, 4, false);
        assert!(!v.up(4, 4));
    }
}

#[test]
fn hover_follows_the_visible_base_at_different_scales() {
    let mut v = View::default();
    let led = Some([44, 36, 2, 1105]);
    for scale in [0.75, 1., 1.25, 1.5] {
        let w = (WIDTH as f32 * scale) as usize;
        let h = (HEIGHT as f32 * scale) as usize;
        let mut before = vec![];
        v.draw(w, h, None, led, |img| before = img.pixels.clone());
        let base = (430, 605 - TOP);
        assert_eq!(v.hover(Some((8, 8))), None);
        assert_eq!(v.hover(Some(base)), Some(true));
        assert_eq!(v.hover(Some(base)), None);
        v.draw(w, h, None, led, |img| {
            let mut n = 0;
            for (i, (&original, &current)) in before.iter().zip(&img.pixels).enumerate() {
                if original != current {
                    assert_eq!(current, crate::ui::ACCENT);
                    if w == WIDTH as usize {
                        assert_eq!(
                            img.pick((i % w) as i32, (i / w) as i32, false),
                            Part::Display
                        );
                    }

                    n += 1;
                }
            }
            assert!(n > 300);
        });
        assert_eq!(v.hover(None), Some(false));
        v.draw(w, h, None, led, |img| assert_eq!(img.pixels, before));
    }
}

#[test]
fn zoom_detail_has_hysteresis_and_inspectors_ignore_transient_zoom() {
    let mut v = View::default();
    v.enable_motion(true);
    let mut d = Detail::Overview;
    for (steps, expected) in [
        (2, Detail::Overview),
        (1, Detail::Exterior),
        (-1, Detail::Exterior),
        (4, Detail::Full),
        (-1, Detail::Full),
        (-1, Detail::Exterior),
        (-3, Detail::Overview),
    ] {
        v.zoom(steps * 120, 480, 316);
        d = v.scene_detail(d);
        assert_eq!(d, expected);
    }
    for (part, focus) in [
        (Part::Board, Part::Board),
        (Part::Memory, Part::Board),
        (Part::Storage, Part::Board),
        (Part::Gpu, Part::Gpu),
        (Part::Cpu, Part::Cpu),
        (Part::Psu, Part::Psu),
    ] {
        v.inspect(part, 0, 0);
        assert_eq!(v.scene_detail(d), Detail::Focus(focus));
        v.zoom(1200, 480, 316);
        d = v.scene_detail(d);
        assert_eq!(d, Detail::Focus(focus));
    }
    v.reset();
    assert_eq!(v.scene_detail(d), Detail::Overview);
}

#[test]
fn software_closeup_rebuilds_only_selected_groups_and_restores_the_assembly() {
    let mut v = View::default();
    let led = Some([44, 36, 2, 1105]);
    let draw = |view: &View| view.draw(480, 316, None, led, |_| {});
    draw(&v);
    let before = v.cache.borrow().image.pixels.clone();
    let initial = v.cache.borrow().mesh.as_ref().unwrap().faces.len();
    for part in [
        Part::Psu,
        Part::Bottom,
        Part::Memory,
        Part::Cpu,
        Part::Gpu,
        Part::Board,
    ] {
        v.inspect(part, 0, 0);
        draw(&v);
        let cache = v.cache.borrow();
        let focus = if part == Part::Memory {
            Part::Board
        } else {
            part
        };
        assert_eq!(cache.detail, Detail::Focus(focus));
        let count = cache.mesh.as_ref().unwrap().faces.len();
        assert!(
            count > initial && count < initial + 13_000,
            "{part:?}: {count}"
        );
    }
    v.reset();
    draw(&v);
    assert_eq!(v.cache.borrow().image.pixels, before);
    assert_eq!(v.cache.borrow().detail, Detail::Overview);
}

#[test]
fn home_airflow_tracks_whole_case_views_and_releases_depth_when_disabled() {
    let mut view = View::default();
    let mut settings = Settings::default();
    let snap = fixture();
    let check = |view: &View, sheet: bool, enabled: bool| {
        view.draw(320, 210, sheet.then_some(236), None, |image| {
            assert_eq!(!image.scene_depth.is_empty(), enabled);
            assert_eq!(image.volume(Vent::CoolerIn, false).is_some(), enabled);
        });
    };
    view.synchronize(&settings, &snap, true);
    check(&view, false, false);
    settings.dynamics.airflow = true;
    settings.dynamics.spin = false;
    view.synchronize(&settings, &snap, true);
    assert!(!view.spinning());
    check(&view, false, true);
    view.align(Angle::Left);
    check(&view, false, true);
    view.toggle_explode();
    view.hide_labels = true;
    check(&view, false, true);
    view.panel(true, 236);
    assert!(!view.shows_home_airflow());
    check(&view, true, false);
    view.fan_editor(Some(FanSlot::Bottom));
    check(&view, true, true);
    view.fan_editor(None);
    view.panel(false, 236);
    view.inspect(Part::Cpu, 0, 0);
    assert!(!view.shows_home_airflow());
    check(&view, false, false);
    view.close_inspector();
    check(&view, false, true);
    view.suspend();
    assert!(view.cache.borrow().image.scene_depth.is_empty());
    view.synchronize(&settings, &snap, true);
    check(&view, false, true);
    settings.dynamics.airflow = false;
    view.synchronize(&settings, &snap, true);
    check(&view, false, false);
}
