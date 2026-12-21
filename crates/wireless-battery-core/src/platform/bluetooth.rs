//! SetupAPI Bluetooth properties and HID battery-usage fallback.
use super::{
    from_wide,
    hid::{DeviceInfo, Preparsed, open_handle},
    wide,
};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidCollection, guess_kind, kind_from_collections, map_to100},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*, Properties::*},
        Foundation::*,
    },
    core::GUID,
};
const CONNECTED: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29),
    pid: 15,
};
const BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};
const CLASS: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x2bd67d8b_8beb_48d5_87e0_6cda3428040a),
    pid: 10,
};
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Node {
    pub instance: String,
    pub container: String,
    pub name: String,
    pub category: String,
    pub connected: Option<bool>,
    pub percent: Option<u8>,
    pub class: Option<u32>,
    pub problem: bool,
}
fn property(info: HDEVINFO, dd: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<(u32, Vec<u8>)> {
    let mut kind = 0;
    let mut needed = 0;
    unsafe {
        SetupDiGetDevicePropertyW(info, dd, key, &mut kind, null_mut(), 0, &mut needed, 0);
    }
    if needed == 0 || needed > 65536 {
        return None;
    }
    let mut bytes = vec![0; needed as usize];
    if unsafe {
        SetupDiGetDevicePropertyW(
            info,
            dd,
            key,
            &mut kind,
            bytes.as_mut_ptr(),
            needed,
            &mut needed,
            0,
        )
    } == 0
    {
        return None;
    }
    bytes.truncate(needed as usize);
    Some((kind, bytes))
}
fn string_prop(info: HDEVINFO, dd: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> String {
    let Some((kind, bytes)) = property(info, dd, key) else {
        return String::new();
    };
    if kind != DEVPROP_TYPE_STRING && kind != DEVPROP_TYPE_STRING_LIST {
        return String::new();
    }
    from_wide(
        &bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect::<Vec<_>>(),
    )
}
fn container_prop(info: HDEVINFO, dd: &SP_DEVINFO_DATA) -> Option<String> {
    let (kind, b) = property(info, dd, &DEVPKEY_Device_ContainerId)?;
    if kind != DEVPROP_TYPE_GUID || b.len() != 16 {
        return None;
    }
    Some(format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        u32::from_le_bytes(b[..4].try_into().ok()?),
        u16::from_le_bytes(b[4..6].try_into().ok()?),
        u16::from_le_bytes(b[6..8].try_into().ok()?),
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    ))
}
fn all_nodes() -> Vec<Node> {
    let Ok(info) = DeviceInfo::new(unsafe {
        SetupDiGetClassDevsW(null(), null(), null_mut(), DIGCF_ALLCLASSES | DIGCF_PRESENT)
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for index in 0.. {
        let mut dd = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInfo(info.0, index, &mut dd) } == 0 {
            break;
        }
        let mut id = [0u16; 1024];
        if unsafe {
            SetupDiGetDeviceInstanceIdW(info.0, &dd, id.as_mut_ptr(), id.len() as u32, null_mut())
        } == 0
        {
            continue;
        }
        let instance = from_wide(&id);
        let container = container_prop(info.0, &dd).unwrap_or_else(|| instance.clone());
        let mut name = string_prop(info.0, &dd, &DEVPKEY_Device_FriendlyName);
        if name.is_empty() {
            name = string_prop(info.0, &dd, &DEVPKEY_Device_DeviceDesc);
        }
        let connected = property(info.0, &dd, &CONNECTED).and_then(|(k, b)| {
            (k == DEVPROP_TYPE_BOOLEAN)
                .then(|| b.first().map(|v| *v != 0))
                .flatten()
        });
        let percent = property(info.0, &dd, &BATTERY).and_then(|(k, b)| {
            (k == DEVPROP_TYPE_BYTE)
                .then(|| b.first().copied().filter(|v| *v <= 100))
                .flatten()
        });
        let class = property(info.0, &dd, &CLASS).and_then(|(k, b)| {
            if k != DEVPROP_TYPE_UINT32 {
                return None;
            }
            Some(u32::from_le_bytes(b.try_into().ok()?))
        });
        let mut state = 0;
        let mut problem = 0;
        unsafe {
            CM_Get_DevNode_Status(&mut state, &mut problem, dd.DevInst, 0);
        }
        out.push(Node {
            instance,
            container,
            name,
            category: string_prop(info.0, &dd, &DEVPKEY_DeviceContainer_Category),
            connected,
            percent,
            class,
            problem: state & DN_HAS_PROBLEM != 0,
        });
    }
    out
}
pub fn container_of(path: &str) -> String {
    unsafe {
        let Ok(info) = DeviceInfo::new(SetupDiCreateDeviceInfoList(null(), null_mut())) else {
            return String::new();
        };
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        let mut dd = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if SetupDiOpenDeviceInterfaceW(info.0, wide(path).as_ptr(), 0, &mut interface) == 0 {
            return String::new();
        }
        SetupDiGetDeviceInterfaceDetailW(info.0, &interface, null_mut(), 0, null_mut(), &mut dd);
        container_prop(info.0, &dd).unwrap_or_default()
    }
}
fn class_kind(cod: u32) -> DeviceKind {
    let (major, minor) = ((cod >> 8) & 31, (cod >> 2) & 63);
    match major {
        4 => DeviceKind::Headset,
        5 => match minor & 15 {
            1 | 2 => DeviceKind::Gamepad,
            _ => match minor >> 4 {
                1 => DeviceKind::Keyboard,
                2 => DeviceKind::Mouse,
                _ => DeviceKind::Other,
            },
        },
        _ => DeviceKind::Other,
    }
}
fn category_kind(cat: &str) -> DeviceKind {
    match cat {
        "Input.Keyboard" => DeviceKind::Keyboard,
        "Input.Mouse" => DeviceKind::Mouse,
        "Input.Gaming" => DeviceKind::Gamepad,
        "Audio.Headphones" => DeviceKind::Headset,
        s if s.starts_with("Communication.Headset") => DeviceKind::Headset,
        _ => DeviceKind::Other,
    }
}
fn strip_suffix(name: &str) -> String {
    for suffix in [
        " Hands-Free AG",
        " Hands-Free",
        " Avrcp Transport",
        " Stereo",
        " Audio Gateway",
    ] {
        if let Some(n) = name.strip_suffix(suffix) {
            return n.into();
        }
    }
    name.into()
}
fn container_identities(
    collections: impl IntoIterator<Item = ((u16, u16), String)>,
    claimed: &BTreeSet<(u16, u16)>,
    ignored: &BTreeSet<(u16, u16)>,
) -> (BTreeMap<String, (u16, u16)>, BTreeSet<String>) {
    let mut ids = BTreeMap::new();
    let mut excluded = BTreeSet::new();
    for (id, cid) in collections {
        if cid.is_empty() {
            continue;
        }
        ids.insert(cid.clone(), id);
        if claimed.contains(&id) || ignored.contains(&id) {
            excluded.insert(cid);
        }
    }
    (ids, excluded)
}
pub fn poll(
    ctx: &mut PollContext<'_>,
    ignored: &BTreeSet<(u16, u16)>,
    all_collections: &[HidCollection],
) {
    let list = nodes();
    let mut primary = BTreeMap::new();
    let mut batteries: BTreeMap<String, &Node> = BTreeMap::new();
    for n in &list {
        if n.instance.starts_with("BTHENUM\\DEV_") || n.instance.starts_with("BTHLE\\DEV_") {
            primary.insert(n.container.clone(), n);
        }
        if n.percent.is_some() && !n.problem {
            if batteries
                .get(&n.container)
                .is_some_and(|p| p.connected != Some(false))
                && n.connected == Some(false)
            {
                continue;
            }
            batteries.insert(n.container.clone(), n);
        }
    }
    // Keep identity from the original enumeration: ctx.colls has already discarded ignored
    // devices, but their Bluetooth battery service must stay excluded as well.
    let (ids, reported) = container_identities(
        all_collections
            .iter()
            .map(|c| ((c.vid, c.pid), container_of(&c.path))),
        &ctx.claimed,
        ignored,
    );
    for (cid, n) in batteries {
        if reported.contains(&cid) {
            continue;
        }
        let main = primary.get(&cid).copied();
        if main.and_then(|m| m.connected).or(n.connected) == Some(false) {
            continue;
        }
        let name = main
            .map(|m| m.name.as_str())
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| strip_suffix(&n.name));
        if ctx.out.iter().any(|s| s.name == name) {
            continue;
        }
        let id = ids.get(&cid).copied();
        if id.is_some_and(|id| ignored.contains(&id)) {
            continue;
        }
        let mut kind = main
            .and_then(|m| m.class)
            .map_or(DeviceKind::Other, class_kind);
        if kind == DeviceKind::Other {
            kind = main.map_or(DeviceKind::Other, |m| category_kind(&m.category));
        }
        if kind == DeviceKind::Other
            && let Some((vid, pid)) = id
        {
            kind = if (vid, pid) == (0x3151, 0x4013) {
                DeviceKind::Keyboard
            } else {
                kind_from_collections(&ctx.colls, vid, pid)
            };
        }
        if kind == DeviceKind::Other {
            kind = guess_kind(&name);
        }
        let mut s = DeviceStatus::new(
            format!("bt:{cid}"),
            if name.is_empty() {
                "Bluetooth device"
            } else {
                &name
            },
            kind,
        );
        s.via = "Bluetooth".into();
        s.percent = n.percent;
        s.vid = id.map_or(0, |v| v.0);
        ctx.out.push(s);
        ctx.bt_containers.insert(cid);
    }
}
pub fn poll_generic_hid(ctx: &mut PollContext<'_>) {
    let digitizers: BTreeSet<_> = ctx
        .colls
        .iter()
        .filter(|c| c.usage_page == 0x0d)
        .map(|c| (c.vid, c.pid))
        .collect();
    for c in ctx.colls.clone() {
        if ctx.is_claimed(c.vid, c.pid)
            || matches!(c.usage_page, 0x84 | 0x85)
            || digitizers.contains(&(c.vid, c.pid))
        {
            continue;
        }
        if !ctx.bt_containers.is_empty() && ctx.bt_containers.contains(&container_of(&c.path)) {
            continue;
        }
        let Ok(handle) = open_handle(&c.path, AccessMode::FeatureOnly) else {
            continue;
        };
        let Ok(pp) = Preparsed::new(handle.0) else {
            continue;
        };
        let Ok(caps) = pp.caps() else {
            continue;
        };
        let mut percent = None;
        for (report_type, count, length) in [
            (HidP_Feature, caps.NumberFeatureValueCaps, c.feature_len),
            (HidP_Input, caps.NumberInputValueCaps, c.in_len),
        ] {
            if count == 0 || length == 0 {
                continue;
            }
            let mut count = count;
            let mut values = vec![HIDP_VALUE_CAPS::default(); usize::from(count)];
            if unsafe { HidP_GetValueCaps(report_type, values.as_mut_ptr(), &mut count, pp.0) }
                != HIDP_STATUS_SUCCESS
            {
                continue;
            }
            for v in values.iter().take(usize::from(count)) {
                let usage = unsafe {
                    if v.IsRange != 0 {
                        v.Anonymous.Range.UsageMin
                    } else {
                        v.Anonymous.NotRange.Usage
                    }
                };
                if !((v.UsagePage == 6 && usage == 0x20) || (v.UsagePage == 0x85 && usage == 0x65))
                {
                    continue;
                }
                let mut bytes = vec![0; length];
                bytes[0] = v.ReportID;
                let ok = unsafe {
                    if report_type == HidP_Feature {
                        HidD_GetFeature(handle.0, bytes.as_mut_ptr().cast(), length as u32)
                    } else {
                        HidD_GetInputReport(handle.0, bytes.as_mut_ptr().cast(), length as u32)
                    }
                };
                if ok == 0 {
                    continue;
                }
                let mut value = 0;
                if unsafe {
                    HidP_GetUsageValue(
                        report_type,
                        v.UsagePage,
                        v.LinkCollection,
                        usage,
                        &mut value,
                        pp.0,
                        bytes.as_ptr(),
                        length as u32,
                    )
                } != HIDP_STATUS_SUCCESS
                {
                    continue;
                }
                percent = if c.vid == 0x05ac && value <= 100 {
                    Some(value as u8)
                } else if v.LogicalMax > v.LogicalMin {
                    Some(map_to100(value as i32, v.LogicalMin, v.LogicalMax))
                } else {
                    (value <= 100).then_some(value as u8)
                };
                if percent.is_some() {
                    break;
                }
            }
            if percent.is_some() {
                break;
            }
        }
        if let Some(percent) = percent {
            let mut kind = kind_from_collections(&ctx.colls, c.vid, c.pid);
            if kind == DeviceKind::Other {
                kind = guess_kind(&c.product);
            }
            let mut s = DeviceStatus::new(
                format!("hid:{:04X}:{:04X}", c.vid, c.pid),
                if c.product.is_empty() {
                    "Wireless device"
                } else {
                    &c.product
                },
                kind,
            );
            s.via = "HID".into();
            s.percent = Some(percent);
            ctx.add(s, c.vid, c.pid);
        }
    }
}

pub fn nodes() -> Vec<Node> {
    all_nodes()
        .into_iter()
        .filter(|n| {
            ["BTHENUM\\", "BTHLE\\", "BTHLEDEVICE\\"]
                .iter()
                .any(|p| n.instance.starts_with(p))
        })
        .collect()
}
pub fn usb_nodes() -> Vec<Node> {
    all_nodes()
        .into_iter()
        .filter(|n| n.instance.starts_with("USB\\"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignored_hid_identity_excludes_its_bluetooth_service() {
        let ignored = BTreeSet::from([(0x46d, 0xc547)]);
        let claimed = BTreeSet::from([(0x1532, 0x1234)]);
        let (ids, excluded) = container_identities(
            [
                ((0x46d, 0xc547), "ignored".into()),
                ((0x1532, 0x1234), "claimed".into()),
                ((0x46d, 0xabcd), "visible".into()),
                // Another function on the same physical device must not erase the exclusion.
                ((0x46d, 0x9999), "ignored".into()),
            ],
            &claimed,
            &ignored,
        );
        assert_eq!(
            excluded,
            BTreeSet::from(["ignored".into(), "claimed".into()])
        );
        assert_eq!(ids["visible"], (0x46d, 0xabcd));
    }
}
