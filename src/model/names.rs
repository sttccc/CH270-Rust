//! Display names are independent of sensor point aliases, polling and USB output.
use super::{Deserialize, DiskKey, FanSlot, Hardware, Serialize, Snapshot, Source};
use std::collections::HashSet;

/// Fans follow the physical mounting position, drives follow their device key.
/// Components with one position in the model keep their name across providers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameKey {
    Cpu,
    Gpu,
    Board,
    Memory,
    Psu,
    Cooler,
    CpuFan,
    Fan(FanSlot),
    Disk(DiskKey),
}

impl NameKey {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Gpu => "显卡",
            Self::Board => "主板",
            Self::Memory => "内存",
            Self::Psu => "电源",
            Self::Cooler => "CPU 散热器",
            Self::CpuFan => "CPU 风扇",
            Self::Fan(slot) => slot.name(),
            Self::Disk(_) => "硬盘",
        }
    }

    pub fn original<'a>(&'a self, snapshot: &'a Snapshot) -> &'a str {
        self.model(snapshot).unwrap_or_else(|| match self {
            Self::Cpu => "CPU 处理器",
            Self::Gpu => "GPU 显卡",
            Self::Memory => "系统物理内存",
            Self::Disk(key) => &key.name,
            _ => self.label(),
        })
    }

    fn valid(&self) -> bool {
        !matches!(self, Self::Disk(disk) if !disk.valid())
    }

    fn group(&self) -> Option<Hardware> {
        match self {
            Self::Cpu => Some(Hardware::Cpu),
            Self::Gpu => Some(Hardware::Gpu),
            Self::Board => Some(Hardware::Board),
            _ => None,
        }
    }

    fn model<'a>(&self, snapshot: &'a Snapshot) -> Option<&'a str> {
        let model = match self {
            Self::Cpu => snapshot.cpu_detail.name.trim(),
            Self::Gpu => snapshot.gpu_detail.name.trim(),
            Self::Board => snapshot.board.name.trim(),
            _ => return None,
        };
        valid_text(model, 128).then_some(model)
    }

    fn observed<'a>(&self, snapshot: &'a Snapshot) -> Option<(Source, &'a str)> {
        let group = self.group()?;
        let source = snapshot.group(group).source?;
        (source != Source::Auto && group.supports(source))
            .then_some((source, self.model(snapshot)?))
    }
}

fn valid_text(text: &str, limit: usize) -> bool {
    !text.is_empty()
        && text == text.trim()
        && text.chars().count() <= limit
        && !text.chars().any(char::is_control)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    key: NameKey,
    value: String,
    // Different providers often report different names for the same device.
    #[serde(skip_serializing_if = "Option::is_none")]
    observed: Option<(Source, String)>,
}

/// A short list preserves structured keys and user order in settings.json.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HardwareNames(Vec<Entry>);

impl HardwareNames {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn disk_keys(&self) -> impl Iterator<Item = &DiskKey> {
        self.0.iter().filter_map(|entry| match &entry.key {
            NameKey::Disk(disk) => Some(disk),
            _ => None,
        })
    }

    pub fn get(&self, key: &NameKey) -> Option<&str> {
        self.0
            .iter()
            .find(|e| e.key == *key)
            .map(|e| e.value.as_str())
    }

    /// Skip transient or cross-provider differences. Saving the name again
    /// acknowledges the detected model without modifying any sensor identity.
    pub fn changed(&self, key: &NameKey, snapshot: &Snapshot) -> bool {
        let Some((saved_source, saved)) = self
            .0
            .iter()
            .find(|e| e.key == *key)
            .and_then(|e| e.observed.as_ref())
        else {
            return false;
        };
        key.observed(snapshot).is_some_and(|(source, model)| {
            source == *saved_source && !model.eq_ignore_ascii_case(saved)
        })
    }

    pub fn set(&mut self, key: NameKey, value: &str, snapshot: &Snapshot) {
        if !key.valid() || value.chars().any(char::is_control) {
            return;
        }
        let value = value.trim();
        if value.is_empty() {
            self.0.retain(|entry| entry.key != key);
            return;
        }
        if !valid_text(value, 30) {
            return;
        }
        let observed = key
            .observed(snapshot)
            .map(|(source, name)| (source, name.to_owned()));
        if let Some(entry) = self.0.iter_mut().find(|e| e.key == key) {
            value.clone_into(&mut entry.value);
            if observed.is_some() {
                entry.observed = observed;
            }
        } else {
            self.0.push(Entry {
                key,
                value: value.into(),
                observed,
            });
        }
    }

    pub(super) fn valid(&self) -> bool {
        let mut seen = HashSet::new();
        self.0.iter().all(|e| {
            e.key.valid()
                && seen.insert(&e.key)
                && valid_text(&e.value, 30)
                && e.observed.as_ref().is_none_or(|(source, model)| {
                    *source != Source::Auto
                        && e.key.group().is_some_and(|h| h.supports(*source))
                        && valid_text(model, 128)
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiskDetail, Settings, SideSize};

    #[test]
    fn names_are_optional_and_independent_of_sensor_aliases() {
        let old = Settings::decode(br#"{"sensors":{"aliases":{"p1":"Tctl"}}}"#).unwrap();
        assert!(old.names.is_empty());
        let mut s = old.clone();
        let snap = Snapshot::default();
        for (key, original) in [
            (NameKey::Cpu, "CPU 处理器"),
            (NameKey::Gpu, "GPU 显卡"),
            (NameKey::Board, "主板"),
            (NameKey::Memory, "系统物理内存"),
            (NameKey::Cooler, "CPU 散热器"),
            (NameKey::Psu, "电源"),
            (NameKey::CpuFan, "CPU 风扇"),
        ] {
            assert_eq!(key.original(&snap), original);
            let display = format!("我的{original}");
            s.names.set(key.clone(), &display, &snap);
            assert_eq!(s.names.get(&key), Some(display.as_str()));
        }
        assert_eq!(
            s,
            Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap()
        );
        s.names = HardwareNames::default();
        assert_eq!(s, old);
    }

    #[test]
    fn model_changes_require_a_reading_from_the_original_provider() {
        let mut names = HardwareNames::default();
        let key = NameKey::Gpu;
        let mut snap = Snapshot::default();
        let i = Hardware::Gpu as usize;
        snap.groups[i].source = Some(Source::Nvml);
        snap.gpu_detail.name = "GPU A".into();
        names.set(key.clone(), "显卡一", &snap);
        names = serde_json::from_slice(&serde_json::to_vec(&names).unwrap()).unwrap();
        assert!(names.valid());
        assert_eq!(key.original(&snap), "GPU A");
        snap.gpu_detail.name = " gpu a ".into();
        assert!(!names.changed(&key, &snap));
        snap.gpu_detail.name.clear();
        assert!(!names.changed(&key, &snap));
        names.set(key.clone(), "显卡一", &snap);
        snap.gpu_detail.name = "GPU B".into();
        snap.groups[i].source = Some(Source::Hwinfo);
        assert!(!names.changed(&key, &snap));
        assert_eq!(names.get(&key), Some("显卡一"));
        snap.groups[i].source = Some(Source::Nvml);
        assert!(names.changed(&key, &snap));
        names.set(key.clone(), "显卡一", &snap);
        assert!(!names.changed(&key, &snap));
        names.set(key, "  ", &snap);
        assert!(names.is_empty());
    }

    #[test]
    fn fan_names_stay_at_the_mount_and_drive_names_follow_the_device() {
        let mut s = Settings::default();
        let mut snap = Snapshot::default();
        let middle = NameKey::Fan(FanSlot::SideMiddle);
        s.names.set(middle.clone(), "侧面进风", &snap);
        s.dynamics
            .set_header(FanSlot::SideMiddle, Some("System 1".into()));
        s.dynamics.fans.side = SideSize::Mm140;
        assert_eq!(s.names.get(&middle), Some("侧面进风"));
        let drive = |id: &str| DiskKey {
            name: "SSD".into(),
            instance: Some(id.repeat(64)),
        };
        let (a, b) = (drive("a"), drive("b"));
        s.dynamics.place_disk(a.clone(), Some(0));
        s.names.set(NameKey::Disk(a.clone()), "系统盘", &snap);
        s.names.set(NameKey::Disk(b.clone()), "资料盘", &snap);
        s.dynamics.place_disk(a.clone(), Some(3));
        let s = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s.names.disk_keys().collect::<Vec<_>>(), [&a, &b]);
        for key in [b, a] {
            snap.disks.push(DiskDetail {
                key: Some(key),
                ..Default::default()
            });
        }
        let current = |i| NameKey::Disk(snap.disk_key(i).unwrap().clone());
        assert_eq!(s.names.get(&current(0)), Some("资料盘"));
        assert_eq!(s.names.get(&current(1)), Some("系统盘"));
        assert_eq!(s.names.get(&middle), Some("侧面进风"));
    }

    #[test]
    fn invalid_or_duplicate_names_cannot_replace_valid_settings() {
        let mut s = Settings::default();
        let snap = Snapshot::default();
        let key = NameKey::Psu;
        let display = "🌡".repeat(30);
        s.names.set(key.clone(), &format!(" {display} "), &snap);
        s.names.set(key.clone(), &"测".repeat(31), &snap);
        s.names.set(key.clone(), "错\n误", &snap);
        assert_eq!(s.names.get(&key), Some(display.as_str()));
        for invalid in [
            r#"{"names":[{"key":"cpu","value":" "}]}"#,
            r#"{"names":[{"key":"gpu","value":"A"},{"key":"gpu","value":"B"}]}"#,
            r#"{"names":[{"key":{"disk":{"name":"D","instance":"?"}},"value":"D"}]}"#,
            r#"{"names":[{"key":{"fan":"unknown"},"value":"Fan"}]}"#,
            r#"{"names":[{"key":"cpu","value":"CPU","observed":["nvml","GPU"]}]}"#,
        ] {
            assert!(Settings::decode(invalid.as_bytes()).is_err(), "{invalid}");
        }
    }
}
