use super::*;

const PANELS: [Panel; 12] = [
    Panel::Closed,
    Panel::View,
    Panel::Base,
    Panel::Dynamics,
    Panel::Fans,
    Panel::FanControl,
    Panel::Curves,
    Panel::History,
    Panel::General,
    Panel::Sources,
    Panel::Points,
    Panel::Names,
];

#[test]
fn only_three_top_level_actions_and_no_overlapping_controls() {
    for (idx, button) in BUTTONS.iter().enumerate() {
        assert!(!BUTTONS[..idx].iter().any(|b| b.id == button.id));
        assert!(PANELS.iter().any(|&p| button.visible(p)), "{}", button.text);
    }
    for panel in PANELS {
        let visible: Vec<_> = BUTTONS.iter().filter(|b| b.visible(panel)).collect();
        if panel == Panel::Fans {
            // The layout always uses the whole case. Face selection lives
            // in the separate single-fan inspector.
            assert!(
                visible
                    .iter()
                    .all(|b| b.x >= PANEL.left || b.id == OPEN_DETAIL)
            );
        }
        let top: Vec<_> = visible
            .iter()
            .filter(|b| b.y < twin::TOP)
            .map(|b| b.id)
            .collect();
        assert_eq!(top, [OPEN_VIEW, OPEN_CHASSIS, OPEN_GENERAL]);
        for (i, a) in visible.iter().enumerate() {
            assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= WIDTH && a.y + a.h <= HEIGHT);
            for b in &visible[..i] {
                assert!(
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y,
                    "{panel:?}: {} overlaps {}",
                    a.text,
                    b.text
                );
            }
        }
    }
}

#[test]
fn curves_have_one_tab_with_a_roundtrip_to_history() {
    let mut tabs = SectionTabs::default();
    for panel in PANELS {
        assert_eq!(tabs.navigate(panel, CURVES_TAB), Some(Panel::FanControl));
        assert_eq!(
            panel.shortcut(VK_F7, false),
            Some(panel.toggle(Panel::FanControl))
        );
        for button in BUTTONS {
            match button.id {
                CURVES_TAB => assert_eq!(button.visible(panel), panel.chassis()),
                MANUAL_CONTROL | CURVE_PREVIEW | FAN_HISTORY | FAN_DIRECT | FAN_LOGIN => {
                    assert_eq!(button.visible(panel), panel == Panel::FanControl)
                }
                CURVE_HOME | CURVE_CUSTOM | CURVE_LIVE..=CURVE_HISTORY => {
                    assert_eq!(button.visible(panel), panel == Panel::Curves)
                }
                CURVE_SESSION | CURVE_CONTROL | CURVE_BACK..=CURVE_NEXT => {
                    assert_eq!(button.visible(panel), panel == Panel::History)
                }
                _ => {}
            }
        }
    }
    tabs.remember(Panel::FanControl);
    assert_eq!(
        tabs.navigate(Panel::FanControl, FAN_HISTORY),
        Some(Panel::History)
    );
    tabs.remember(Panel::History);
    assert_eq!(
        tabs.navigate(Panel::History, CURVE_BACK),
        Some(Panel::FanControl)
    );
    assert_eq!(
        tabs.navigate(Panel::FanControl, CURVE_PREVIEW),
        Some(Panel::Curves)
    );
    assert_eq!(
        tabs.navigate(Panel::Curves, CURVE_HOME),
        Some(Panel::FanControl)
    );
    tabs.remember(Panel::Curves);
    assert_eq!(
        tabs.navigate(Panel::Curves, CURVE_HISTORY),
        Some(Panel::History)
    );
    tabs.remember(Panel::History);
    assert_eq!(
        tabs.navigate(Panel::History, CURVE_BACK),
        Some(Panel::Curves)
    );
    assert_eq!(
        tabs.navigate(Panel::Closed, OPEN_CHASSIS),
        Some(Panel::Curves)
    );
}

#[test]
fn fan_session_is_demo_only_in_every_preview_and_without_elevation() {
    use ch270::sensors::FanSession;
    for (id, demo, real) in [
        (CURVE_SESSION, FanSession::Demo, FanSession::Supervised),
        (CURVE_CONTROL, FanSession::CurveDemo, FanSession::Curve),
        (MANUAL_CONTROL, FanSession::AutoDemo, FanSession::Auto),
    ] {
        assert_eq!(fan_session(id, true, true), demo);
        assert_eq!(fan_session(id, true, false), demo);
        assert_eq!(fan_session(id, false, false), demo);
        assert_eq!(fan_session(id, false, true), real);
        let b = BUTTONS.iter().find(|b| b.id == id).unwrap();
        assert!(Panel::History.contains(b.x, b.y));
        assert!(Panel::History.contains(b.x + b.w - 1, b.y + b.h - 1));
        assert!(b.w >= 80);
        assert_eq!(SectionTabs::default().navigate(Panel::History, b.id), None);
    }
}

#[test]
fn physical_curve_uses_saved_settings_while_demo_captures_the_exact_draft() {
    use ch270::{curves::Curves, sensors::FanSession};
    let saved = Curves {
        fixed: 72,
        ..Default::default()
    };
    let mut draft = Curves {
        fixed: 39,
        ..Default::default()
    };
    let real = session_profile(FanSession::Curve, &saved, &draft);
    let simulated = session_profile(FanSession::CurveDemo, &saved, &draft);
    assert_eq!(real.as_ref(), Some(&saved));
    assert_eq!(simulated.as_ref(), Some(&draft));
    draft.cpu.clear();
    assert!(simulated.unwrap().valid());
    // Invalid edits must reach validation intact and never select defaults.
    assert!(
        !session_profile(FanSession::CurveDemo, &saved, &draft)
            .unwrap()
            .valid()
    );
    for mode in [
        FanSession::Supervised,
        FanSession::Demo,
        FanSession::Manual,
        FanSession::ManualDemo,
        FanSession::Auto,
        FanSession::AutoDemo,
    ] {
        assert_eq!(session_profile(mode, &saved, &draft), None);
    }
}

#[test]
fn base_and_general_settings_are_exclusive() {
    for panel in PANELS {
        for b in BUTTONS {
            let group = match b.id {
                POWER | CPU | GPU | PSU | C | F | FAN | RPM | CLOCK_OR_POWER => Panel::Base,
                SOURCE_AUTO..=SOURCE_DEEPCOOL | ADMIN | SETUP | AUTO | QUIT => Panel::General,
                NAME_COMPONENTS..=RESET_NAMES => Panel::Names,
                RENAME_FAN | ALL_FLOWS | LAYOUT_HEADER => Panel::Fans,
                GROUP_FIRST..=ROUTE_LAST => Panel::Sources,
                FILTER_FIRST..=CLEAR_BINDINGS => Panel::Points,
                TOP_VIEW
                | LEFT_VIEW
                | RESET
                | LABELS
                | EXPLODE
                | HOME_AIRFLOW
                | QUALITY_ECO..=QUALITY_HIGH => Panel::View,
                _ => continue,
            };
            assert_eq!(b.visible(panel), panel == group, "{panel:?}: {}", b.text);
            assert!(group.contains(b.x, b.y));
            assert!(group.contains(b.x + b.w - 1, b.y + b.h - 1));
        }
    }
}

#[test]
fn home_airflow_toggle_stays_in_view_and_leaves_the_layout_control_separate() {
    let home = BUTTONS.iter().find(|b| b.id == HOME_AIRFLOW).unwrap();
    let layout = BUTTONS.iter().find(|b| b.id == ALL_FLOWS).unwrap();
    assert_eq!(home.text, "主界面气流");
    assert!(home.visible(Panel::View) && !home.visible(Panel::Fans));
    assert!(layout.visible(Panel::Fans) && !layout.visible(Panel::View));
    assert_eq!(SectionTabs::default().navigate(Panel::View, home.id), None);
}

#[test]
fn all_destinations_are_reachable_without_closing_the_current_sheet() {
    let tabs = SectionTabs::default();
    for panel in PANELS {
        assert_eq!(
            tabs.navigate(panel, OPEN_VIEW),
            Some(panel.toggle(Panel::View))
        );
        assert_eq!(
            tabs.navigate(panel, OPEN_GENERAL),
            Some(if panel.settings() {
                Panel::Closed
            } else {
                Panel::General
            })
        );
        assert_eq!(
            panel.shortcut(VK_F5, false),
            Some(panel.toggle(Panel::Points))
        );
        assert_eq!(tabs.navigate(panel, OPEN_NAMES), Some(Panel::Names));
        assert_eq!(tabs.navigate(panel, GENERAL_TAB), Some(Panel::General));
        for id in [GENERAL_TAB, SOURCES_TAB, POINTS_TAB, OPEN_NAMES] {
            let tab = BUTTONS.iter().find(|b| b.id == id).unwrap();
            assert_eq!(tab.visible(panel), panel.settings());
            assert_eq!(tab.y, 92);
        }
        assert_eq!(
            panel.shortcut(VK_F6, false),
            Some(panel.toggle(Panel::Names))
        );
        assert_eq!(tabs.navigate(panel, SOURCES_TAB), Some(Panel::Sources));
        assert_eq!(tabs.navigate(panel, POINTS_TAB), Some(Panel::Points));
        assert_eq!(
            tabs.navigate(panel, OPEN_CHASSIS),
            Some(if panel.chassis() {
                Panel::Closed
            } else {
                Panel::Dynamics
            })
        );
        if panel.chassis() {
            assert_eq!(tabs.navigate(panel, EDIT_LAYOUT), Some(Panel::Fans));
            assert_eq!(tabs.navigate(panel, MONITOR), Some(Panel::Dynamics));
        }
        for id in [DONE, CLOSE_PANEL] {
            assert_eq!(tabs.navigate(panel, id), Some(Panel::Closed));
        }
        assert_eq!(
            panel.shortcut(VK_F2, false),
            Some(panel.toggle(Panel::Base))
        );
        assert_eq!(
            panel.shortcut(VK_F3, false),
            Some(panel.toggle(Panel::Dynamics))
        );
        assert_eq!(
            panel.shortcut(VK_OEM_COMMA, true),
            Some(panel.toggle(Panel::General))
        );
        assert_eq!(panel.shortcut(VK_OEM_COMMA, false), None);
    }
    assert!(!Panel::View.sheet());
    assert!(!Panel::Closed.sheet());
}

#[test]
fn only_top_level_buttons_resume_last_tabs_and_do_not_build_a_back_stack() {
    let mut tabs = SectionTabs::default();
    for next in [
        Panel::Sources,
        Panel::Names,
        Panel::Fans,
        Panel::Base,
        Panel::View,
        Panel::Closed,
    ] {
        tabs.remember(next);
    }
    assert_eq!(
        tabs.navigate(Panel::Closed, OPEN_GENERAL),
        Some(Panel::Names)
    );
    assert_eq!(tabs.navigate(Panel::Names, OPEN_CHASSIS), Some(Panel::Fans));
    assert_eq!(
        tabs.navigate(Panel::Fans, OPEN_CHASSIS),
        Some(Panel::Closed)
    );
    assert_eq!(tabs.navigate(Panel::Fans, OPEN_GENERAL), Some(Panel::Names));
    assert_eq!(
        tabs.navigate(Panel::Names, CLOSE_PANEL),
        Some(Panel::Closed)
    );
    assert_eq!(
        Panel::Names.shortcut(VK_OEM_COMMA, true),
        Some(Panel::General)
    );
    assert_eq!(Panel::Closed.shortcut(VK_F3, false), Some(Panel::Dynamics));
    assert_eq!(
        SectionTabs::default().navigate(Panel::Closed, OPEN_GENERAL),
        Some(Panel::General)
    );
}

#[test]
fn settings_tabs_are_peers_and_keyboard_routes_round_trip_each_device() {
    use twin::{Part, Target};
    let direct = BUTTONS.iter().find(|b| b.id == OPEN_DETAIL).unwrap();
    for panel in PANELS {
        assert_eq!(
            direct.visible(panel),
            matches!(panel, Panel::Fans | Panel::Sources | Panel::Points)
        );
    }
    let mut view = twin::View::default();
    assert_eq!(
        Panel::Closed.hardware_target(Hardware::Cpu, &view),
        Target::Part(Part::Gpu)
    );
    for (i, part) in twin::DETAILS.into_iter().enumerate() {
        let group = inspector::group_for(part).unwrap();
        for panel in [Panel::Sources, Panel::Points] {
            assert_eq!(panel.hardware_target(group, &view), Target::Part(part));
        }
        view.focus_target(Target::Part(part));
        for panel in [
            Panel::Base,
            Panel::Dynamics,
            Panel::General,
            Panel::Names,
            Panel::View,
        ] {
            assert_eq!(panel.hardware_target(group, &view), Target::Part(part));
        }
        assert_eq!(
            Panel::Closed.hardware_target(group, &view),
            Target::Part(twin::DETAILS[(i + 1) % twin::DETAILS.len()])
        );
    }
    let mut names = NameList::default();
    for (group, tab) in [
        (Hardware::Storage, NAME_DISKS),
        (Hardware::Fans, NAME_FANS),
        (Hardware::Gpu, NAME_COMPONENTS),
    ] {
        names.focus(group);
        assert!(names.selected(tab));
    }
    let mut points = Selection::default();
    points.page = 3;
    points.focus(Hardware::Cpu);
    assert_eq!(points.page, 3);
    points.focus(Hardware::Gpu);
    assert_eq!((points.page, points.hardware), (0, Hardware::Gpu));
}
