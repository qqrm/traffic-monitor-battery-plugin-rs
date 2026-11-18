//! JSON output from the optional upstream HeadsetControl helper.
use crate::device::{DeviceKind, DeviceStatus};
use serde_json::Value;
pub fn parse(text: &[u8]) -> Vec<(u16, u16, DeviceStatus)> {
    if text.len() > 1024 * 1024 {
        return Vec::new();
    }
    let Some(start) = text.iter().position(|&v| v == b'{') else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_slice::<Value>(&text[start..]) else {
        return Vec::new();
    };
    let Some(devices) = root.get("devices").and_then(Value::as_array) else {
        return Vec::new();
    };
    devices
        .iter()
        .filter_map(|d| {
            let vid =
                u16::from_str_radix(d.get("id_vendor")?.as_str()?.trim_start_matches("0x"), 16)
                    .ok()?;
            let pid =
                u16::from_str_radix(d.get("id_product")?.as_str()?.trim_start_matches("0x"), 16)
                    .ok()?;
            let battery = d.get("battery")?.as_object()?;
            let state = battery.get("status").and_then(Value::as_str).unwrap_or("");
            let mut s = DeviceStatus::new(
                format!("hsc:{vid:04X}:{pid:04X}"),
                d.get("device")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Headset"),
                DeviceKind::Headset,
            );
            s.via = "HeadsetControl".into();
            s.vid = vid;
            s.charging = state == "BATTERY_CHARGING";
            s.connected = matches!(state, "BATTERY_AVAILABLE" | "BATTERY_CHARGING");
            if s.connected {
                s.percent = battery
                    .get("level")
                    .and_then(Value::as_f64)
                    .filter(|v| *v >= 0. && v.is_finite())
                    .map(|v| v.min(100.) as u8);
            }
            Some((vid, pid, s))
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_ids_and_states() {
        let s=parse(br#"{"devices":[{"id_vendor":"046d","id_product":"0a87","device":"G935","battery":{"status":"BATTERY_CHARGING","level":75}},{"id_vendor":"10000","id_product":"1","battery":{}},{"id_vendor":"1532","id_product":"1","battery":{"status":"BATTERY_UNAVAILABLE","level":0}}]}"#);
        assert_eq!(s.len(), 2);
        assert!(s[0].2.charging);
        assert_eq!(s[0].2.percent, Some(75));
        assert!(!s[1].2.connected);
        assert_eq!(s[1].2.percent, None);
    }
    #[test]
    fn reject_trailing_junk() {
        assert!(parse(b"{\"devices\":[]} bad").is_empty());
    }
}
