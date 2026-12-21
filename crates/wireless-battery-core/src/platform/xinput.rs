//! Precise Windows.Gaming.Input reports followed by coarse XInput battery fallback.
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::clamp100,
};
use windows::{Gaming::Input::RawGameController, System::Power::BatteryStatus};
use windows_sys::Win32::{Foundation::ERROR_SUCCESS, UI::Input::XboxController::*};
fn precise(ctx: &mut PollContext<'_>) -> (usize, usize) {
    let Ok(mut controllers) = RawGameController::RawGameControllers() else {
        return (0, 0);
    };
    if !ctx.memory.numbers.contains_key("wgi:initialized") {
        ctx.memory.numbers.insert("wgi:initialized".into(), 1);
        std::thread::sleep(std::time::Duration::from_millis(300));
        if let Ok(c) = RawGameController::RawGameControllers() {
            controllers = c;
        }
    }
    let mut count = 0;
    let mut third = 0;
    for index in 0..controllers.Size().unwrap_or(0) {
        let Ok(controller) = controllers.GetAt(index) else {
            continue;
        };
        let Ok(vid) = controller.HardwareVendorId() else {
            continue;
        };
        if !matches!(vid, 0x045e | 0x3537) {
            continue;
        }
        let pid = controller.HardwareProductId().unwrap_or(0);
        if ctx.ignored.contains(&(vid, pid)) {
            continue;
        }
        let Ok(report) = controller.TryGetBatteryReport() else {
            continue;
        };
        let Ok(full) = report
            .FullChargeCapacityInMilliwattHours()
            .and_then(|r| r.Value())
        else {
            continue;
        };
        let Ok(rem) = report
            .RemainingCapacityInMilliwattHours()
            .and_then(|r| r.Value())
        else {
            continue;
        };
        let state = report.Status().unwrap_or(BatteryStatus::NotPresent);
        if full <= 0 || rem < 0 || state == BatteryStatus::NotPresent {
            continue;
        }
        let name = if vid == 0x3537 {
            "GameSir controller".into()
        } else {
            controller
                .DisplayName()
                .map(|s| s.to_string_lossy())
                .unwrap_or_else(|_| "Xbox controller".into())
        };
        let identity = controller
            .NonRoamableId()
            .map(|s| s.to_string_lossy())
            .unwrap_or_else(|_| format!("{pid:04X}:{index}"));
        let mut s = DeviceStatus::new(format!("xbox:{identity}"), name, DeviceKind::Gamepad);
        s.via = "Xbox Wireless / Bluetooth".into();
        s.percent = Some(clamp100(
            (i64::from(rem) * 100 / i64::from(full)).min(100) as i32
        ));
        s.charging = state == BatteryStatus::Charging;
        ctx.add(s, vid, pid);
        count += 1;
        if vid != 0x045e {
            third += 1;
        }
    }
    (count, third)
}
fn battery(user: u32, kind: u8) -> Option<XINPUT_BATTERY_INFORMATION> {
    let mut b = XINPUT_BATTERY_INFORMATION::default();
    if unsafe { XInputGetBatteryInformation(user, kind, &mut b) } != ERROR_SUCCESS
        || matches!(
            b.BatteryType,
            BATTERY_TYPE_DISCONNECTED | BATTERY_TYPE_WIRED
        )
    {
        None
    } else {
        Some(b)
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let bt_xbox = ctx
        .out
        .iter()
        .any(|s| s.via == "Bluetooth" && s.name.contains("Xbox"));
    let (precise, third) = if bt_xbox { (0, 0) } else { precise(ctx) };
    for user in 0..4 {
        let mut state = XINPUT_STATE::default();
        if unsafe { XInputGetState(user, &mut state) } != ERROR_SUCCESS {
            continue;
        }
        let pad = battery(user, BATTERY_DEVTYPE_GAMEPAD);
        for kind in [BATTERY_DEVTYPE_GAMEPAD, BATTERY_DEVTYPE_HEADSET] {
            let gamepad = kind == BATTERY_DEVTYPE_GAMEPAD;
            if gamepad && (bt_xbox || precise > 0) || !gamepad && precise > 0 && third == precise {
                continue;
            }
            let Some(b) = (if gamepad { pad } else { battery(user, kind) }) else {
                continue;
            };
            if !gamepad
                && (b.BatteryType == BATTERY_TYPE_UNKNOWN
                    || pad.is_some_and(|p| {
                        p.BatteryType == b.BatteryType && p.BatteryLevel == b.BatteryLevel
                    }))
            {
                continue;
            }
            let mut s = DeviceStatus::new(
                format!("xinput:{user}:{kind}"),
                if gamepad {
                    format!("Xbox controller {}", user + 1)
                } else {
                    "Xbox headset".into()
                },
                if gamepad {
                    DeviceKind::Gamepad
                } else {
                    DeviceKind::Headset
                },
            );
            s.via = "Xbox Wireless".into();
            let (percent, label) = match b.BatteryLevel {
                BATTERY_LEVEL_EMPTY => (5, "Empty"),
                BATTERY_LEVEL_LOW => (25, "Low"),
                BATTERY_LEVEL_MEDIUM => (60, "Medium"),
                _ => (100, "Full"),
            };
            s.percent = Some(percent);
            s.level_text = label.into();
            ctx.out.push(s);
        }
    }
}
