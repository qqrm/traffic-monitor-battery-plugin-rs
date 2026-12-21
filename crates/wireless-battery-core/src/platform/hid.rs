//! The only raw HID handle implementation. Every outstanding OVERLAPPED is drained before
//! its event/buffer is dropped, including timeout, unplug, and SetOutputReport failure paths.
use super::{from_wide, wide};
use crate::hid::{AccessMode, HidBackend, HidCollection, HidIo};
use std::{
    io,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*},
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::*, Threading::*},
    },
    core::GUID,
};

pub(super) struct Handle(pub HANDLE);
impl Handle {
    pub fn new(handle: HANDLE) -> io::Result<Self> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this wrapper uniquely owns a valid handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}
// SAFETY: Windows kernel handles may move between threads; no shared access is exposed.
unsafe impl Send for Handle {}
pub(super) struct DeviceInfo(pub HDEVINFO);
impl DeviceInfo {
    pub fn new(value: HDEVINFO) -> io::Result<Self> {
        if value == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(value))
        }
    }
}
impl Drop for DeviceInfo {
    fn drop(&mut self) {
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}
pub(super) struct Preparsed(pub PHIDP_PREPARSED_DATA);
impl Preparsed {
    pub fn new(handle: HANDLE) -> io::Result<Self> {
        let mut pp = 0;
        if unsafe { HidD_GetPreparsedData(handle, &mut pp) } != 0 {
            Ok(Self(pp))
        } else {
            Err(io::Error::last_os_error())
        }
    }
    pub fn caps(&self) -> io::Result<HIDP_CAPS> {
        let mut caps = HIDP_CAPS::default();
        if unsafe { HidP_GetCaps(self.0, &mut caps) } == HIDP_STATUS_SUCCESS {
            Ok(caps)
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid HID descriptor",
            ))
        }
    }
}
impl Drop for Preparsed {
    fn drop(&mut self) {
        unsafe {
            HidD_FreePreparsedData(self.0);
        }
    }
}

#[derive(Default)]
pub struct WindowsHid;
impl HidBackend for WindowsHid {
    fn enumerate(&self) -> io::Result<Vec<HidCollection>> {
        // SAFETY: SetupAPI structures have correct cbSize; the variable-length detail buffer is
        // u32-aligned, sized from the API and read only within the returned allocation.
        unsafe {
            let mut guid = GUID::default();
            HidD_GetHidGuid(&mut guid);
            let info = DeviceInfo::new(SetupDiGetClassDevsW(
                &guid,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            ))?;
            let mut out = Vec::new();
            for index in 0.. {
                let mut interface = SP_DEVICE_INTERFACE_DATA {
                    cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..Default::default()
                };
                if SetupDiEnumDeviceInterfaces(info.0, null(), &guid, index, &mut interface) == 0 {
                    break;
                }
                let mut needed = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    info.0,
                    &interface,
                    null_mut(),
                    0,
                    &mut needed,
                    null_mut(),
                );
                if !(8..=1024 * 1024).contains(&needed) {
                    continue;
                }
                let mut buffer = vec![0u32; (needed as usize).div_ceil(4)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    info.0,
                    &interface,
                    detail,
                    needed,
                    null_mut(),
                    null_mut(),
                ) == 0
                {
                    continue;
                }
                let units = std::slice::from_raw_parts(
                    (*detail).DevicePath.as_ptr(),
                    (needed as usize - 4) / 2,
                );
                let path = from_wide(units);
                let Ok(handle) = open_handle(&path, AccessMode::FeatureOnly) else {
                    continue;
                };
                let mut attr = HIDD_ATTRIBUTES {
                    Size: size_of::<HIDD_ATTRIBUTES>() as u32,
                    ..Default::default()
                };
                if HidD_GetAttributes(handle.0, &mut attr) == 0 {
                    continue;
                }
                let Ok(caps) = Preparsed::new(handle.0).and_then(|p| p.caps()) else {
                    continue;
                };
                let mut name = [0u16; 256];
                HidD_GetProductString(
                    handle.0,
                    name.as_mut_ptr().cast(),
                    (size_of_val(&name) - 2) as u32,
                );
                let lower = path.to_ascii_lowercase();
                let iface = lower
                    .split_once("&mi_")
                    .and_then(|(_, s)| s.get(..2))
                    .and_then(|s| i32::from_str_radix(s, 16).ok())
                    .unwrap_or(-1);
                out.push(HidCollection {
                    path,
                    product: from_wide(&name).trim_end().into(),
                    vid: attr.VendorID,
                    pid: attr.ProductID,
                    iface,
                    usage_page: caps.UsagePage,
                    usage: caps.Usage,
                    in_len: caps.InputReportByteLength.into(),
                    out_len: caps.OutputReportByteLength.into(),
                    feature_len: caps.FeatureReportByteLength.into(),
                });
            }
            Ok(out)
        }
    }
    fn open(&self, c: &HidCollection, access: AccessMode) -> io::Result<Box<dyn HidIo>> {
        Ok(Box::new(WindowsDevice {
            handle: open_handle(&c.path, access)?,
            collection: c.clone(),
            overlapped: access != AccessMode::FeatureOnly,
        }))
    }
}
pub(super) fn open_handle(path: &str, access: AccessMode) -> io::Result<Handle> {
    let rights = match access {
        AccessMode::ReadWrite => GENERIC_READ | GENERIC_WRITE,
        AccessMode::ReadOnly => GENERIC_READ,
        AccessMode::FeatureOnly => 0,
    };
    let flags = if access == AccessMode::FeatureOnly {
        0
    } else {
        FILE_FLAG_OVERLAPPED
    };
    // SAFETY: NUL-terminated path lives through the call; ownership transfers to Handle.
    Handle::new(unsafe {
        CreateFileW(
            wide(path).as_ptr(),
            rights,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            flags,
            null_mut(),
        )
    })
}
struct WindowsDevice {
    handle: Handle,
    collection: HidCollection,
    overlapped: bool,
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn padded(data: &[u8], length: usize) -> io::Result<Vec<u8>> {
    if data.is_empty() || length == 0 || length > 65535 {
        return Err(invalid("invalid HID report length"));
    }
    let mut bytes = vec![0; length];
    let count = length.min(data.len());
    bytes[..count].copy_from_slice(&data[..count]);
    Ok(bytes)
}
impl WindowsDevice {
    fn event(&self) -> io::Result<(Handle, OVERLAPPED)> {
        if !self.overlapped {
            return Err(invalid("interrupt I/O needs an overlapped handle"));
        }
        let event = Handle::new(unsafe { CreateEventW(null(), 1, 0, null()) })?;
        let ov = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        Ok((event, ov))
    }
    /// Called only after an operation has started, with the buffer and event still alive.
    fn finish(&self, ov: &OVERLAPPED, timeout: u32) -> io::Result<usize> {
        unsafe {
            let timed_out = WaitForSingleObject(ov.hEvent, timeout) != WAIT_OBJECT_0;
            if timed_out {
                CancelIoEx(self.handle.0, ov);
            }
            let mut count = 0;
            if GetOverlappedResult(self.handle.0, ov, &mut count, 1) == 0 {
                if timed_out {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "HID request timed out",
                    ));
                }
                return Err(io::Error::last_os_error());
            }
            Ok(count as usize)
        }
    }
    fn input(&self, output: Option<&[u8]>, timeout: u32) -> io::Result<Vec<u8>> {
        if self.collection.in_len == 0 {
            return Err(invalid("no input report"));
        }
        let (_event, mut ov) = self.event()?;
        let mut bytes = vec![0; self.collection.in_len];
        unsafe {
            if ReadFile(
                self.handle.0,
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                null_mut(),
                &mut ov,
            ) == 0
                && GetLastError() != ERROR_IO_PENDING
            {
                return Err(io::Error::last_os_error());
            }
            if let Some(data) = output {
                // Validate/pad before arming a read in set_output_and_read.
                if HidD_SetOutputReport(self.handle.0, data.as_ptr().cast(), data.len() as u32) == 0
                {
                    let error = io::Error::last_os_error();
                    CancelIoEx(self.handle.0, &ov);
                    let mut count = 0;
                    GetOverlappedResult(self.handle.0, &ov, &mut count, 1);
                    return Err(error);
                }
            }
        }
        let count = self.finish(&ov, timeout)?;
        if count == 0 || count > bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "empty HID report",
            ));
        }
        bytes.truncate(count);
        if bytes.first() == Some(&0) {
            bytes.remove(0);
        }
        Ok(bytes)
    }
}
impl HidIo for WindowsDevice {
    fn write_timeout(&mut self, data: &[u8], timeout_ms: u32) -> io::Result<()> {
        let bytes = padded(data, self.collection.out_len)?;
        let (_event, mut ov) = self.event()?;
        unsafe {
            if WriteFile(
                self.handle.0,
                bytes.as_ptr(),
                bytes.len() as u32,
                null_mut(),
                &mut ov,
            ) == 0
                && GetLastError() != ERROR_IO_PENDING
            {
                return Err(io::Error::last_os_error());
            }
        }
        let count = self.finish(&ov, timeout_ms)?;
        if count != bytes.len() {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "short HID write"));
        }
        Ok(())
    }
    fn read(&mut self, timeout_ms: u32) -> io::Result<Vec<u8>> {
        self.input(None, timeout_ms)
    }
    fn set_output_and_read(&mut self, data: &[u8], timeout_ms: u32) -> io::Result<Vec<u8>> {
        let bytes = padded(data, self.collection.out_len)?;
        self.input(Some(&bytes), timeout_ms)
    }
    fn flush(&mut self) {
        unsafe {
            HidD_FlushQueue(self.handle.0);
        }
    }
    fn set_feature(&mut self, data: &[u8]) -> io::Result<()> {
        let bytes = padded(data, self.collection.feature_len)?;
        if unsafe { HidD_SetFeature(self.handle.0, bytes.as_ptr().cast(), bytes.len() as u32) } != 0
        {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut bytes = padded(&[id], self.collection.feature_len)?;
        if unsafe { HidD_GetFeature(self.handle.0, bytes.as_mut_ptr().cast(), bytes.len() as u32) }
            != 0
        {
            Ok(bytes)
        } else {
            Err(io::Error::last_os_error())
        }
    }
    fn get_input_report(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut bytes = padded(&[id], self.collection.in_len)?;
        if unsafe {
            HidD_GetInputReport(self.handle.0, bytes.as_mut_ptr().cast(), bytes.len() as u32)
        } != 0
        {
            Ok(bytes)
        } else {
            Err(io::Error::last_os_error())
        }
    }
    fn get_feature_byte(&mut self, id: u8) -> io::Result<u8> {
        if id == 0 || self.collection.feature_len < 2 {
            return Err(invalid("not a numbered feature report"));
        }
        let (_event, mut ov) = self.event()?;
        let mut report = [id, 0xff];
        let mut count = 0;
        // IOCTL_HID_GET_FEATURE = HID_OUT_CTL_CODE(100) = (FILE_DEVICE_KEYBOARD<<16)|(100<<2)|METHOD_OUT_DIRECT.
        const GET_FEATURE: u32 = (0x0b << 16) | (100 << 2) | 2;
        unsafe {
            if DeviceIoControl(
                self.handle.0,
                GET_FEATURE,
                report.as_ptr().cast(),
                2,
                report.as_mut_ptr().cast(),
                2,
                &mut count,
                &mut ov,
            ) == 0
                && GetLastError() != ERROR_IO_PENDING
            {
                return Err(io::Error::last_os_error());
            }
        }
        let received = self.finish(&ov, 200)?;
        if received == 2 && report[0] == id {
            Ok(report[1])
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid feature reply",
            ))
        }
    }
}
