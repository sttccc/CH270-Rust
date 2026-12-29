use super::*;

const PANELS: [Panel; 9] = [
    Panel::Closed,
    Panel::View,
    Panel::Base,
    Panel::Dynamics,
    Panel::Fans,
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
fn base_and_general_settings_are_exclusive() {
    for panel in PANELS {
        for b in BUTTONS {
            let group = match b.id {
                POWER | CPU | GPU | PSU | C | F | FAN | RPM | CLOCK_OR_POWER => Panel::Base,
                SOURCE_AUTO..=SOURCE_DEEPCOOL | ADMIN | SETUP | AUTO | QUIT | OPEN_NAMES => {
                    Panel::General
                }
                BACK_GENERAL..=RESET_NAMES => Panel::Names,
                RENAME_FAN => Panel::Fans,
                GROUP_FIRST..=ROUTE_LAST => Panel::Sources,
                FILTER_FIRST..=CLEAR_BINDINGS => Panel::Points,
                TOP_VIEW | LEFT_VIEW | RESET | LABELS | EXPLODE | QUALITY_ECO..=QUALITY_HIGH => {
                    Panel::View
                }
                _ => continue,
            };
            assert_eq!(b.visible(panel), panel == group, "{panel:?}: {}", b.text);
            assert!(group.contains(b.x, b.y));
            assert!(group.contains(b.x + b.w - 1, b.y + b.h - 1));
        }
    }
}

#[test]
fn all_destinations_are_reachable_without_closing_the_current_sheet() {
    for panel in PANELS {
        assert_eq!(panel.navigate(OPEN_VIEW), Some(panel.toggle(Panel::View)));
        assert_eq!(
            panel.navigate(OPEN_GENERAL),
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
        assert_eq!(panel.navigate(OPEN_NAMES), Some(Panel::Names));
        assert_eq!(panel.navigate(BACK_GENERAL), Some(Panel::General));
        assert_eq!(
            panel.shortcut(VK_F6, false),
            Some(panel.toggle(Panel::Names))
        );
        assert_eq!(panel.navigate(SOURCES_TAB), Some(Panel::Sources));
        assert_eq!(panel.navigate(POINTS_TAB), Some(Panel::Points));
        assert_eq!(
            panel.navigate(OPEN_CHASSIS),
            Some(if panel.chassis() {
                Panel::Closed
            } else {
                Panel::Dynamics
            })
        );
        if panel.chassis() {
            assert_eq!(panel.navigate(EDIT_LAYOUT), Some(Panel::Fans));
            assert_eq!(panel.navigate(MONITOR), Some(Panel::Dynamics));
        }
        for id in [DONE, CLOSE_PANEL] {
            assert_eq!(panel.navigate(id), Some(Panel::Closed));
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
