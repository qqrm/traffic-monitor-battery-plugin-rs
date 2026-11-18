//! ATK N9 Pro/Ultra read-only status and battery requests on the USB virtual COM port.
use super::{
    from_wide,
    hid::{DeviceInfo, Handle},
    wide,
};
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::{Communication::*, DeviceAndDriverInstallation::*},
        Foundation::*,
        Storage::FileSystem::*,
        System::Registry::*,
    },
    core::GUID,
};
const PORTS: GUID = GUID::from_u128(0x4d36e978_e325_11ce_bfc1_08002be10318);
const MODELS: &[(u16, &str, bool)] = &[
    (0x11cb, "ATK N9 Pro", false),
    (0x11ca, "ATK N9 Pro", true),
    (0x1204, "ATK N9 Ultra", false),
    (0x1203, "ATK N9 Ultra", true),
];
fn command(handle: &Handle, sub: u8) -> Option<Vec<u8>> {
    let mut frame = [0u8; 64];
    frame[..3].copy_from_slice(&[2, 0, sub]);
    let mut count = 0;
    if unsafe { WriteFile(handle.0, frame.as_ptr(), 64, &mut count, null_mut()) } == 0
        || count != 64
    {
        return None;
    }
    let deadline = Instant::now() + Duration::from_millis(800);
    let mut buf = Vec::new();
    while Instant::now() < deadline {
        let mut chunk = [0u8; 128];
        if unsafe { ReadFile(handle.0, chunk.as_mut_ptr(), 128, &mut count, null_mut()) } == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..(count as usize).min(chunk.len())]);
        while buf.len() >= 64 {
            if buf[1] == 0 && buf[2] == sub {
                return Some(buf[3..64].to_vec());
            }
            buf.drain(..64);
        }
    }
    None
}
fn read_port(name: &str, model: (u16, &str, bool)) -> Option<DeviceStatus> {
    let handle = Handle::new(unsafe {
        CreateFileW(
            wide(&format!(r"\\.\{name}")).as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    })
    .ok()?;
    let mut dcb = DCB {
        DCBlength: size_of::<DCB>() as u32,
        ..Default::default()
    };
    if unsafe { GetCommState(handle.0, &mut dcb) } == 0 {
        return None;
    }
    dcb.BaudRate = 9600;
    dcb.ByteSize = 8;
    dcb.Parity = NOPARITY;
    dcb.StopBits = ONESTOPBIT;
    // DCB bitfield: fBinary=1, fDtrControl=ENABLE, fRtsControl=ENABLE, no flow control.
    dcb._bitfield = 1 | (1 << 4) | (1 << 12);
    let timeouts = COMMTIMEOUTS {
        ReadIntervalTimeout: 50,
        ReadTotalTimeoutConstant: 300,
        WriteTotalTimeoutConstant: 300,
        ..Default::default()
    };
    if unsafe { SetCommState(handle.0, &dcb) } == 0
        || unsafe { SetCommTimeouts(handle.0, &timeouts) } == 0
    {
        return None;
    }
    unsafe {
        PurgeComm(handle.0, PURGE_RXCLEAR | PURGE_TXCLEAR);
    }
    let status = command(&handle, 4)?;
    let mut s = DeviceStatus::new(
        format!("atk-serial:{:04X}", model.0),
        model.1,
        DeviceKind::Headset,
    );
    s.connected = status.get(1) == Some(&1);
    s.via = if model.2 {
        "USB cable"
    } else {
        "2.4 GHz receiver"
    }
    .into();
    if s.connected
        && let Some(b) = command(&handle, 3).and_then(|d| d.get(1).copied())
    {
        s.percent = Some((b & 0x7f).min(100));
        s.charging = b & 0x80 != 0;
    }
    Some(s)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let Ok(info) =
        DeviceInfo::new(unsafe { SetupDiGetClassDevsW(&PORTS, null(), null_mut(), DIGCF_PRESENT) })
    else {
        return;
    };
    for index in 0.. {
        let mut dd = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInfo(info.0, index, &mut dd) } == 0 {
            break;
        }
        let mut id = [0u16; 512];
        if unsafe { SetupDiGetDeviceInstanceIdW(info.0, &dd, id.as_mut_ptr(), 512, null_mut()) }
            == 0
        {
            continue;
        }
        let id = from_wide(&id).to_ascii_uppercase();
        let Some(&model) = MODELS
            .iter()
            .find(|m| id.contains(&format!("VID_373B&PID_{:04X}", m.0)))
        else {
            continue;
        };
        if ctx.is_claimed(0x373b, model.0) || ctx.ignored.contains(&(0x373b, model.0)) {
            continue;
        }
        let key =
            unsafe { SetupDiOpenDevRegKey(info.0, &dd, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ) };
        if key == INVALID_HANDLE_VALUE {
            continue;
        }
        let mut name = [0u16; 32];
        let mut len = (size_of_val(&name) - 2) as u32;
        let mut kind = 0;
        let ok = unsafe {
            RegQueryValueExW(
                key,
                wide("PortName").as_ptr(),
                null(),
                &mut kind,
                name.as_mut_ptr().cast(),
                &mut len,
            )
        } == ERROR_SUCCESS
            && kind == REG_SZ;
        unsafe {
            RegCloseKey(key);
        }
        if ok && let Some(s) = read_port(&from_wide(&name), model) {
            ctx.add(s, 0x373b, model.0);
        }
    }
}
