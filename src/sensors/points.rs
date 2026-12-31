//! Current, unit-normalized readings for the sensor manager. Keep original
//! channel identities separate from translated display names and user aliases.
use super::Device;
use crate::model::{Hardware, Kind, Point};
use std::collections::HashMap;

// A malformed shared mapping can contain 32K records. Bound each group
// separately so a large CPU cannot hide the board or its fan headers.
const PER_GROUP: usize = 512;

#[derive(Default)]
pub(crate) struct Points {
    rows: Vec<Point>,
    counts: [usize; 6],
    fan_ids: HashMap<String, usize>,
}

fn valid(kind: Kind, value: f64) -> bool {
    match kind {
        Kind::Temperature => (-50.0..=150.0).contains(&value),
        Kind::Power => (0.0..=1500.0).contains(&value),
        Kind::Load | Kind::Health => (0.0..=100.0).contains(&value),
        Kind::Clock => (0.0..=50_000.0).contains(&value),
        Kind::Voltage => (-24.0..=24.0).contains(&value),
        Kind::Fan => crate::model::four_digits(value).is_some(),
        Kind::Throughput => (0.0..=1e7).contains(&value),
        Kind::Data | Kind::SmallData => (0.0..1e15).contains(&value),
    }
}

pub(super) fn safe_label(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 128
        && !name.chars().any(char::is_control)
        && !name.contains('\\')
}

impl Points {
    // Check before generating disambiguation suffixes in Snapshot.fans.
    pub(super) fn fans_full(&mut self, headers: usize) -> bool {
        if headers < PER_GROUP {
            return false;
        }
        self.counts[Hardware::Fans as usize] = PER_GROUP + 1;
        true
    }

    // The source is added by the router. IDs survive reordering, a rename in
    // the UI, and a temporarily missing *different* sensor. Never persist a
    // physical drive path, serial, row number or the measured value.
    fn push(
        &mut self,
        group: Hardware,
        device: &str,
        instance: Option<&str>,
        kind: Kind,
        name: &str,
        value: f64,
    ) -> Option<usize> {
        let name = name.trim();
        let device = device.trim();
        if !valid(kind, value) || !safe_label(device) || !safe_label(name) {
            return None;
        }
        let count = &mut self.counts[group as usize];
        *count += 1;
        if *count > PER_GROUP {
            return None;
        }
        let key = format!(
            "{group:?}\0{kind:?}\0{device}\0{}\0{name}",
            instance.unwrap_or_default()
        );
        let id = if key.contains('\u{fffd}') || instance.is_some_and(|i| i.contains('\0')) {
            String::new()
        } else {
            crate::runtime::sha256(key.as_bytes()).unwrap_or_default()
        };
        let index = self.rows.len();
        self.rows.push(Point {
            hardware: group,
            device: device.to_owned(),
            name: name.to_owned(),
            kind,
            value,
            id,
        });
        Some(index)
    }

    pub(crate) fn vendor(&mut self, group: Hardware, kind: Kind, label: &str, value: f64) {
        self.push(group, group.label(), None, kind, label, value);
    }

    pub(super) fn fan(&mut self, d: &Device, raw: &str, key: &str, speed: u16) {
        let Some(i) = self.push(Hardware::Fans, &d.name, None, Kind::Fan, raw, speed.into()) else {
            return;
        };
        // Route fan selections by the same header name as Snapshot.fans.
        // Header #2 may become #1 next boot. Neither is safe to pin.
        self.rows[i].name = key.to_owned();
        if let Some(previous) = self.fan_ids.insert(super::fan_name(raw.trim()), i) {
            self.rows[previous].id.clear();
            self.rows[i].id.clear();
        }
    }

    pub(super) fn device(&mut self, d: &Device, hardware: Hardware, ambiguous: bool) {
        if hardware == Hardware::Memory && d.name.to_ascii_lowercase().contains("virtual") {
            return;
        }
        for (ty, label, raw) in &d.readings {
            // Set points, thermal headroom and rated limits aren't live values.
            if matches!(
                ty.as_str(),
                "Temperature" | "Power" | "Clock" | "Voltage" | "Load"
            ) {
                let lower = label.to_ascii_lowercase();
                if [
                    "warning",
                    "critical",
                    "threshold",
                    "limit",
                    "distance to",
                    "target",
                    "tjmax",
                ]
                .iter()
                .any(|term| lower.contains(term))
                {
                    continue;
                }
            }
            let (kind, value) = match ty.as_str() {
                "Temperature" => (Kind::Temperature, *raw),
                "Voltage" => (Kind::Voltage, *raw),
                "Power" => (Kind::Power, *raw),
                "Load" => (Kind::Load, *raw),
                "Clock" => (Kind::Clock, *raw),
                "Fan" if hardware == Hardware::Gpu => (Kind::Fan, *raw),
                // LHM reports decimal GB for drives, binary GiB for RAM.
                "Data" if hardware == Hardware::Storage => (Kind::Data, raw / 1.073_741_824),
                "Data" => (Kind::Data, *raw),
                "SmallData" => (Kind::SmallData, *raw),
                "Throughput" => (Kind::Throughput, raw / 1_000_000.0),
                "Health" if hardware == Hardware::Storage => (Kind::Health, *raw),
                _ => continue,
            };
            let group = if hardware == Hardware::Board
                && matches!(
                    label.as_str(),
                    "Memory Used"
                        | "Memory Available"
                        | "Memory"
                        | "Physical Memory Load"
                        | "DIMM Temperature"
                        | "Memory Temperature"
                        | "SPD Hub Temperature"
                ) {
                Hardware::Memory
            } else {
                hardware
            };
            if let Some(i) = self.push(group, &d.name, d.instance.as_deref(), kind, label, value)
                && ambiguous
            {
                self.rows[i].id.clear();
            }
        }
    }

    pub(crate) fn finish(mut self) -> Vec<Point> {
        let mut seen = HashMap::new();
        for row in &self.rows {
            *seen.entry(row.id.as_str()).or_insert(0usize) += 1;
        }
        let mut ambiguous = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            // Unknown duplicate rows beyond a truncated group make pinning unsafe.
            if self.counts[row.hardware as usize] > PER_GROUP || seen[row.id.as_str()] > 1 {
                ambiguous.push(index);
            }
        }
        for index in ambiguous {
            self.rows[index].id.clear();
        }
        self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_disables_only_the_ambiguous_group() {
        let mut points = Points::default();
        for i in 0..=PER_GROUP {
            points.vendor(Hardware::Cpu, Kind::Clock, &format!("Core {i}"), 3000.);
        }
        points.vendor(Hardware::Board, Kind::Voltage, "+12V", 12.2);
        points.vendor(Hardware::Board, Kind::Voltage, "+5V", f64::NAN);
        points.vendor(Hardware::Board, Kind::Voltage, r"C:\Device", 5.);
        let rows = points.finish();
        assert_eq!(rows.len(), PER_GROUP + 1);
        assert!(rows[..PER_GROUP].iter().all(|p| p.id.is_empty()));
        assert_eq!(rows[PER_GROUP].id.len(), 64);
    }
}
