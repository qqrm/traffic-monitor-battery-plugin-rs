//! Scripted HID exchanges exercise the production entry points, including cleanup and persistent state.
//! Captured protocol layouts and regression cases are traced to the pinned upstream drivers/tests.
use super::{
    test_support::{Backend, Op},
    *,
};
use crate::{
    device::{DeviceKind, DriverMemory},
    hid::{AccessMode, HidCollection},
};

fn collection(vid: u16, pid: u16, page: u16, usage: u16) -> HidCollection {
    HidCollection {
        vid,
        pid,
        usage_page: page,
        usage,
        path: format!("fixture:{vid:04X}:{pid:04X}"),
        in_len: 64,
        out_len: 64,
        feature_len: 64,
        ..HidCollection::default()
    }
}
fn report(size: usize, fields: &[(usize, u8)]) -> Vec<u8> {
    let mut r = vec![0; size];
    for &(at, value) in fields {
        r[at] = value;
    }
    r
}
fn script(b: &Backend, request: Vec<u8>, reply: Vec<u8>) {
    b.state
        .lock()
        .unwrap()
        .on_write
        .insert(request, vec![reply]);
}
fn writes(b: &Backend) -> Vec<Vec<u8>> {
    b.state
        .lock()
        .unwrap()
        .calls
        .iter()
        .filter_map(|op| match op {
            Op::Write(data) => Some(data.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn sony_inzone_headsets_buds_and_absent_buds() {
    for (pid, payload, expected, charging) in [
        (0x0fa8, vec![1, 73], Some(73), true),
        (0x0ebf, vec![0, 0xff], None, false),
        (0x0ec2, vec![0, 81, 0, 45, 0, 90], Some(45), false),
    ] {
        let len = 12 + payload.len();
        let mut r = report(
            len + 2,
            &[
                (0, 2),
                (1, len as u8),
                (2, 4),
                (3, 0xff),
                (6, 0x96),
                (7, 0xc3),
                (8, 0x14),
                (9, 4),
                (10, 0x10),
                (11, 2),
            ],
        );
        r[13..=len].copy_from_slice(&payload);
        r[len + 1] = r[5..=len].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        let b = Backend::new(vec![collection(0x054c, pid, 0xff04, 1)], vec![r]);
        let (out, claimed) = b.run(poll_sony_inzone);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].percent, expected);
        assert_eq!(out[0].charging, charging);
        assert_eq!(out[0].connected, expected.is_some());
        assert!(claimed.contains(&(0x054c, pid)));
        let request = &writes(&b)[0];
        assert_eq!(request.len(), 64);
        assert_eq!(&request[..4], &[2, 12, 1, 0]);
        assert_eq!(&request[11..13], &[2, 0]);
    }
    let b = Backend::new(vec![collection(0x054c, 0x0ec2, 0xff04, 1)], Vec::new());
    assert!(!b.run(poll_sony_inzone).0[0].connected);
    b.state.lock().unwrap().fail_write = true;
    assert!(b.run(poll_sony_inzone).0.is_empty());
}
#[test]
fn fractal_dongle_and_cable_use_the_correct_state_targets() {
    for pid in [1, 0x2001] {
        let b = Backend::new(vec![collection(0x36bc, pid, 0xff00, 1)], Vec::new());
        script(
            &b,
            vec![2, 0x11, 0x21],
            report(24, &[(0, 2), (1, 0x11), (2, 0x21), (4, 1)]),
        );
        script(
            &b,
            vec![2, 0xf1, 0x21],
            report(24, &[(0, 2), (1, 0xf1), (2, 0x21), (15, 67), (23, 1)]),
        );
        let (out, _) = b.run(poll_fractal);
        assert_eq!(out[0].percent, Some(67));
        assert!(out[0].charging);
        assert_eq!(writes(&b).len(), if pid == 1 { 2 } else { 1 });
    }
    let b = Backend::new(
        vec![collection(0x36bc, 1, 0xff00, 1)],
        vec![report(24, &[(0, 2), (1, 0x11), (2, 0x21)])],
    );
    let (out, _) = b.run(poll_fractal);
    assert!(!out[0].connected);
    assert_eq!(writes(&b), [vec![2, 0x11, 0x21]]);
}
fn jabra_reply(seq: u8, cls: u8, op: u8, payload: &[u8]) -> Vec<u8> {
    let mut r = vec![5, 0, 4, seq, 0xc0 | (6 + payload.len() as u8), cls, op];
    r.extend_from_slice(payload);
    r
}
#[test]
fn jabra_names_are_cached_and_invalidated_when_headset_disconnects() {
    let b = Backend::new(
        vec![collection(0x0b0e, 0x2e50, 0xff00, 1)],
        vec![
            jabra_reply(0x20, 0x12, 2, &[1, 77]),
            jabra_reply(0x21, 2, 0, b"\x05Jabra"),
        ],
    );
    let mut memory = DriverMemory::default();
    let (out, _) = b.run_at(poll_jabra, &mut memory, 1000);
    assert_eq!(out[0].name, "Jabra");
    assert_eq!(out[0].percent, Some(77));
    assert!(out[0].charging);
    b.state
        .lock()
        .unwrap()
        .reads
        .push_back(jabra_reply(0x22, 0x12, 2, &[0, 76]));
    let (out, _) = b.run_at(poll_jabra, &mut memory, 2000);
    assert_eq!(out[0].name, "Jabra");
    assert_eq!(writes(&b).len(), 3);
    b.state
        .lock()
        .unwrap()
        .reads
        .push_back(vec![5, 0, 4, 0x23, 0xc6, 0xfe]);
    let (out, _) = b.run_at(poll_jabra, &mut memory, 3000);
    assert!(!out[0].connected);
    assert_eq!(out[0].name, "Jabra");
    assert!(!memory.bytes.contains_key("jabra:2E50"));
    b.state.lock().unwrap().reads.extend([
        jabra_reply(0x24, 0x12, 2, &[0, 55]),
        jabra_reply(0x25, 2, 0, b"\x06Evolve"),
    ]);
    let (out, _) = b.run_at(poll_jabra, &mut memory, 4000);
    assert_eq!(out[0].name, "Evolve");
}
#[test]
fn jbl_quantum_350_uses_read_only_single_byte_features() {
    let mut c = collection(0x0ecb, 0x206b, 1, 0);
    c.iface = 3;
    let b = Backend::new(vec![c], Vec::new());
    b.state
        .lock()
        .unwrap()
        .features
        .extend([vec![0x68, 1], vec![0x49, 64]]);
    let (out, _) = b.run(poll_jbl);
    assert_eq!(out[0].percent, Some(64));
    assert!(writes(&b).is_empty());
    assert_eq!(
        b.state.lock().unwrap().calls,
        [
            Op::Open(AccessMode::ReadOnly),
            Op::GetFeature(0x68),
            Op::GetFeature(0x49)
        ]
    );
}
#[test]
fn jbl_hidv3_all_receiver_and_cable_ids() {
    for pid in [
        0x2125, 0x2126, 0x213b, 0x213d, 0x2127, 0x2128, 0x213e, 0x2140, 0x218d, 0x218e, 0x21a7,
        0x21a9, 0x219a, 0x219b,
    ] {
        let r = report(
            16,
            &[
                (0, 0x86),
                (2, 0xdd),
                (3, 1),
                (5, 1),
                (11, 0x0d),
                (13, 1),
                (15, 0x80 | 81),
            ],
        );
        let b = Backend::new(vec![collection(0x0ecb, pid, 0xff12, 1)], vec![r]);
        let (out, _) = b.run(poll_jbl);
        assert_eq!(out.len(), 1, "PID {pid:04X}");
        assert_eq!(out[0].percent, Some(81));
        assert!(out[0].charging);
        assert!(b.state.lock().unwrap().calls.contains(&Op::SetFeature(vec![
            0x88, 0, 0xdd, 1, 0, 1, 0, 2, 0, 0x0d, 0
        ])));
    }
}
#[test]
fn mchose_v9_level_and_offline_are_distinct() {
    for connected in [0, 1] {
        let b = Backend::new(
            vec![collection(0x3837, 0x6011, 0xff07, 0x0222)],
            vec![vec![
                0x55,
                0xaa,
                1,
                0,
                3,
                0,
                1,
                0x0b,
                connected,
                0x80 | 72,
                0,
            ]],
        );
        let (out, _) = b.run(poll_mchose_headset);
        assert_eq!(out[0].asleep, connected == 0);
        assert_eq!(out[0].percent, if connected == 0 { None } else { Some(72) });
        assert_eq!(out[0].grace_secs, 1800);
    }
}
#[test]
fn barracuda_pro_queries_are_bracketed_by_remote_mode() {
    let b = Backend::new(vec![collection(0x1532, 0x053a, 0xff00, 1)], Vec::new());
    for (cmd, val) in [(0x21, 83), (0x2a, 1)] {
        let q = report(
            64,
            &[
                (0, 1),
                (1, 0x80),
                (2, 8),
                (3, b'P'),
                (4, b'A'),
                (5, 8),
                (6, 8),
                (7, 3),
                (8, cmd),
            ],
        );
        script(&b, q, report(17, &[(13, cmd), (14, 1), (15, 1), (16, val)]));
    }
    let (out, _) = b.run(poll_barracuda_pro);
    assert_eq!(out[0].percent, Some(83));
    assert!(out[0].charging);
    let w = writes(&b);
    assert_eq!(w.len(), 4);
    assert_eq!(&w[0][..10], &[1, 0x80, 7, b'P', b'A', 0x0e, 8, 2, 0xe1, 1]);
    assert_eq!(&w[3][..10], &[1, 0x80, 7, b'P', b'A', 0x0e, 8, 2, 0xe1, 0]);
}
#[test]
fn audeze_uses_latest_status_and_suppresses_startup_zero() {
    let b = Backend::new(vec![collection(0x3329, 0x4b1a, 0xff13, 1)], Vec::new());
    b.state.lock().unwrap().inputs.extend([
        vec![7, 0xd6, 0x0c, 0, 0, 20],
        vec![7, 0xd6, 0x0c, 0, 0, 30],
        vec![7, 0xd6, 0x0c, 0, 0, 40],
    ]);
    let (out, claimed) = b.run(poll_audeze);
    assert_eq!(out[0].percent, Some(40));
    assert!(out[0].charging);
    assert_eq!(claimed.len(), 6);
    assert_eq!(writes(&b).len(), 1);
    assert_eq!(
        &writes(&b)[0][..9],
        &[6, 7, 0x80, 5, 0x5a, 3, 0, 0xd6, 0x0c]
    );
    let mut memory = DriverMemory::default();
    for (now, expected) in [(1000, None), (90_999, None), (91_000, Some(0))] {
        b.state
            .lock()
            .unwrap()
            .inputs
            .push_back(vec![7, 0xd6, 0x0c, 0, 0, 0]);
        let (out, _) = b.run_at(poll_audeze, &mut memory, now);
        assert_eq!(out[0].percent, expected);
        assert_eq!(out[0].asleep, expected.is_none());
    }
    let mut c = collection(0x3329, 0x4b19, 0xff13, 1);
    c.product = "Audeze Maxwell Dongle".into();
    let b = Backend::new(vec![c], Vec::new());
    let (out, claimed) = b.run(poll_audeze);
    assert!(out.is_empty());
    assert!(claimed.contains(&(0x3329, 0x4b19)));
    assert!(b.state.lock().unwrap().calls.is_empty());
}
fn poly(op: u8, group: u8, item: u8, addr: u8) -> Vec<u8> {
    report(
        64,
        &[
            (0, 7),
            (1, 1),
            (2, 1),
            (3, 0x10),
            (4, if op == 2 { 6 } else { 7 }),
            (5, addr),
            (8, op),
            (9, group),
            (10, item),
        ],
    )
}
#[test]
fn poly_bt600_attach_and_battery_level_count() {
    let b = Backend::new(vec![collection(0x047f, 0x02ee, 0xffa2, 3)], Vec::new());
    script(&b, poly(1, 1, 2, 0), poly(8, 1, 2, 0));
    script(&b, poly(1, 1, 2, 0x20), poly(8, 1, 2, 2));
    let mut battery = poly(3, 0x0a, 0x1a, 2);
    battery[11] = 3;
    battery[12] = 5;
    battery[13] = 1;
    script(&b, poly(2, 0x0a, 0x1a, 0x20), battery);
    let (out, _) = b.run(poll_plantronics);
    assert_eq!(out[0].percent, Some(75));
    assert!(out[0].charging);
    assert_eq!(writes(&b).first(), Some(&vec![6, 1]));
}
#[test]
fn g435_full_session_queries_voltage_and_closes_link() {
    let mut c = collection(0x046d, 0x0adf, 0xff00, 1);
    c.in_len = 65;
    c.out_len = 65;
    let b = Backend::new(vec![c], Vec::new());
    let mut req = vec![0; 65];
    req[1] = 0x80;
    req[2] = 7;
    req[5..12].copy_from_slice(&[0x50, 0x41, 6, 5, 1, 0, 0x31]);
    let crc = logitech_g435_0adf::crc16(&req[1..]);
    req[3..5].copy_from_slice(&crc.to_le_bytes());
    script(&b, req, vec![0x50, 0x49, 0, 7, 0, 6, 0x85, 0, 0xc4, 0x0e]);
    let (out, _) = b.run(poll_logitech_g435_0adf);
    assert_eq!(out[0].millivolts, 3780);
    assert_eq!(out[0].percent, Some(51));
    let w = writes(&b);
    assert_eq!(w.len(), 8);
    assert_eq!((w[0][1], w[0][5]), (0x84, 1));
    assert_eq!((w[7][1], w[7][5]), (0x85, 2));
    assert!(!b.state.lock().unwrap().delays.is_empty());
}
#[test]
fn astro_upstream_poller_filters_errors_and_unrelated_replies() {
    for pid in [0x0b0b, 0x0b1c] {
        let mut c = collection(0x046d, pid, 0xff32, 0x74);
        let good = vec![2, 12, 6, 0, 6, 12, 99, 100, 1];
        let b = Backend::new(
            vec![c.clone()],
            vec![vec![2, 12, 6, 0, 8, 12, 50, 100, 0], good.clone()],
        );
        let (out, claimed) = b.run(poll_astro);
        assert_eq!(out[0].percent, Some(99));
        assert!(out[0].charging);
        assert!(claimed.contains(&(0x046d, pid)));
        assert_eq!(&writes(&b)[0][..6], &[2, 12, 3, 0, 6, 12]);
        for field in 0..5 {
            let mut c = c.clone();
            match field {
                0 => c.vid = 0x1234,
                1 => c.pid = 0x1234,
                2 => c.usage_page = 0xff00,
                3 => c.usage = 1,
                _ => c.out_len = 20,
            }
            let b = Backend::new(vec![c], vec![good.clone()]);
            assert!(b.run(poll_astro).0.is_empty());
            assert!(b.state.lock().unwrap().calls.is_empty());
        }
        for fail_open in [true, false] {
            let b = Backend::new(vec![c.clone()], vec![good.clone()]);
            {
                let mut state = b.state.lock().unwrap();
                state.fail_open = fail_open;
                state.fail_write = !fail_open;
            }
            assert!(b.run(poll_astro).0.is_empty());
        }
        c.out_len = 64;
    }
}
#[test]
fn astro_legacy_preserves_last_docked_level_when_command_center_locks_device() {
    let b = Backend::new(vec![collection(0x9886, 0x002c, 0xff32, 1)], Vec::new());
    script(&b, vec![2, 0x54], vec![2, 2, 0, 1]);
    script(&b, vec![2, 0x7c], vec![2, 2, 0, 75]);
    let mut memory = DriverMemory::default();
    let (out, _) = b.run_at(poll_astro, &mut memory, 1000);
    assert_eq!(out[0].percent, Some(75));
    assert!(out[0].charging);
    assert_eq!(out[0].detail, "docked");
    b.state.lock().unwrap().fail_open = true;
    let (out, _) = b.run_at(poll_astro, &mut memory, 2000);
    assert_eq!(out[0].percent, Some(75));
    assert_eq!(out[0].detail, "docked, Astro Command Center");
}
fn hidpp(report_id: u8, idx: u8, feature: u8, function: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0; if report_id == 0x11 { 20 } else { 7 }];
    p[..4].copy_from_slice(&[report_id, idx, feature, function]);
    p[4..4 + payload.len()].copy_from_slice(payload);
    p
}
fn hidpp_script(b: &Backend, feature: u8, function: u8, query: &[u8], reply: &[u8]) {
    script(
        b,
        hidpp(0x11, 0xff, feature, function, query),
        hidpp(0x11, 0xff, feature, function, reply),
    );
}
#[test]
fn logitech_hidpp20_discovers_name_kind_battery_and_stable_unit_identity() {
    let mut c = collection(0x046d, 0xb012, 0xff00, 2);
    c.out_len = 20;
    c.path = "hid#{00001812-test}".into();
    let b = Backend::new(vec![c], Vec::new());
    hidpp_script(&b, 0, 0x1d, &[0, 0, 0x5a], &[2, 0, 0]);
    hidpp_script(&b, 0, 0x0d, &[0, 5], &[5, 0, 0]);
    hidpp_script(&b, 5, 0x0d, &[], &[7]);
    hidpp_script(&b, 5, 0x1d, &[0], b"Keys K1");
    hidpp_script(&b, 5, 0x2d, &[], &[0]);
    hidpp_script(&b, 0, 0x0d, &[0x10, 4], &[8]);
    hidpp_script(&b, 8, 0x1d, &[], &[76, 8, 1]);
    hidpp_script(&b, 0, 0x0d, &[0, 3], &[6]);
    hidpp_script(&b, 6, 0x0d, &[], &[0, 0x12, 0x34, 0x56, 0x78]);
    let (out, _) = b.run(poll_logitech);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].name, "Logitech Keys K1");
    assert_eq!(out[0].key, "logi:unit:12345678");
    assert_eq!(out[0].percent, Some(76));
    assert!(out[0].charging);
    assert_eq!(out[0].kind, DeviceKind::Keyboard);
    assert_eq!(out[0].grace_secs, 60);
}
#[test]
fn logitech_hidpp20_all_battery_features_and_hidpp10_fallback() {
    for (id, payload, pct, charging) in [
        (0x1004, vec![0, 2, 0], 20, false),
        (0x1000, vec![0, 0, 3], 100, true),
        (0x1001, vec![0x0e, 0xe3, 0], 50, false),
        (0x1f20, vec![0x0f, 0x0a, 3], 50, true),
    ] {
        let mut c = collection(0x046d, 0x0a66, 0xff00, 2);
        c.out_len = 20;
        c.path = "hid#{00001812-test}".into();
        let b = Backend::new(vec![c], Vec::new());
        hidpp_script(&b, 0, 0x1d, &[0, 0, 0x5a], &[2, 0, 0]);
        hidpp_script(&b, 0, 0x0d, &[0, 5], &[0]);
        hidpp_script(&b, 0, 0x0d, &[0, 3], &[0]);
        for feature in [0x1004u16, 0x1000, 0x1001, 0x1f20] {
            hidpp_script(
                &b,
                0,
                0x0d,
                &feature.to_be_bytes(),
                &[if feature == id { 8 } else { 0 }],
            );
        }
        hidpp_script(&b, 8, if id == 0x1004 { 0x1d } else { 0x0d }, &[], &payload);
        let (out, _) = b.run(poll_logitech);
        assert_eq!(out[0].percent, Some(pct), "feature {id:04X}");
        assert_eq!(out[0].charging, charging);
    }
    for register in [0x0d, 7] {
        let mut c = collection(0x046d, 0xb001, 0xff00, 1);
        c.out_len = 7;
        c.path = "hid#{00001812-test}".into();
        let b = Backend::new(vec![c], Vec::new());
        script(
            &b,
            hidpp(0x10, 0xff, 0, 0x1d, &[0, 0, 0x5a]),
            vec![0x10, 0xff, 0x8f, 0, 0x1d, 1, 0],
        );
        script(
            &b,
            hidpp(0x10, 0xff, 0x81, 0x0d, &[]),
            hidpp(
                0x10,
                0xff,
                0x81,
                0x0d,
                &[if register == 0x0d { 75 } else { 0 }, 0, 0x21],
            ),
        );
        script(
            &b,
            hidpp(0x10, 0xff, 0x81, 7, &[]),
            hidpp(0x10, 0xff, 0x81, 7, &[6, 0x21]),
        );
        let (out, _) = b.run(poll_logitech);
        assert_eq!(out[0].percent, Some(75));
        assert!(out[0].charging);
    }
}
#[test]
fn razer_busy_mailbox_is_read_again_without_resending_command() {
    let mut c = collection(0x1532, 0x025c, 0xff00, 1);
    c.feature_len = 91;
    c.product = "Razer BlackWidow Dongle".into();
    let b = Backend::new(vec![c], Vec::new());
    for (status, cmd, value) in [(1, 0x80, 0), (2, 0x80, 128), (2, 0x84, 1)] {
        let mut r = report(
            91,
            &[
                (1, status),
                (2, 0x9f),
                (6, 2),
                (7, 7),
                (8, cmd),
                (10, value),
            ],
        );
        r[89] = r[3..89].iter().fold(0, |a, b| a ^ b);
        b.state.lock().unwrap().features.push_back(r);
    }
    let (out, _) = b.run(poll_razer);
    assert_eq!(out[0].percent, Some(50));
    assert!(out[0].charging);
    assert_eq!(out[0].name, "Razer BlackWidow");
    assert_eq!(out[0].kind, DeviceKind::Keyboard);
    let state = b.state.lock().unwrap();
    assert_eq!(
        state
            .calls
            .iter()
            .filter(|op| matches!(op, Op::SetFeature(_)))
            .count(),
        2
    );
    assert_eq!(state.delays, vec![5, 5, 5]);
}
#[test]
fn steelseries_elite_accepts_direct_and_split_status_and_rejects_power_off() {
    for direct in [true, false] {
        let mut c = collection(0x1038, 0x2244, 0xffc0, 1);
        c.iface = 3;
        let reads = if direct {
            vec![report(16, &[(0, 1), (1, 0xb0), (6, 87), (14, 2), (15, 2)])]
        } else {
            vec![vec![7, 0xb7, 87, 0, 2], vec![7, 0xb5, 0, 0, 2]]
        };
        let b = Backend::new(vec![c.clone()], reads);
        let (out, _) = b.run(poll_steelseries_elite);
        assert_eq!(out[0].percent, Some(87));
        assert!(out[0].charging);
        assert_eq!(writes(&b)[0].len(), 64);
        assert_eq!(&writes(&b)[0][..2], &[1, 0xb0]);
        let b = Backend::new(
            vec![c],
            vec![report(16, &[(0, 1), (1, 0xb0), (6, 87), (14, 1)])],
        );
        assert!(b.run(poll_steelseries_elite).0.is_empty());
    }
}
#[test]
fn corsair_void_and_bragi_targeted_numeric_properties() {
    let b = Backend::new(
        vec![collection(0x1b1c, 0x0a14, 0xffc5, 1)],
        vec![vec![0, 0, 55, 0, 4]],
    );
    let (out, _) = b.run(poll_corsair);
    assert_eq!(out[0].percent, Some(55));
    assert!(out[0].charging);
    assert_eq!(writes(&b), [vec![0xc9, 0x64]]);
    let b = Backend::new(vec![collection(0x1b1c, 0x2a08, 0xff42, 1)], Vec::new());
    for (prop, value) in [(0x0f, 765u32), (0x12, 0x1b7e), (0x10, 3)] {
        let mut r = vec![2, 1, 2, 0];
        r.extend_from_slice(&value.to_le_bytes());
        script(&b, vec![2, 9, 2, prop], r);
    }
    let (out, _) = b.run(poll_corsair);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].percent, Some(77));
    assert_eq!(out[0].name, "Corsair Dark Core RGB Pro SE");
    assert_eq!(out[0].kind, DeviceKind::Mouse);
    assert!(out[0].charging);
}
#[test]
fn playstation_bluetooth_enables_full_reports_and_preserves_each_physical_controller() {
    let mut a = collection(0x054c, 0x0ce6, 1, 5);
    a.in_len = 78;
    let mut bcoll = a.clone();
    bcoll.path = "second controller".into();
    let mut r = vec![0; 78];
    r[0] = 0x31;
    r[54] = 0x15;
    let b = Backend::new(vec![a, bcoll], vec![r.clone(), r]);
    let (out, _) = b.run(poll_playstation);
    assert_eq!(out.len(), 2);
    assert_ne!(out[0].key, out[1].key);
    assert_eq!(out[0].percent, Some(55));
    assert!(out[0].charging);
    assert_eq!(out[0].via, "Bluetooth");
    assert_eq!(
        b.state
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|op| **op == Op::GetFeature(5))
            .count(),
        2
    );
}
#[test]
fn switch_pro_passive_gauge_and_full_charge_state() {
    for level in 0..=4 {
        let r = report(13, &[(0, 0x30), (2, (level << 5) | 0x10)]);
        let b = Backend::new(vec![collection(0x057e, 0x2009, 1, 5)], vec![r]);
        let (out, _) = b.run(poll_switch_pro);
        assert_eq!(out[0].percent, Some(level * 25));
        assert_eq!(out[0].charging, level < 4);
        assert!(writes(&b).is_empty());
        assert_eq!(
            b.state.lock().unwrap().calls[0],
            Op::Open(AccessMode::ReadOnly)
        );
    }
}
#[test]
fn steam_controller_legacy_and_modern_transports_are_passive() {
    for pid in [0x1142, 0x1302, 0x1303, 0x1304, 0x1305] {
        let r = if pid == 0x1142 {
            report(15, &[(0, 1), (2, 4), (3, 11), (14, 61)])
        } else {
            report(15, &[(0, 0x43), (1, 2), (2, 61)])
        };
        let b = Backend::new(vec![collection(0x28de, pid, 0xff00, 1)], vec![r]);
        let (out, _) = b.run(poll_steam_controller);
        assert_eq!(out[0].percent, Some(61));
        assert_eq!(out[0].charging, pid != 0x1142);
        assert!(writes(&b).is_empty());
    }
    let b = Backend::new(vec![collection(0x28de, 0x1304, 0xff00, 2)], Vec::new());
    assert!(b.run(poll_steam_controller).0.is_empty());
    assert!(b.state.lock().unwrap().calls.is_empty());
}
#[test]
fn gamesir_nova_charge_sentinel_and_cyclone_offsets() {
    for level in [0, 47, 100, 0xff] {
        let b = Backend::new(
            vec![collection(0x3537, 0x1098, 0xff7a, 1)],
            vec![report(19, &[(0, 1), (18, level)])],
        );
        let (out, _) = b.run(poll_gamesir);
        assert_eq!(
            out[0].percent,
            if level == 0xff { None } else { Some(level) }
        );
        assert_eq!(out[0].charging, level == 0xff);
        assert_eq!(writes(&b), [vec![0, 1, 1]]);
    }
    let b = Backend::new(
        vec![collection(0x3537, 0x100b, 0xfff0, 0x40)],
        vec![report(37, &[(0, 0x12), (35, 1), (36, 78)])],
    );
    let (out, _) = b.run(poll_gamesir_cyclone);
    assert_eq!(out[0].percent, Some(78));
    assert!(out[0].charging);
    assert_eq!(writes(&b), [vec![0x0f, 3]]);
}
#[test]
fn flydigi_architecture_selects_connection_layout() {
    for modern in [false, true] {
        let architecture = vec![0x5a, 0xa5, 7, u8::from(modern), 0];
        let info = report(
            12,
            &[
                (0, 0x5a),
                (1, 0xa5),
                (2, 1),
                (5, 130),
                (6, if modern { 1 } else { 2 }),
                (11, 0x13),
            ],
        );
        let b = Backend::new(
            vec![collection(0x37d7, 0x2401, 0xffa0, 1)],
            vec![architecture, info],
        );
        let (out, _) = b.run(poll_flydigi);
        assert_eq!(out[0].percent, Some(60));
        assert!(out[0].charging);
        assert_eq!(out[0].via, "2.4 GHz receiver");
    }
}
#[test]
fn beitong_decodes_encrypted_level_and_charge() {
    // Captured substitution: 15->AD, 64->2C, 01->09.
    let b = Backend::new(
        vec![collection(0x20bc, 0x5128, 0x00ff, 3)],
        vec![vec![2, 0xad, 0x2c, 0x08, 0x09]],
    );
    let (out, _) = b.run(poll_beitong);
    assert_eq!(out[0].percent, Some(100));
    assert!(out[0].charging);
    assert_eq!(writes(&b), [vec![2, 0xad]]);
}
#[test]
fn moondrop_disconnected_receiver_and_cable_are_distinguished() {
    let mut c = collection(0x35d8, 0x0133, 0x0c, 1);
    c.iface = 3;
    c.path = "device&col01".into();
    let b = Backend::new(vec![c.clone()], Vec::new());
    script(
        &b,
        vec![0x4b, 0x80, 0x27, 0],
        report(
            10,
            &[(0, 0x4b), (1, 0x80), (2, 0x27), (3, 6), (8, 1), (9, 58)],
        ),
    );
    let (out, _) = b.run(poll_moondrop);
    assert_eq!(out[0].percent, Some(58));
    let b = Backend::new(vec![c.clone()], Vec::new());
    script(&b, vec![0x4b, 0x80, 0x31, 0], vec![0x4b, 0x80, 0x31, 1, 0]);
    assert!(!b.run(poll_moondrop).0[0].connected);
    c.path = "device".into();
    let b = Backend::new(vec![c], Vec::new());
    let (out, _) = b.run(poll_moondrop);
    assert!(out[0].charging);
    assert_eq!(out[0].via, "USB cable");
    assert_eq!(out[0].percent, None);
}
fn eightbit_reply(lo: u8, value: u8) -> Vec<u8> {
    report(24, &[(0, 2), (1, 4), (4, lo), (5, 1), (18, value)])
}
#[test]
fn eightbitdo_vendor_remembers_last_level_across_dock_transition() {
    let b = Backend::new(vec![collection(0x2dc8, 0x6013, 0xff7a, 1)], Vec::new());
    script(&b, vec![0x81, 4, 0x20, 1], eightbit_reply(0x20, 1));
    script(
        &b,
        vec![0x81, 4, 0x21, 1, 0, 0, 6],
        eightbit_reply(0x21, 0x80 | 63),
    );
    let mut memory = DriverMemory::default();
    let (out, _) = b.run_at(poll_eightbitdo, &mut memory, 1000);
    assert_eq!(out[0].percent, Some(63));
    assert!(out[0].charging);
    script(&b, vec![0x81, 4, 0x20, 1], eightbit_reply(0x20, 0));
    let mut info = eightbit_reply(0, 0);
    info[22..24].copy_from_slice(&0x6013u16.to_le_bytes());
    script(&b, vec![0x81, 4, 0, 1], info);
    let (out, _) = b.run_at(poll_eightbitdo, &mut memory, 2000);
    assert!(out[0].asleep);
    assert_eq!(out[0].key, "8bitdo:ultimate2");
    let mut info = eightbit_reply(0, 0);
    info[22..24].copy_from_slice(&0x6012u16.to_le_bytes());
    script(&b, vec![0x81, 4, 0, 1], info);
    let (out, _) = b.run_at(poll_eightbitdo, &mut memory, 3000);
    assert_eq!(out[0].percent, Some(63));
    assert!(out[0].charging);
    assert_eq!(out[0].via, "USB cable");
}
#[test]
fn eightbitdo_dinput_legacy_enable_and_ultimate2_short_reports() {
    let b = Backend::new(
        vec![collection(0x2dc8, 0x6003, 1, 5)],
        vec![report(15, &[(0, 1), (14, 0x80 | 42)])],
    );
    let (out, _) = b.run(poll_eightbitdo);
    assert_eq!(out[0].percent, Some(42));
    assert!(out[0].charging);
    assert!(b.state.lock().unwrap().calls.contains(&Op::GetFeature(6)));
    let b = Backend::new(
        vec![collection(0x2dc8, 0x6012, 1, 5)],
        vec![
            report(15, &[(0, 1), (14, 99)]),
            report(34, &[(0, 1), (14, 0)]),
        ],
    );
    let (out, _) = b.run(poll_eightbitdo);
    assert_eq!(out[0].percent, Some(0));
    assert!(!out[0].charging);
}
