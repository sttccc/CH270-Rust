//! Display-independent routing and point selection in the settings sheet.
use super::*;

pub(super) const GENERAL_TAB: usize = 157;
pub(super) const SOURCES_TAB: usize = 158;
pub(super) const POINTS_TAB: usize = 159;
pub(super) const GROUP_FIRST: usize = 160;
pub(super) const GROUP_LAST: usize = 165;
pub(super) const ROUTE_FIRST: usize = 166;
pub(super) const ROUTE_LAST: usize = 171;
pub(super) const FILTER_FIRST: usize = 172;
pub(super) const FILTER_LAST: usize = 177;
pub(super) const POINT_FIRST: usize = 178;
pub(super) const POINT_LAST: usize = 184;
pub(super) const PREV_POINTS: usize = 185;
pub(super) const NEXT_POINTS: usize = 186;
pub(super) const RENAME: usize = 187;
pub(super) const BIND: usize = 188;
pub(super) const CLEAR_BINDINGS: usize = 189;
const ROWS: usize = POINT_LAST - POINT_FIRST + 1;
const ROUTES: [Option<Source>; 6] = [
    None,
    Some(Source::Auto),
    Some(Source::PawnIo),
    Some(Source::Hwinfo),
    Some(Source::DeepCool),
    Some(Source::Nvml),
];

pub(super) struct Selection {
    pub hardware: Hardware,
    pub page: usize,
    // Selection follows the provider's persistent ID as other readings change.
    // An ambiguous entry is view-only, and cannot be saved.
    id: Option<String>,
    row: usize,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            hardware: Hardware::Cpu,
            page: 0,
            id: None,
            row: 0,
        }
    }
}

impl Selection {
    // Keep the point and page when reopening the same component.
    pub(super) fn focus(&mut self, hardware: Hardware) {
        if self.hardware != hardware {
            *self = Self {
                hardware,
                ..Default::default()
            };
        }
    }
}

impl App {
    pub(super) fn page_count(&self) -> usize {
        self.status
            .snapshot
            .points_for(self.points.hardware)
            .count()
            .div_ceil(ROWS)
            .max(1)
    }
    pub(super) fn point_row(&self, row: usize) -> Option<&Point> {
        self.status
            .snapshot
            .points_for(self.points.hardware)
            .nth(self.points.page * ROWS + row)
    }
    pub(super) fn current_point(&self) -> Option<&Point> {
        self.point_row(self.points.row)
            .filter(|p| self.points.id.as_ref().is_none_or(|id| id == &p.id))
    }
    pub(super) fn track_point(&mut self) {
        if let Some(id) = &self.points.id
            && !id.is_empty()
            && let Some(index) = self
                .status
                .snapshot
                .points_for(self.points.hardware)
                .position(|p| p.id == *id)
        {
            self.points.page = index / ROWS;
            self.points.row = index % ROWS;
        } else {
            self.points.page = self.points.page.min(self.page_count() - 1);
            if self.points.id.is_none() {
                self.points.id = self.point_row(self.points.row).map(|p| p.id.clone());
            }
        }
    }
    pub(super) fn sensor_enabled(&self, id: usize) -> bool {
        match id {
            ROUTE_FIRST..=ROUTE_LAST => {
                ROUTES[id - ROUTE_FIRST].is_none_or(|s| self.points.hardware.supports(s))
            }
            POINT_FIRST..=POINT_LAST => self.point_row(id - POINT_FIRST).is_some(),
            PREV_POINTS => self.points.page > 0,
            NEXT_POINTS => self.points.page + 1 < self.page_count(),
            RENAME => self.current_point().is_some_and(|p| !p.id.is_empty()),
            BIND => self
                .current_point()
                .is_some_and(|p| Target::ALL.iter().any(|t| t.accepts(p))),
            CLEAR_BINDINGS => self
                .settings
                .sensors
                .bindings
                .keys()
                .any(|t| t.hardware() == self.points.hardware),
            _ => true,
        }
    }
    pub(super) fn sensor_selected(&self, id: usize) -> bool {
        let h = self.points.hardware;
        match id {
            GROUP_FIRST..=GROUP_LAST => h == Hardware::ALL[id - GROUP_FIRST],
            FILTER_FIRST..=FILTER_LAST => h == Hardware::ALL[id - FILTER_FIRST],
            ROUTE_FIRST..=ROUTE_LAST => {
                self.settings.sensors.routes.get(&h).copied() == ROUTES[id - ROUTE_FIRST]
            }
            POINT_FIRST..=POINT_LAST => {
                self.points.row == id - POINT_FIRST && self.current_point().is_some()
            }
            _ => false,
        }
    }
    fn select_row(&mut self, row: usize) {
        self.points.row = row;
        self.points.id = self.point_row(row).map(|p| p.id.clone());
    }
    fn change_sensor(&mut self, id: usize) -> io::Result<()> {
        let mut s = self.settings.clone();
        match id {
            GROUP_FIRST..=GROUP_LAST | FILTER_FIRST..=FILTER_LAST => {
                let first = if id <= GROUP_LAST {
                    GROUP_FIRST
                } else {
                    FILTER_FIRST
                };
                self.points.focus(Hardware::ALL[id - first]);
                self.track_point();
            }
            ROUTE_FIRST..=ROUTE_LAST => {
                let h = self.points.hardware;
                if let Some(source) = ROUTES[id - ROUTE_FIRST] {
                    s.sensors.routes.insert(h, source);
                } else {
                    s.sensors.routes.remove(&h);
                }
                self.apply_settings(s)?;
                self.points = Selection {
                    hardware: h,
                    ..Default::default()
                };
            }
            POINT_FIRST..=POINT_LAST => self.select_row(id - POINT_FIRST),
            PREV_POINTS | NEXT_POINTS => {
                if id == NEXT_POINTS {
                    self.points.page += 1;
                } else {
                    self.points.page -= 1;
                }
                self.select_row(0);
            }
            _ => {}
        }
        Ok(())
    }
}

// Native menus and dialogs pump WM_TIMER. Do not hold a RefCell borrow across
// them, or use the row index of the next frame as the user's choice.
fn edit_point(hwnd: HWND, id: usize) -> io::Result<()> {
    let (point, mut s, h) = with_app(|a| {
        (
            a.current_point().cloned(),
            a.settings.clone(),
            a.points.hardware,
        )
    });
    if id == CLEAR_BINDINGS {
        let targets: Vec<_> = s
            .sensors
            .bindings
            .keys()
            .copied()
            .filter(|t| t.hardware() == h)
            .collect();
        let labels: Vec<_> = targets
            .iter()
            .map(|t| (format!("{} · 恢复自动", t.label()), false))
            .collect();
        let Some(index) = tray::choose(hwnd, id, &labels) else {
            return Ok(());
        };
        s.sensors.bindings.remove(&targets[index]);
    } else {
        let Some(p) = point else { return Ok(()) };
        if id == RENAME {
            let previous = s.sensors.aliases.get(&p.id).map_or("", String::as_str);
            let Some(name) = rename::prompt(hwnd, &p.name, previous) else {
                return Ok(());
            };
            if name.is_empty() || name == p.name {
                s.sensors.aliases.remove(&p.id);
            } else {
                s.sensors.aliases.insert(p.id.clone(), name);
            }
        } else {
            let targets: Vec<_> = Target::ALL
                .iter()
                .copied()
                .filter(|t| t.accepts(&p))
                .collect();
            let labels: Vec<_> = targets
                .iter()
                .map(|t| {
                    (
                        t.label().to_owned(),
                        s.sensors.bindings.get(t) == Some(&p.id),
                    )
                })
                .collect();
            let Some(index) = tray::choose(hwnd, id, &labels) else {
                return Ok(());
            };
            let target = targets[index];
            if !with_app(|a| {
                a.current_point()
                    .is_some_and(|now| now.id == p.id && target.accepts(now))
            }) {
                return Err(io::Error::other("测点已变化，请重新选择。"));
            }
            s.sensors.bindings.insert(target, p.id);
        }
    }
    change_app(|a| a.apply_settings(s))
}

pub(super) fn handle(hwnd: HWND, id: usize) {
    if !with_app(|a| a.sensor_enabled(id)) {
        return;
    }
    let old = with_app(|a| a.settings.login_source());
    let result = if matches!(id, RENAME | BIND | CLEAR_BINDINGS) {
        edit_point(hwnd, id)
    } else {
        change_app(|a| a.change_sensor(id))
    };
    if let Err(e) = result {
        error(hwnd, &format!("设置未能保存。\n{e}"));
    } else if with_app(|a| a.settings.login_source() != old) {
        apply_startup(hwnd, false);
    }
    sync_scene(hwnd);
    refresh(hwnd);
}

pub(super) fn update_button(hwnd: HWND, b: Button) {
    let id = b.id;
    if !with_app(|a| b.visible(a.panel)) {
        return;
    }
    let (enabled, label) = with_app(|a| {
        let label = match id {
            POINT_FIRST..=POINT_LAST => a.point_row(id - POINT_FIRST).map(|p| {
                format!(
                    "{}  {}",
                    a.settings.sensors.name(p),
                    p.reading(a.settings.unit)
                )
            }),
            GROUP_FIRST..=GROUP_LAST => {
                let h = Hardware::ALL[id - GROUP_FIRST];
                let g = a.status.snapshot.group(h);
                Some(format!(
                    "{}  {}",
                    b.text,
                    g.source.map_or("暂无读数", Source::label)
                ))
            }
            _ => None,
        };
        (a.sensor_enabled(id), label)
    });
    unsafe {
        let btn = GetDlgItem(hwnd, id as i32);
        if (POINT_FIRST..=POINT_LAST).contains(&id) {
            let show = label.is_some();
            if (GetWindowLongW(btn, GWL_STYLE) as u32 & WS_VISIBLE != 0) != show {
                ShowWindow(btn, if show { SW_SHOWNA } else { SW_HIDE });
            }
        }
        if let Some(label) = label {
            let label = wide(&label);
            let mut old = [0; 256];
            let n = GetWindowTextW(btn, old.as_mut_ptr(), old.len() as i32);
            if old[..=n as usize] != label {
                SetWindowTextW(btn, label.as_ptr());
            }
        }
        if (IsWindowEnabled(btn) != 0) != enabled {
            EnableWindow(btn, enabled as i32);
        }
        InvalidateRect(btn, null(), 0);
    }
}
