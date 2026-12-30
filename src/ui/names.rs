//! Display-only hardware names. The editor never changes sensor or USB keys.
use super::*;
use ch270::model::Snapshot;
pub(super) const OPEN_NAMES: usize = 190;
pub(super) const NAME_COMPONENTS: usize = 192;
pub(super) const NAME_FANS: usize = 193;
pub(super) const NAME_DISKS: usize = 194;
pub(super) const NAME_FIRST: usize = 195;
pub(super) const NAME_LAST: usize = 201;
pub(super) const NAME_PREV: usize = 202;
pub(super) const NAME_NEXT: usize = 203;
pub(super) const RESET_NAMES: usize = 204;
pub(super) const RENAME_FAN: usize = 205;
const ROWS: usize = NAME_LAST - NAME_FIRST + 1;

pub(super) struct NameRow {
    pub key: Option<NameKey>,
    pub category: String,
    pub title: String,
    pub detail: String,
    pub changed: bool,
    pub custom: bool,
}

impl NameRow {
    fn new(key: NameKey, s: &Settings, snap: &Snapshot) -> Self {
        let mut category = key.label().to_owned();
        let custom = s.names.get(&key);
        let title = custom.unwrap_or_else(|| key.original(snap)).to_owned();
        let changed = s.names.changed(&key, snap);
        let detail = match &key {
            NameKey::Disk(disk) => {
                if let Some(i) = s.dynamics.slot_for(disk) {
                    category = format!("M2_{}", i + 1)
                }
                let id = disk.label();
                if snap.disk_index(disk).is_none() {
                    format!("未连接  ·  {id}")
                } else if custom.is_some() {
                    id
                } else if let Some(prefix) = disk.instance.as_ref().and_then(|id| id.get(..6)) {
                    format!("设备 #{prefix}  ·  名称跟随硬盘")
                } else {
                    "按唯一设备名称识别".into()
                }
            }
            NameKey::Fan(slot) => {
                let d = &s.dynamics;
                if !d.fans.fits(*slot) {
                    "当前布局不支持此位置".into()
                } else if !d.fans.installed(*slot) {
                    "空位  ·  添加风扇后沿用名称".into()
                } else {
                    format!(
                        "{} mm  ·  {}  ·  {}",
                        d.fans.diameter(*slot),
                        d.fans.positions[*slot as usize].flow(),
                        d.header(*slot).map_or("未绑定", String::as_str)
                    )
                }
            }
            NameKey::CpuFan => format!("转速接口  ·  {}", s.fan),
            NameKey::Cooler => "CPU 散热器  ·  手动命名".into(),
            NameKey::Psu => "电源  ·  风扇动画为示意".into(),
            NameKey::Memory => "系统物理内存".into(),
            _ if changed => format!("型号变化，请核对  ·  {}", key.original(snap)),
            _ if custom.is_some() => key.original(snap).to_owned(),
            _ => "使用默认名称".into(),
        };
        Self {
            key: Some(key),
            category,
            title,
            detail,
            changed,
            custom: custom.is_some(),
        }
    }
}

// Rebuild on a sensor update or an edit, never at the 3D animation rate.
pub(super) struct NameList {
    tab: usize,
    pub page: usize,
    rows: Vec<NameRow>,
}
impl Default for NameList {
    fn default() -> Self {
        Self {
            tab: NAME_COMPONENTS,
            page: 0,
            rows: Vec::new(),
        }
    }
}
impl NameList {
    pub fn focus(&mut self, hardware: Hardware) {
        let tab = match hardware {
            Hardware::Fans => NAME_FANS,
            Hardware::Storage => NAME_DISKS,
            _ => NAME_COMPONENTS,
        };
        if self.tab != tab {
            self.tab = tab;
            self.page = 0;
        }
    }
    pub fn selected(&self, id: usize) -> bool {
        self.tab == id
    }
    pub fn row(&self, id: usize) -> Option<&NameRow> {
        if !(NAME_FIRST..=NAME_LAST).contains(&id) {
            return None;
        }
        self.rows.get(self.page * ROWS + (id - NAME_FIRST))
    }
    pub fn pages(&self) -> usize {
        self.rows.len().div_ceil(ROWS)
    }
    pub fn visible(&self, id: usize) -> bool {
        match id {
            NAME_FIRST..=NAME_LAST => self.row(id).is_some(),
            NAME_PREV | NAME_NEXT => self.pages() > 1,
            _ => true,
        }
    }
    pub fn enabled(&self, id: usize, s: &Settings) -> bool {
        match id {
            NAME_FIRST..=NAME_LAST => self.row(id).is_some_and(|r| r.key.is_some()),
            NAME_PREV => self.page > 0,
            NAME_NEXT => self.page + 1 < self.pages(),
            RESET_NAMES => !s.names.is_empty(),
            _ => true,
        }
    }
    fn rebuild(&mut self, s: &Settings, snap: &Snapshot) {
        self.rows.clear();
        let make = |key| NameRow::new(key, s, snap);
        match self.tab {
            NAME_FANS => {
                self.rows.push(make(NameKey::CpuFan));
                self.rows.extend(
                    FanSlot::ORDER
                        .into_iter()
                        .map(|slot| make(NameKey::Fan(slot))),
                );
            }
            NAME_DISKS => {
                for (i, disk) in snap.disks.iter().enumerate() {
                    if let Some(key) = snap.disk_key(i) {
                        self.rows.push(make(NameKey::Disk(key.clone())));
                    } else {
                        self.rows.push(NameRow {
                            key: None,
                            category: "硬盘".into(),
                            title: disk.name.clone(),
                            detail: "无法唯一识别，暂不可改名".into(),
                            changed: false,
                            custom: false,
                        });
                    }
                }
                // Keep offline names available for editing. Never guess that a
                // device at the same list index or M.2 position is the old one.
                for disk in s.names.disk_keys() {
                    if !snap.disks.iter().any(|d| d.key.as_ref() == Some(disk)) {
                        self.rows.push(make(NameKey::Disk(disk.clone())));
                    }
                }
            }
            _ => self.rows.extend(
                [
                    NameKey::Cpu,
                    NameKey::Gpu,
                    NameKey::Board,
                    NameKey::Memory,
                    NameKey::Psu,
                    NameKey::Cooler,
                ]
                .into_iter()
                .map(make),
            ),
        }
        self.page = self.page.min(self.pages().saturating_sub(1));
    }
}

impl App {
    pub(super) fn rebuild_names(&mut self) {
        self.names.rebuild(&self.settings, &self.status.snapshot)
    }
}

pub(super) fn update_button(hwnd: HWND, b: Button) {
    let Some((visible, enabled, label)) = with_app(|a| {
        (a.panel == Panel::Names).then(|| {
            let label = a
                .names
                .row(b.id)
                .map(|r| wide(&format!("{}  {}  {}", r.category, r.title, r.detail)));
            (a.names.visible(b.id), a.enabled(b.id), label)
        })
    }) else {
        return;
    };
    unsafe {
        let btn = GetDlgItem(hwnd, b.id as i32);
        if (GetWindowLongW(btn, GWL_STYLE) as u32 & WS_VISIBLE != 0) != visible {
            ShowWindow(btn, if visible { SW_SHOWNA } else { SW_HIDE });
        }
        if !visible {
            return;
        }
        if let Some(text) = label {
            let mut old = [0u16; 512];
            let len = GetWindowTextW(btn, old.as_mut_ptr(), old.len() as i32) as usize;
            if old[..=len] != text {
                SetWindowTextW(btn, text.as_ptr());
            }
        }
        if (IsWindowEnabled(btn) != 0) != enabled {
            EnableWindow(btn, enabled as i32);
        }
        InvalidateRect(btn, null(), 0);
    }
}

fn apply(hwnd: HWND, update: impl FnOnce(&mut Settings)) {
    let result = change_app(|a| {
        let mut s = a.settings.clone();
        update(&mut s);
        a.apply_settings(s)?;
        if a.panel == Panel::Names {
            a.rebuild_names();
        }
        Ok::<_, io::Error>(())
    });
    if let Err(e) = result {
        error(hwnd, &format!("名称保存失败，已保留原设置。\n{e}"));
    }
    refresh(hwnd);
}

pub(super) fn edit(hwnd: HWND, key: NameKey) {
    let (original, previous, warning, observed) = with_app(|a| {
        let snap = &a.status.snapshot;
        let original = match &key {
            NameKey::Disk(d) => d.label(),
            NameKey::CpuFan => format!("CPU 风扇  ·  {}", a.settings.fan),
            _ => key.original(snap).to_owned(),
        };
        (
            original,
            a.settings.names.get(&key).unwrap_or_default().to_owned(),
            a.settings.names.changed(&key, snap),
            snap.clone(),
        )
    });
    // DialogBox pumps the timer. Acknowledge only the model the user saw.
    if let Some(value) = rename::hardware(hwnd, key.label(), &original, &previous, warning) {
        apply(hwnd, |s| s.names.set(key, &value, &observed));
    }
}

pub(super) fn handle(hwnd: HWND, id: usize) {
    if !with_app(|a| a.enabled(id)) {
        return;
    }
    match id {
        NAME_COMPONENTS..=NAME_DISKS => {
            change_app(|a| {
                a.names.tab = id;
                a.names.page = 0;
                a.rebuild_names();
            });
            sync_scene(hwnd);
            refresh(hwnd);
        }
        NAME_FIRST..=NAME_LAST => {
            if let Some(key) = with_app(|a| a.names.row(id)?.key.clone()) {
                edit(hwnd, key);
            }
        }
        NAME_PREV | NAME_NEXT => {
            change_app(|a| {
                if id == NAME_PREV {
                    a.names.page -= 1
                } else {
                    a.names.page += 1
                }
            });
            refresh(hwnd);
        }
        RESET_NAMES => {
            if unsafe {
                MessageBoxW(
                    hwnd,
                    w!("恢复所有硬件的默认名称吗？\n测点别名、风扇接口和硬盘位置保持不变。"),
                    w!("恢复硬件名称"),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                )
            } == IDYES
            {
                apply(hwnd, |s| s.names = Default::default());
            }
        }
        RENAME_FAN => edit(hwnd, with_app(|a| NameKey::Fan(a.fan_slot))),
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ch270::model::DiskDetail;

    fn drive(index: usize) -> DiskDetail {
        DiskDetail {
            name: "NVMe SSD".into(),
            key: Some(DiskKey {
                name: "NVMe SSD".into(),
                instance: Some(format!("{index:064x}")),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn tabs_and_paging_hide_unused_rows_and_clamp_after_disconnect() {
        let s = Settings::default();
        let mut snap = Snapshot::default();
        let mut list = NameList::default();
        list.rebuild(&s, &snap);
        assert!(list.selected(NAME_COMPONENTS));
        assert_eq!(list.row(NAME_FIRST).unwrap().key, Some(NameKey::Cpu));
        assert_eq!(list.row(NAME_FIRST + 5).unwrap().key, Some(NameKey::Cooler));
        assert!(!list.visible(NAME_LAST));
        assert!(!list.enabled(RESET_NAMES, &s));
        assert!(list.row(NAME_FIRST - 1).is_none() && list.row(NAME_LAST + 1).is_none());

        list.tab = NAME_DISKS;
        snap.disks = (0..=ROWS).map(drive).collect();
        list.rebuild(&s, &snap);
        assert!(list.selected(NAME_DISKS) && !list.selected(NAME_COMPONENTS));
        assert_eq!(list.pages(), 2);
        assert!(list.visible(NAME_PREV) && !list.enabled(NAME_PREV, &s));
        assert!(list.visible(NAME_NEXT) && list.enabled(NAME_NEXT, &s));
        list.page = 1;
        assert_eq!(
            list.row(NAME_FIRST).unwrap().key,
            Some(NameKey::Disk(snap.disk_key(ROWS).unwrap().clone()))
        );
        assert!(!list.visible(NAME_FIRST + 1));
        assert!(list.enabled(NAME_PREV, &s) && !list.enabled(NAME_NEXT, &s));
        snap.disks.pop();
        list.rebuild(&s, &snap);
        assert_eq!((list.page, list.pages()), (0, 1));
        assert!(!list.visible(NAME_PREV) && !list.visible(NAME_NEXT));
        assert!(list.visible(NAME_LAST));
        snap.disks.clear();
        list.rebuild(&s, &snap);
        assert_eq!((list.page, list.pages()), (0, 0));
        assert!(!list.visible(NAME_FIRST) && !list.enabled(NAME_NEXT, &s));
    }

    #[test]
    fn anonymous_and_duplicate_keys_never_inherit_a_saved_disk_name() {
        let mut s = Settings::default();
        let mut list = NameList {
            tab: NAME_DISKS,
            ..Default::default()
        };
        let mut snap = Snapshot {
            disks: vec![drive(1), drive(1), DiskDetail::default()],
            ..Default::default()
        };
        let disk = snap.disks[0].key.clone().unwrap();
        s.names.set(NameKey::Disk(disk), "系统盘", &snap);
        list.rebuild(&s, &snap);
        for id in NAME_FIRST..NAME_FIRST + 3 {
            let row = list.row(id).unwrap();
            assert!(row.key.is_none() && !row.custom);
            assert!(!list.enabled(id, &s));
        }
        snap.disks.remove(1);
        list.rebuild(&s, &snap);
        assert_eq!(list.row(NAME_FIRST).unwrap().title, "系统盘");
        assert!(list.enabled(NAME_FIRST, &s));
    }

    #[test]
    fn renaming_across_a_disconnect_does_not_follow_the_row_or_slot() {
        let mut s = Settings::default();
        let mut list = NameList {
            tab: NAME_DISKS,
            ..Default::default()
        };
        let mut snap = Snapshot {
            disks: vec![drive(1), drive(2)],
            ..Default::default()
        };
        let first = snap.disk_key(0).unwrap().clone();
        s.dynamics.place_disk(first.clone(), Some(0));
        s.names.set(NameKey::Disk(first.clone()), "系统盘", &snap);
        list.rebuild(&s, &snap);
        let editing = list.row(NAME_FIRST).unwrap().key.clone().unwrap();
        snap.disks.remove(0);
        s.dynamics
            .place_disk(snap.disk_key(0).unwrap().clone(), Some(0));
        s.names.set(editing.clone(), "资料盘", &snap);
        list.rebuild(&s, &snap);
        let replacement = list.row(NAME_FIRST).unwrap();
        assert_eq!(replacement.category, "M2_1");
        assert!(!replacement.custom);
        let offline = list.row(NAME_FIRST + 1).unwrap();
        assert_eq!(offline.key.as_ref(), Some(&editing));
        assert_eq!(offline.title, "资料盘");
        assert!(list.enabled(NAME_FIRST + 1, &s) && list.enabled(RESET_NAMES, &s));
        snap.disks.push(drive(1));
        s.dynamics.place_disk(first, Some(3));
        list.rebuild(&s, &snap);
        assert!(!list.row(NAME_FIRST).unwrap().custom);
        assert_eq!(list.row(NAME_FIRST + 1).unwrap().title, "资料盘");
        assert_eq!(list.row(NAME_FIRST + 1).unwrap().category, "M2_4");
        snap.disks.reverse();
        list.rebuild(&s, &snap);
        assert_eq!(list.row(NAME_FIRST).unwrap().category, "M2_4");
        assert_eq!(list.row(NAME_FIRST).unwrap().title, "资料盘");
        assert!(!list.row(NAME_FIRST + 1).unwrap().custom);
        assert!(!list.visible(NAME_FIRST + 2));
    }

    #[test]
    fn fan_rows_use_mount_order_even_when_the_middle_position_is_unavailable() {
        let mut list = NameList {
            tab: NAME_FANS,
            ..Default::default()
        };
        let mut s = Settings::default();
        let snap = Snapshot::default();
        s.names.set(NameKey::CpuFan, "塔扇", &snap);
        for slot in FanSlot::ORDER {
            s.names
                .set(NameKey::Fan(slot), &format!("我的{}", slot.name()), &snap);
        }
        for size in [SideSize::Mm120, SideSize::Mm140, SideSize::Mm120] {
            s.dynamics.fans.side = size;
            list.rebuild(&s, &snap);
            assert_eq!(list.row(NAME_FIRST).unwrap().title, "塔扇");
            for (i, slot) in FanSlot::ORDER.into_iter().enumerate() {
                let row = list.row(NAME_FIRST + 1 + i).unwrap();
                assert_eq!(row.key, Some(NameKey::Fan(slot)));
                assert_eq!(row.title, format!("我的{}", slot.name()));
                if s.dynamics.fans.installed(slot) {
                    assert!(
                        row.detail
                            .contains(&format!("{} mm", s.dynamics.fans.diameter(slot)))
                    );
                }
            }
        }
    }
}
