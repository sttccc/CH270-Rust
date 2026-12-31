use super::*;

const PANELS: [Panel; 11] = [
    Panel::Closed,
    Panel::View,
    Panel::Base,
    Panel::Dynamics,
    Panel::Fans,
    Panel::FanControl,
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
    for (panel, custom) in PANELS
        .into_iter()
        .map(|p| (p, false))
        .chain([(Panel::FanControl, true)])
    {
        let mut c = Editor::new(true);
        c.response_open = custom;
        let visible: Vec<_> = BUTTONS
            .iter()
            .filter(|b| b.visible(panel) && c.visible(b.id))
            .collect();
        if panel == Panel::FanControl {
            for b in &visible {
                assert!(
                    b.x + b.w < X0 - 10 || b.x > X1 + 10 || b.y + b.h < Y0 - 10 || b.y > Y1 + 10,
                    "Control covers plot: {}",
                    b.text
                );
            }
            assert!(panel.contains(X0, Y0) && panel.contains(X1, Y1));
        }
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
fn four_controls_and_graph_share_one_page() {
    let mut tabs = SectionTabs::default();
    for panel in PANELS {
        assert_eq!(tabs.navigate(panel, CURVES_TAB), Some(Panel::FanControl));
        for b in BUTTONS {
            if matches!(b.id, FAN_FIRST..=FAN_HISTORY | RESPONSE_FIRST..=DUTY_PLUS | FAN_LOGIN..=RESPONSE_END)
            {
                assert_eq!(b.visible(panel), panel == Panel::FanControl);
                if b.id != FAN_HISTORY {
                    assert_eq!(tabs.navigate(panel, b.id), None);
                }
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
        tabs.navigate(Panel::Closed, OPEN_CHASSIS),
        Some(Panel::FanControl)
    );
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
