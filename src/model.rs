//! Pure presentation state: stable slots, honest unknown/offline states, explicit preview.
use crate::config::{Binding, Config, SLOT_COUNT};
use std::collections::{BTreeMap, BTreeSet};
use wireless_battery::device::{DeviceKind, DeviceStatus};

pub const CONNECTED: u32 = 1;
pub const CHARGING: u32 = 2;
pub const ASLEEP: u32 = 4;
pub const STALE: u32 = 8;
pub const PREVIEW: u32 = 16;
pub const ASSIGNED: u32 = 32;
pub const HIDDEN: u32 = 64;
pub const SHOW_PERCENT: u32 = 128;

#[derive(Clone, Debug)]
struct Reading {
    status: DeviceStatus,
    last_seen_ms: u64,
    present: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotView {
    pub key: String,
    pub name: String,
    pub label: String,
    pub value: String,
    pub percent: Option<u8>,
    pub flags: u32,
    pub kind: u32,
    pub detail: String,
}

impl SlotView {
    /// A taskbar tile exists only for a device with a live, non-stale reading.
    /// Saved bindings are kept in Options even when they are offline/hidden.
    pub fn is_live(&self) -> bool {
        self.flags & ASSIGNED != 0 && self.flags & CONNECTED != 0 && self.flags & HIDDEN == 0
    }
}

#[derive(Clone, Debug)]
pub struct Model {
    pub bindings: Vec<Option<Binding>>,
    readings: BTreeMap<String, Reading>,
    pub revision: u64,
    pub error: String,
    preview: bool,
    show_percent: bool,
    hidden: BTreeSet<String>,
    overflow: usize,
}

impl Model {
    pub fn new(config: &Config) -> Self {
        Self {
            bindings: if config.preview {
                vec![None; SLOT_COUNT]
            } else {
                config.bindings.clone()
            },
            readings: BTreeMap::new(),
            revision: 0,
            error: String::new(),
            preview: config.preview,
            show_percent: config.show_percent,
            hidden: config.hidden_keys.iter().cloned().collect(),
            overflow: 0,
        }
    }

    /// Only a successful discovery result updates liveness. A failed poll is separate.
    pub fn update(&mut self, mut devices: Vec<DeviceStatus>, now_ms: u64) {
        for reading in self.readings.values_mut() {
            reading.present = false;
        }
        devices.sort_by(|left, right| left.key.cmp(&right.key));
        self.overflow = 0;
        for mut status in devices {
            if status.key.is_empty() || status.key.contains('\0') {
                continue;
            }
            // Native parsers are bounded; guard the presentation boundary as well.
            status.percent = status.percent.filter(|percent| *percent <= 100);
            status.name = status.name.replace('\0', "");
            if status.name.is_empty() {
                status.name = kind_label(status.kind).into();
            }
            let slot = self.bindings.iter().position(|binding| {
                binding
                    .as_ref()
                    .is_some_and(|binding| binding.key == status.key)
            });
            let slot = slot.or_else(|| self.bindings.iter().position(Option::is_none));
            let Some(slot) = slot else {
                self.overflow += 1;
                continue;
            };
            if self.bindings[slot].is_none() {
                let same_kind = self
                    .bindings
                    .iter()
                    .flatten()
                    .filter(|binding| binding.kind == status.kind)
                    .count();
                let label = if same_kind == 0 {
                    kind_label(status.kind).to_owned()
                } else {
                    format!("{} {}", kind_label(status.kind), same_kind + 1)
                };
                self.bindings[slot] = Some(Binding {
                    key: status.key.clone(),
                    name: status.name.clone(),
                    label,
                    kind: status.kind,
                });
            }
            self.readings.insert(
                status.key.clone(),
                Reading {
                    status,
                    last_seen_ms: now_ms,
                    present: true,
                },
            );
        }
        self.error.clear();
        self.revision = self.revision.saturating_add(1);
    }

    pub fn set_hidden(&mut self, keys: &[String]) {
        self.hidden = keys.iter().cloned().collect();
        self.revision = self.revision.saturating_add(1);
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.error = message.into();
        for reading in self.readings.values_mut() {
            reading.present = false;
        }
        self.revision = self.revision.saturating_add(1);
    }

    pub fn slots(&self, now_ms: u64, poll_interval_secs: u32) -> [SlotView; SLOT_COUNT] {
        let stale_after = (u64::from(poll_interval_secs) * 2 + 30) * 1000;
        std::array::from_fn(|index| {
            let Some(binding) = &self.bindings[index] else {
                return SlotView {
                    name: format!("Battery {:02}", index + 1),
                    label: format!("BAT {}", index + 1),
                    value: "—".into(),
                    detail: "No device assigned".into(),
                    ..SlotView::default()
                };
            };
            let reading = self.readings.get(&binding.key);
            let stale = reading
                .is_some_and(|reading| now_ms.saturating_sub(reading.last_seen_ms) > stale_after)
                || !self.error.is_empty();
            let connected = reading
                .is_some_and(|reading| reading.present && reading.status.connected)
                && !stale;
            let asleep = connected && reading.is_some_and(|reading| reading.status.asleep);
            let charging = connected && reading.is_some_and(|reading| reading.status.charging);
            let waiting = reading.is_none() && self.revision == 0 && self.error.is_empty();
            let level = reading
                .map(|reading| reading.status.level_text.trim())
                .filter(|level| !level.is_empty());
            let percent = reading
                .and_then(|reading| reading.status.percent)
                .filter(|_| connected && !asleep);
            let mut flags = ASSIGNED;
            if self.show_percent {
                flags |= SHOW_PERCENT;
            }
            if self.hidden.contains(&binding.key) {
                flags |= HIDDEN;
            }
            if connected {
                flags |= CONNECTED;
            }
            if charging {
                flags |= CHARGING;
            }
            if asleep {
                flags |= ASLEEP;
            }
            if stale {
                flags |= STALE;
            }
            if self.preview {
                flags |= PREVIEW;
            }
            let value = if stale {
                "Stale".into()
            } else if waiting {
                "Wait".into()
            } else if !connected {
                "Offline".into()
            } else if asleep {
                "Sleep".into()
            } else if let Some(level) = level {
                // XInput and some HID devices expose tiers, not exact percentages.
                // Their mapped percentage can still drive the host's usage bar.
                if charging {
                    format!("{level} +")
                } else {
                    level.to_owned()
                }
            } else if let Some(percent) = percent {
                if charging {
                    format!("{percent}% +")
                } else {
                    format!("{percent}%")
                }
            } else {
                "—".into()
            };
            let status = if stale {
                "Stale reading"
            } else if waiting {
                "Waiting for the first device scan"
            } else if !connected {
                "Disconnected"
            } else if asleep {
                "Sleeping"
            } else if charging {
                "Charging"
            } else if percent.is_none() && level.is_none() {
                "Battery level unknown"
            } else {
                "Connected"
            };
            let last_known = if !connected || asleep {
                if let Some(level) = level {
                    format!("; last known {level}")
                } else {
                    reading
                        .and_then(|reading| reading.status.percent)
                        .map_or_else(String::new, |percent| format!("; last known {percent}%"))
                }
            } else {
                String::new()
            };
            let protocol_detail = reading.map_or_else(String::new, |reading| {
                let mut text = String::new();
                for detail in [&reading.status.via, &reading.status.detail] {
                    if !detail.trim().is_empty() {
                        text.push_str("; ");
                        text.push_str(detail.trim());
                    }
                }
                text
            });
            SlotView {
                key: binding.key.clone(),
                kind: binding.kind as u32,
                name: format!("Battery {:02} · {}", index + 1, binding.name),
                label: if self.preview {
                    format!("[Demo] {}", binding.label)
                } else {
                    binding.label.clone()
                },
                value: if self.preview {
                    format!("Demo {value}")
                } else {
                    value
                },
                percent,
                flags,
                detail: format!("{}: {status}{last_known}{protocol_detail}", binding.name),
            }
        })
    }

    pub fn tooltip(&self, slots: &[SlotView; SLOT_COUNT]) -> String {
        let mut lines = vec![if self.preview {
            "DEMO — example battery readings; not live device data".to_owned()
        } else {
            "Wireless device batteries".to_owned()
        }];
        for slot in slots.iter().filter(|slot| slot.is_live()) {
            lines.push(format!("{} — {}", slot.detail, slot.value));
        }
        if !slots.iter().any(|slot| slot.is_live()) {
            lines.push(
                if !self.error.is_empty() {
                    "Device scan unavailable"
                } else if self.revision == 0 {
                    "Waiting for the first device scan"
                } else {
                    "No supported wireless devices detected"
                }
                .into(),
            );
        }
        if self.overflow > 0 {
            lines.push(format!("{} additional device(s) exceed the 16 available slots. Reset bindings to reassign unused slots.", self.overflow));
        }
        if !self.error.is_empty() {
            lines.push(format!("Error: {}", self.error));
        }
        lines.join("\n")
    }
}

fn kind_label(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "Mouse",
        DeviceKind::Headset => "Headset",
        DeviceKind::Keyboard => "Keyboard",
        DeviceKind::Gamepad => "Gamepad",
        DeviceKind::Phone => "Phone",
        DeviceKind::Other => "Device",
    }
}

/// Explicit product preview, never mixed into native discovery or persisted bindings.
pub fn preview_devices() -> Vec<DeviceStatus> {
    let fixtures = [
        (
            "preview:01-mouse",
            "Example wireless mouse",
            DeviceKind::Mouse,
            Some(72),
            false,
        ),
        (
            "preview:02-headset",
            "Example wireless headset",
            DeviceKind::Headset,
            Some(12),
            false,
        ),
        (
            "preview:03-gamepad",
            "Example game controller",
            DeviceKind::Gamepad,
            Some(38),
            true,
        ),
        (
            "preview:04-keyboard",
            "Example wireless keyboard",
            DeviceKind::Keyboard,
            None,
            false,
        ),
    ];
    fixtures
        .into_iter()
        .map(|(key, name, kind, percent, charging)| DeviceStatus {
            percent,
            charging,
            via: "Explicit preview".into(),
            ..DeviceStatus::new(key, name, kind)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn device(key: &str, percent: Option<u8>) -> DeviceStatus {
        DeviceStatus {
            percent,
            ..DeviceStatus::new(key, key, DeviceKind::Mouse)
        }
    }

    #[test]
    fn discovery_reordering_and_unplugging_never_move_slots() {
        let mut model = Model::new(&Config::default());
        model.update(vec![device("b", Some(0)), device("a", Some(70))], 1);
        assert_eq!(model.bindings[0].as_ref().unwrap().key, "a");
        model.update(vec![device("b", Some(8))], 2);
        let slots = model.slots(2, 60);
        assert_eq!(slots[0].value, "Offline");
        assert_eq!(slots[1].value, "8%");
        model.update(vec![device("c", Some(90)), device("a", Some(50))], 3);
        assert_eq!(model.bindings[0].as_ref().unwrap().key, "a");
        assert_eq!(model.bindings[1].as_ref().unwrap().key, "b");
        assert_eq!(model.bindings[2].as_ref().unwrap().key, "c");
        assert_eq!(model.slots(3, 60)[0].value, "50%");
    }

    #[test]
    fn offline_and_hidden_bindings_never_reach_the_tooltip() {
        let mut model = Model::new(&Config::default());
        model.update(vec![device("live", Some(64))], 0);
        let slots = model.slots(0, 60);
        assert_eq!(slots.iter().filter(|slot| slot.is_live()).count(), 1);
        assert!(model.tooltip(&slots).contains("live"));

        // Unplugging keeps the slot (and its last-known value) for Options,
        // but it no longer produces a live tile or a tooltip line.
        model.update(Vec::new(), 1);
        let offline = model.slots(1, 60);
        assert_eq!(offline[0].value, "Offline");
        assert_eq!(offline.iter().filter(|slot| slot.is_live()).count(), 0);
        let tooltip = model.tooltip(&offline);
        assert!(tooltip.contains("No supported wireless devices detected"));
        assert!(!tooltip.contains("last known"));

        model.update(vec![device("live", Some(64))], 2);
        model.set_hidden(&["live".into()]);
        let hidden = model.slots(2, 60);
        assert_eq!(hidden.iter().filter(|slot| slot.is_live()).count(), 0);
    }

    #[test]
    fn unknown_zero_charging_and_sleep_are_distinct() {
        let mut model = Model::new(&Config::default());
        let mut asleep = device("c", Some(50));
        asleep.asleep = true;
        let mut charging = device("d", Some(38));
        charging.charging = true;
        model.update(
            vec![device("a", None), device("b", Some(0)), asleep, charging],
            0,
        );
        let slots = model.slots(0, 60);
        assert_eq!(slots[0].value, "—");
        assert_eq!(slots[1].percent, Some(0));
        assert_eq!(slots[1].value, "0%");
        assert_eq!(slots[2].value, "Sleep");
        assert!(slots[2].percent.is_none());
        assert_eq!(slots[3].value, "38% +");
        assert_ne!(slots[3].flags & CHARGING, 0);
    }

    #[test]
    fn failed_and_hung_polls_never_claim_live_percentage() {
        let mut model = Model::new(&Config::default());
        model.update(vec![device("a", Some(72))], 0);
        assert_eq!(model.slots(150_000, 60)[0].percent, Some(72));
        let late = model.slots(150_001, 60);
        assert_eq!(late[0].value, "Stale");
        assert!(late[0].percent.is_none());
        model.fail("HID enumeration failed");
        let slots = model.slots(1, 60);
        assert_eq!(slots[0].value, "Stale");
        assert_eq!(slots[0].flags & CONNECTED, 0);
        assert!(model.tooltip(&slots).contains("HID enumeration failed"));
    }

    #[test]
    fn coarse_battery_tiers_are_not_presented_as_exact_percentages() {
        let mut model = Model::new(&Config::default());
        let mut controller = device("xinput:0:0", Some(60));
        controller.kind = DeviceKind::Gamepad;
        controller.level_text = "Medium".into();
        controller.via = "Xbox Wireless".into();
        model.update(vec![controller], 0);
        let slots = model.slots(0, 60);
        assert_eq!(slots[0].value, "Medium");
        assert_eq!(slots[0].percent, Some(60));
        assert!(model.tooltip(&slots).contains("Xbox Wireless"));
        assert!(!model.tooltip(&slots).contains("60%"));
        model.update(Vec::new(), 1);
        let offline = model.slots(1, 60);
        assert!(offline[0].detail.contains("last known Medium"));
        assert!(offline[0].percent.is_none());
    }

    #[test]
    fn saved_bindings_wait_for_measurement_and_failures_are_not_empty_successes() {
        let mut config = Config::default();
        config.bindings[0] = Some(Binding {
            key: "saved".into(),
            name: "Saved mouse".into(),
            label: "Mouse".into(),
            kind: DeviceKind::Mouse,
        });
        let model = Model::new(&config);
        assert_eq!(model.slots(0, 60)[0].value, "Wait");
        let mut failed = Model::new(&Config::default());
        failed.fail("HID enumeration failed");
        let tooltip = failed.tooltip(&failed.slots(0, 60));
        assert!(tooltip.contains("Device scan unavailable"));
        assert!(!tooltip.contains("No supported wireless devices detected"));
    }

    #[test]
    fn preview_cannot_replace_saved_real_device_bindings() {
        let mut config = Config {
            preview: true,
            ..Config::default()
        };
        config.bindings[0] = Some(Binding {
            key: "real-device".into(),
            name: "Real mouse".into(),
            label: "Mouse".into(),
            kind: DeviceKind::Mouse,
        });
        let mut preview = Model::new(&config);
        preview.update(preview_devices(), 0);
        let slots = preview.slots(0, 60);
        assert!(slots[0].label.starts_with("[Demo]"));
        assert_eq!(slots[0].value, "Demo 72%");
        assert!(preview.tooltip(&slots).contains("not live device data"));
        config.preview = false;
        let real = Model::new(&config);
        assert_eq!(real.bindings[0].as_ref().unwrap().key, "real-device");
        assert!(!real.slots(0, 60)[0].label.contains("Demo"));
    }

    #[test]
    fn slot_limit_is_explicit_and_old_slots_remain_owned() {
        let mut model = Model::new(&Config::default());
        model.update(
            (0..18)
                .map(|index| device(&format!("{index:02}"), Some(10)))
                .collect(),
            0,
        );
        assert_eq!(model.bindings.iter().flatten().count(), SLOT_COUNT);
        assert!(
            model
                .tooltip(&model.slots(0, 60))
                .contains("2 additional device(s)")
        );
        model.update(vec![device("new", Some(80))], 1);
        assert!(
            model
                .tooltip(&model.slots(1, 60))
                .contains("1 additional device(s)")
        );
    }
}
