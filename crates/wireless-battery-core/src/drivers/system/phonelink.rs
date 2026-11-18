//! Read only the name and battery tooltip from Phone Link's local Adaptive Card.
//! Notification bodies and other card content are never included in output.
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use serde_json::Value;
use std::{fs::File, io::Read, time::SystemTime};
const MAX_SIZE: u64 = 4 * 1024 * 1024;
fn battery(value: &Value) -> Option<u8> {
    match value {
        Value::Object(obj) => {
            // Do not scan notification text for battery-shaped strings.
            if let Some(tooltip) = obj.get("tooltip").and_then(Value::as_str)
                && let Some(s) = tooltip
                    .strip_prefix("Battery ")
                    .and_then(|s| s.strip_suffix("% remaining"))
                && let Ok(p) = s.parse::<u8>()
                && p <= 100
            {
                return Some(p);
            }
            obj.values().find_map(battery)
        }
        Value::Array(items) => items.iter().find_map(battery),
        _ => None,
    }
}
pub fn parse(bytes: &[u8], age_secs: u64) -> Option<DeviceStatus> {
    if bytes.is_empty() || bytes.len() as u64 >= MAX_SIZE {
        return None;
    }
    let root: Value = serde_json::from_slice(bytes).ok()?;
    let name = root
        .get("speak")?
        .as_str()?
        .strip_suffix(" - Connected to your PC")?;
    if name.is_empty() {
        return None;
    }
    let mut s = DeviceStatus::new("phonelink", name, DeviceKind::Phone);
    s.percent = Some(battery(&root)?);
    s.via = "Phone Link".into();
    s.asleep = age_secs > 10800;
    Some(s)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let path = std::path::PathBuf::from(base).join(
        "Packages/Microsoft.YourPhone_8wekyb3d8bbwe/LocalState/StartMenu/StartMenuCompanion.json",
    );
    let Ok(file) = File::open(path) else {
        return;
    };
    let Ok(meta) = file.metadata() else {
        return;
    };
    if meta.len() >= MAX_SIZE {
        return;
    }
    let age = meta
        .modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .map_or(0, |d| d.as_secs());
    let mut bytes = Vec::new();
    if file.take(MAX_SIZE).read_to_end(&mut bytes).is_err() {
        return;
    }
    if let Some(s) = parse(&bytes, age) {
        ctx.out.push(s);
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn card_is_strict_unicode_and_stale() {
        let card=br#"{"speak":"\u0422\u0435\u043b\u0435\u0444\u043e\u043d - Connected to your PC","body":[{"tooltip":"Battery 42% remaining"}]}"#;
        let s = parse(card, 10801).unwrap();
        assert_eq!(s.name, "Телефон");
        assert_eq!(s.percent, Some(42));
        assert!(s.asleep);
    }
    #[test]
    fn notification_cannot_spoof_battery() {
        assert!(
            parse(
                br#"{"speak":"Phone - Connected to your PC","text":"Battery 99% remaining"}"#,
                0
            )
            .is_none()
        );
    }
    #[test]
    fn reject_disconnected_invalid_and_out_of_range() {
        for s in [
            r#"{"speak":"Phone - Disconnected","tooltip":"Battery 42% remaining"}"#,
            r#"{"speak":"Phone - Connected to your PC","tooltip":"Battery 101% remaining"}"#,
            "{}",
            "{bad",
        ] {
            assert!(parse(s.as_bytes(), 0).is_none());
        }
    }
}
