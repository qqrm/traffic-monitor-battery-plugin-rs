//! Port of upstream mock-HID regression cases, including the Dareu, Arbiter and Semico
//! executables that upstream's Windows Makefile did not run. No physical HID is accessed.
use super::test_support::*;
use super::*;

fn dareu_collections(pid: u16, prefix: &str) -> Vec<HidCollection> {
    let mut input = collection(0x260d, pid, &format!("{prefix}-input"), 0xff01, 0, 17, 0, 0);
    input.iface = 1;
    let mut feature = collection(
        0x260d,
        pid,
        &format!("{prefix}-feature"),
        0xff02,
        2,
        0,
        0,
        17,
    );
    feature.iface = 1;
    vec![input, feature]
}
fn dareu_reply(pct: u8, charge: u8) -> Vec<u8> {
    let mut r = vec![0; 17];
    r[0] = 9;
    r[1] = 4;
    r[5] = 2;
    r[6] = pct;
    r[7] = charge;
    r[16] = 0xf1;
    r
}
#[test]
fn dareu_split_collections_golden_request_and_extreme_levels() {
    for (pct, charge) in [(73, 0), (0, 1), (100, 2)] {
        let mut rig = Rig::new(dareu_collections(0x1074, "r"));
        rig.reads("r-input", [dareu_reply(pct, charge)]);
        let out = rig.poll(poll_dareu);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].percent, Some(pct));
        assert_eq!(out[0].charging, charge != 0);
        assert_eq!(out[0].name, "DAREU EM901X");
        assert_eq!(out[0].key, "dareu:260D:1074");
        assert!(rig.claimed.contains(&(0x260d, 0x1074)));
        let opens = rig.backend.opened();
        assert_eq!(opens.len(), 2);
        assert_eq!(opens[0].1, AccessMode::ReadWrite);
        assert_eq!(opens[1].1, AccessMode::FeatureOnly);
        let mut expected = vec![0; 17];
        expected[0] = 8;
        expected[1] = 4;
        expected[16] = 0x49;
        assert_eq!(
            rig.backend.features_sent(),
            vec![("r-feature".into(), expected)]
        );
        assert!(rig.backend.writes().is_empty());
    }
}
#[test]
fn dareu_skips_malformed_frames_and_stops_after_32() {
    let valid = dareu_reply(41, 0);
    let mut frames = vec![vec![], vec![9, 4], vec![0; 18]];
    for index in [0, 1, 2, 6] {
        let mut r = valid.clone();
        r[index] = 255;
        frames.push(r);
    }
    frames.push(valid.clone());
    let mut rig = Rig::new(dareu_collections(0x1074, "r"));
    rig.reads("r-input", frames);
    assert_eq!(rig.poll(poll_dareu)[0].percent, Some(41));
    let mut rig = Rig::new(dareu_collections(0x1074, "r"));
    rig.reads(
        "r-input",
        std::iter::repeat_n(vec![0; 17], 32).chain([valid]),
    );
    assert!(rig.poll(poll_dareu).is_empty());
    assert!(rig.claimed.is_empty());
    assert_eq!(
        rig.backend
            .ops()
            .iter()
            .filter(|o| matches!(o, Op::Read(_, _)))
            .count(),
        32
    );
}
#[test]
fn dareu_cable_wins_and_silent_cable_falls_back() {
    let colls = [
        dareu_collections(0x1074, "r"),
        dareu_collections(0x1090, "c"),
    ]
    .concat();
    let mut rig = Rig::new(colls.clone());
    rig.reads("r-input", [dareu_reply(60, 0)]);
    rig.reads("c-input", [dareu_reply(90, 1)]);
    let out = rig.poll(poll_dareu);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].via, "USB cable");
    assert_eq!(out[0].percent, Some(90));
    assert_eq!(rig.backend.opened().len(), 2);
    let mut rig = Rig::new(colls);
    rig.reads("r-input", [dareu_reply(60, 0)]);
    let out = rig.poll(poll_dareu);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].percent, Some(60));
    assert_eq!(out[0].via, "2.4 GHz receiver");
}
#[test]
fn dareu_does_not_probe_ambiguous_or_wrong_collections() {
    for field in 0..10 {
        let mut colls = dareu_collections(0x1074, "r");
        match field {
            0 => colls[0].vid = 1,
            1 => colls[0].pid = 1,
            2 => colls[0].iface = 2,
            3 => colls[0].usage_page = 1,
            4 => colls[0].usage = 1,
            5 => colls[0].in_len = 18,
            6 => colls[1].iface = 0,
            7 => colls[1].usage = 1,
            8 => colls[1].feature_len = 18,
            _ => colls.push(colls[0].clone()),
        }
        let mut rig = Rig::new(colls);
        assert!(rig.poll(poll_dareu).is_empty());
        assert!(rig.backend.opened().is_empty(), "field {field}");
    }
}
#[test]
fn dareu_short_circuits_transport_failures() {
    let mut rig = Rig::new(dareu_collections(0x1074, "r"));
    rig.backend.script("r-input", |s| s.fail_open = true);
    assert!(rig.poll(poll_dareu).is_empty());
    assert_eq!(rig.backend.opened().len(), 1);
    assert!(rig.backend.features_sent().is_empty());
    let mut rig = Rig::new(dareu_collections(0x1074, "r"));
    rig.backend
        .script("r-feature", |s| s.fail_set_feature = true);
    assert!(rig.poll(poll_dareu).is_empty());
    assert!(
        !rig.backend
            .ops()
            .iter()
            .any(|o| matches!(o, Op::Read(_, _)))
    );
}
fn drivercore(vid: u16, pid: u16, path: &str) -> HidCollection {
    collection(vid, pid, path, 0xffff, 0, 0, 0, 65)
}
fn drivercore_reply(status: u8, pct: u8, charge: u8) -> Vec<u8> {
    let mut r = vec![0; 65];
    r[1] = status;
    r[3] = 2;
    r[4] = 2;
    r[6] = 0x83;
    r[7] = charge;
    r[8] = pct;
    r
}
#[test]
fn arbiter_model_mapping_header_variants_and_golden_query() {
    for (pid, key, name) in [
        (0xa, "000A", "Arbiter Studio Akitsu"),
        (0x39, "0039", "Arbiter Studio Akitsu 3950"),
        (0x67, "0067", "Arbiter Studio Akitsu Medium"),
    ] {
        for headerless in [false, true] {
            let mut rig = Rig::new(vec![drivercore(0x373e, pid, "a")]);
            let mut r = drivercore_reply(0xa2, 68, 1);
            if headerless {
                r.remove(0);
            }
            rig.features("a", [r]);
            let out = rig.poll(poll_arbiter);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].name, name);
            assert_eq!(out[0].key, format!("arbiter:373E:{key}"));
            assert_eq!(out[0].percent, Some(68));
            assert!(out[0].charging);
            assert_eq!(out[0].grace_secs, 1800);
            let mut q = vec![0; 65];
            q[3] = 2;
            q[4] = 2;
            q[6] = 0x83;
            assert_eq!(rig.backend.features_sent(), vec![("a".into(), q)]);
            assert_eq!(rig.backend.opened()[0].1, AccessMode::FeatureOnly);
        }
    }
}
#[test]
fn arbiter_cable_uses_receiver_identity_and_suppresses_receiver() {
    let mut rig = Rig::new(vec![
        drivercore(0x373e, 0x67, "r"),
        drivercore(0x373e, 0x66, "c"),
    ]);
    rig.features("c", [drivercore_reply(0xa1, 100, 1)]);
    let out = rig.poll(poll_arbiter);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, "arbiter:373E:0067");
    assert_eq!(out[0].via, "USB cable");
    assert_eq!(out[0].grace_secs, 1800);
    assert!(rig.claimed.contains(&(0x373e, 0x67)));
    assert_eq!(rig.backend.opened().len(), 1);
}
#[test]
fn arbiter_sleep_zero_and_silent_devices_reserve_their_ids() {
    for (status, pct, asleep, connected) in [(0xa0, 77, true, true), (0xa1, 0, false, false)] {
        let mut rig = Rig::new(vec![drivercore(0x373e, 0x67, "a")]);
        rig.features("a", [drivercore_reply(status, pct, 0)]);
        let out = rig.poll(poll_arbiter);
        assert_eq!(out[0].percent, None);
        assert_eq!(out[0].asleep, asleep);
        assert_eq!(out[0].connected, connected);
    }
    let mut rig = Rig::new(vec![drivercore(0x373e, 0x67, "a")]);
    rig.features("a", std::iter::repeat_n(drivercore_reply(0, 99, 0), 6));
    assert!(rig.poll(poll_arbiter).is_empty());
    assert!(rig.claimed.contains(&(0x373e, 0x67)));
    assert_eq!(rig.backend.features_sent().len(), 2);
    assert_eq!(
        rig.backend
            .ops()
            .iter()
            .filter(|o| matches!(o, Op::GetFeature(_, _)))
            .count(),
        6
    );
    rig.features("a", [drivercore_reply(0xa1, 80, 0)]);
    assert!(rig.poll(poll_lamzu).is_empty());
    assert_eq!(rig.backend.opened().len(), 1);
}
#[test]
fn arbiter_and_lamzu_coexist_without_model_misidentification() {
    let mut rig = Rig::new(vec![
        drivercore(0x373e, 0x67, "a"),
        drivercore(0x373e, 0x16, "l"),
    ]);
    rig.features("a", [drivercore_reply(0xa1, 68, 0)]);
    rig.features("l", [drivercore_reply(0xa1, 90, 0)]);
    assert_eq!(
        rig.poll(poll_arbiter)[0].name,
        "Arbiter Studio Akitsu Medium"
    );
    let out = rig.poll(poll_lamzu);
    assert_eq!(out.len(), 1);
    assert!(out[0].name.starts_with("LAMZU"));
    assert_eq!(out[0].percent, Some(90));
}
fn semico_collection(pid: u16, path: &str) -> HidCollection {
    collection(0x1a2c, pid, path, 0xff02, 2, 65, 65, 0)
}
fn semico_reply(pct: u8, state: u8) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[..7].copy_from_slice(&[0xaa, 0x55, 0xcc, 0x33, 0xe, pct, state]);
    r
}
#[test]
fn semico_dongle_priority_identity_and_read_only_query() {
    let mut rig = Rig::new(vec![
        semico_collection(0xa034, "c"),
        semico_collection(0x8fff, "r"),
    ]);
    rig.reads("r", [vec![1, 2, 3], semico_reply(96, 1)]);
    let out = rig.poll(poll_semico);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].name, "Attack Shark X98");
    assert_eq!(out[0].key, "semico:1A2C");
    assert_eq!(out[0].percent, Some(96));
    assert!(!out[0].charging);
    assert_eq!(out[0].via, "2.4 GHz receiver");
    assert_eq!(out[0].grace_secs, 1800);
    assert_eq!(rig.backend.opened().len(), 1);
    assert!(rig.claimed.contains(&(0x1a2c, 0xa034)));
    let mut q = vec![0; 65];
    q[1..6].copy_from_slice(&[0xaa, 0x55, 0xcc, 0x33, 0xe]);
    assert_eq!(rig.backend.writes(), vec![("r".into(), q, 500)]);
}
#[test]
fn semico_offline_dongle_falls_back_to_cable_without_guessing_charge() {
    let mut rig = Rig::new(vec![
        semico_collection(0x8fff, "r"),
        semico_collection(0xa036, "c"),
    ]);
    rig.reads("r", [semico_reply(0, 0)]);
    rig.reads("c", [semico_reply(100, 3)]);
    let out = rig.poll(poll_semico);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].name, "AJAZZ AK820 Max Plus");
    assert_eq!(out[0].via, "USB cable");
    assert_eq!(out[0].percent, Some(100));
    assert!(!out[0].charging);
}
#[test]
fn semico_all_offline_is_explicit_and_malformed_is_not_claimed() {
    let mut rig = Rig::new(vec![semico_collection(0x8fff, "r")]);
    rig.reads("r", [semico_reply(255, 0)]);
    let out = rig.poll(poll_semico);
    assert_eq!(out.len(), 1);
    assert!(!out[0].connected);
    assert_eq!(out[0].percent, None);
    for r in [semico_reply(101, 1), semico_reply(90, 4), vec![0; 6]] {
        let mut rig = Rig::new(vec![semico_collection(0x8fff, "r")]);
        rig.reads("r", [r]);
        assert!(rig.poll(poll_semico).is_empty());
        assert!(rig.claimed.is_empty());
    }
}
fn cherry_collection(pid: u16, path: &str) -> HidCollection {
    collection(0x046a, pid, path, 0xff1c, 0x92, 64, 64, 0)
}
fn cherry_reply(pct: u8, usb: u8) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[0] = 4;
    r[3] = 0x1a;
    r[8] = pct;
    r[9] = usb;
    r
}
#[test]
fn cherry_resends_once_then_accepts_status_and_silent_stays_unclaimed() {
    let mut rig = Rig::new(vec![cherry_collection(0xea, "r")]);
    rig.backend.script("r", |s| {
        s.write_bursts.extend([vec![], vec![cherry_reply(64, 0)]])
    });
    assert_eq!(rig.poll(poll_cherry)[0].percent, Some(64));
    let writes = rig.backend.writes();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].1, writes[1].1);
    assert_eq!(writes[0].2, 300);
    let mut rig = Rig::new(vec![cherry_collection(0xea, "r")]);
    assert!(rig.poll(poll_cherry).is_empty());
    assert!(rig.claimed.is_empty());
    assert_eq!(rig.backend.writes().len(), 2);
}
#[test]
fn cherry_cable_wins_and_unknown_battery_is_asleep() {
    let mut rig = Rig::new(vec![
        cherry_collection(0xea, "r"),
        cherry_collection(0xe3, "c"),
    ]);
    rig.reads("c", [cherry_reply(91, 1)]);
    let out = rig.poll(poll_cherry);
    assert_eq!(out[0].via, "USB cable");
    assert_eq!(out[0].key, "cherry:mx30s");
    assert!(out[0].charging);
    assert_eq!(rig.backend.opened().len(), 1);
    let mut rig = Rig::new(vec![cherry_collection(0xea, "r")]);
    rig.reads("r", [vec![4, 0, 0, 0x1a], cherry_reply(255, 0)]);
    let out = rig.poll(poll_cherry);
    assert!(out[0].asleep);
    assert_eq!(out[0].percent, None);
}
fn keychron_collection(pid: u16) -> HidCollection {
    let mut c = collection(0x3434, pid, "k", 0xff0a, 1, 65, 65, 0);
    c.product = "Keychron 4K Link".into();
    c
}
fn keychron_reply(cmd: u8, sub: u8) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[0] = cmd;
    r[2] = 0x81;
    r[3] = sub;
    r
}
#[test]
fn keychron_4k_model_charging_and_all_three_golden_requests() {
    let mut first = keychron_reply(1, 1);
    first[6] = 0x12;
    first[7] = 5;
    let mut battery = keychron_reply(0x41, 1);
    battery[5] = 1;
    battery[6] = 73;
    let mut model = keychron_reply(0x40, 0);
    model[4] = 0x21;
    model[5] = 6;
    let mut rig = Rig::new(vec![keychron_collection(0xd038)]);
    rig.reads("k", [first, battery, model]);
    let out = rig.poll(poll_keychron);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].name, "Keychron M4 4K");
    assert_eq!(out[0].percent, Some(73));
    assert!(out[0].charging);
    let writes = rig.backend.writes();
    assert_eq!(writes.len(), 3);
    for ((_, q, _), (cmd, sub, sum)) in
        writes
            .iter()
            .zip([(1, 1, 0x1e), (0x41, 1, 0xde), (0x40, 0, 0xe0)])
    {
        let mut expected = vec![0; 65];
        expected[1] = cmd;
        expected[3] = 0x81;
        expected[4] = sub;
        expected[64] = sum;
        assert_eq!(*q, expected);
    }
}
#[test]
fn keychron_8k_prefers_classic_tag_and_does_not_send_4k_model_query() {
    let mut first = keychron_reply(1, 1);
    first[6..8].copy_from_slice(&[0x34, 0x34]);
    first[10] = 1;
    first[11] = 64;
    let mut rig = Rig::new(vec![keychron_collection(0xd028)]);
    rig.reads("k", [first]);
    let out = rig.poll(poll_keychron);
    assert_eq!(out[0].percent, Some(64));
    assert!(out[0].charging);
    assert_eq!(rig.backend.writes().len(), 1);
    let mut first = keychron_reply(1, 1);
    first[6..8].copy_from_slice(&[0x2d, 0x36]);
    let mut battery = keychron_reply(0x41, 1);
    battery[10] = 3;
    battery[11] = 81;
    let mut rig = Rig::new(vec![keychron_collection(0xd028)]);
    rig.reads("k", [first, battery]);
    let out = rig.poll(poll_keychron);
    assert_eq!(out[0].percent, Some(81));
    assert!(!out[0].charging);
    assert_eq!(rig.backend.writes().len(), 2);
}
#[test]
fn keychron_4k_rejects_invalid_level_before_model_query() {
    for pct in [0, 101, 255] {
        let first = keychron_reply(1, 1);
        let mut battery = keychron_reply(0x41, 1);
        battery[6] = pct;
        let mut rig = Rig::new(vec![keychron_collection(0xd038)]);
        rig.reads("k", [first, battery]);
        assert!(rig.poll(poll_keychron).is_empty());
        assert_eq!(rig.backend.writes().len(), 2);
        assert!(rig.claimed.is_empty());
    }
}
#[test]
fn keychron_legacy_hardware_identity_and_request() {
    let c = collection(0x3434, 0xd030, "k", 0x8c, 1, 33, 33, 1001);
    let mut r = vec![0; 1001];
    r[..8].copy_from_slice(&[0x51, 6, 1, 0, 0x34, 0x34, 0x33, 0xd0]);
    r[11] = 87;
    let mut rig = Rig::new(vec![c.clone()]);
    rig.features("k", [r.clone()]);
    let out = rig.poll(poll_keychron);
    assert_eq!(out[0].name, "Keychron M3");
    assert_eq!(out[0].key, "keychron:D033");
    assert_eq!(out[0].percent, Some(87));
    assert_eq!(
        rig.backend.features_sent(),
        vec![("k".into(), vec![0x51, 6])]
    );
    assert!(rig.backend.writes().is_empty());
    for index in [2, 4, 11] {
        let mut bad = r.clone();
        bad[index] = 255;
        let mut rig = Rig::new(vec![c.clone()]);
        rig.features("k", [bad]);
        assert!(rig.poll(poll_keychron).is_empty());
    }
}
fn machenike_collection(cable: bool) -> HidCollection {
    let mut c = collection(
        0x248a,
        if cable { 0xff4e } else { 0xff4c },
        if cable { "c" } else { "r" },
        0x8c,
        1,
        33,
        33,
        1001,
    );
    c.iface = if cable { 2 } else { 1 };
    c.product = "L7 Mix".into();
    c
}
fn machenike_reply(cable: bool, pct: u8, online: bool) -> Vec<u8> {
    let mut r = vec![0; 21];
    r[..13].copy_from_slice(&[
        0x51,
        6,
        1,
        0,
        0x8a,
        0x24,
        0x4e,
        0xff,
        5,
        1,
        if cable {
            0
        } else if online {
            9
        } else {
            1
        },
        pct,
        u8::from(cable),
    ]);
    r
}
#[test]
fn machenike_captured_wireless_and_cable_override_feature_length() {
    for (cable, pct) in [(false, 64), (true, 74), (false, 0), (false, 100)] {
        let mut rig = Rig::new(vec![machenike_collection(cable)]);
        let path = if cable { "c" } else { "r" };
        rig.features(path, [machenike_reply(cable, pct, true)]);
        let out = rig.poll(poll_machenike);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].percent, Some(pct));
        assert_eq!(out[0].charging, cable);
        assert_eq!(rig.backend.opened()[0].0.feature_len, 21);
        let mut q = vec![0; 21];
        q[0] = 0x51;
        q[1] = 6;
        assert_eq!(rig.backend.features_sent(), vec![(path.into(), q)]);
    }
}
#[test]
fn machenike_offline_is_not_cached_battery_and_cable_has_stable_key() {
    let mut rig = Rig::new(vec![machenike_collection(false)]);
    rig.features("r", [machenike_reply(false, 64, false)]);
    let out = rig.poll(poll_machenike);
    assert!(!out[0].connected);
    assert_eq!(out[0].percent, None);
    assert!(!out[0].charging);
    let key = out[0].key.clone();
    let mut rig = Rig::new(vec![
        machenike_collection(false),
        machenike_collection(true),
    ]);
    rig.features("c", [machenike_reply(true, 74, true)]);
    let out = rig.poll(poll_machenike);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, key);
    assert!(rig.claimed.contains(&(0x248a, 0xff4c)));
    assert_eq!(rig.backend.opened().len(), 1);
}
#[test]
fn machenike_malformed_reports_are_skipped_and_transport_failure_reserves() {
    let valid = machenike_reply(false, 64, true);
    let mut frames = Vec::new();
    for index in [0, 1, 6, 10, 11, 12] {
        let mut r = valid.clone();
        r[index] = 255;
        frames.push(r);
    }
    frames.push(vec![0; 12]);
    frames.push(valid);
    let mut rig = Rig::new(vec![machenike_collection(false)]);
    rig.features("r", frames);
    assert_eq!(rig.poll(poll_machenike)[0].percent, Some(64));
    let mut rig = Rig::new(vec![machenike_collection(false)]);
    rig.backend.script("r", |s| s.fail_open = true);
    assert!(rig.poll(poll_machenike).is_empty());
    assert!(rig.claimed.contains(&(0x248a, 0xff4c)));
    assert!(rig.backend.features_sent().is_empty());
}
#[test]
fn niceboy_captured_voltage_and_asleep_status() {
    let c = collection(0x248a, 0xfa02, "n", 1, 0, 33, 33, 0);
    let mut rig = Rig::new(vec![c.clone()]);
    rig.reads("n", [vec![5, 0x24, 0xfa, 0x48, 0xea, 3, 0]]);
    let out = rig.poll(poll_niceboy);
    assert_eq!(out[0].percent, Some(90));
    assert_eq!(out[0].millivolts, 4133);
    assert_eq!(out[0].name, "Niceboy MW400");
    assert_eq!(
        rig.backend.writes(),
        vec![("n".into(), vec![5, 0x24, 0xfa, 0x48], 500)]
    );
    let mut rig = Rig::new(vec![c]);
    rig.reads("n", [vec![5, 0, 0xfa, 0x48, 0, 0, 0]]);
    let out = rig.poll(poll_niceboy);
    assert!(out[0].asleep);
    assert_eq!(out[0].percent, None);
}
fn modern_reply(pct: u8) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[..12].copy_from_slice(&[0x4d, 1, 1, 16, 0, 9, 0, 0, 0x37, 0x38, 0x26, 0x40]);
    r[18] = 2;
    r[20] = pct;
    r[24] = r[2..24].iter().fold(0, |s, v| s ^ v);
    r
}
#[test]
fn mchose_modern_captured_status_golden_query_and_no_link() {
    let c = collection(0x3837, 0x1014, "m", 0xff01, 1, 64, 64, 0);
    let mut rig = Rig::new(vec![c.clone()]);
    rig.reads("m", [modern_reply(29)]);
    let out = rig.poll(poll_mchose_modern);
    assert_eq!(out[0].percent, Some(29));
    assert_eq!(out[0].key, "mchose:3837:1014");
    let mut q = vec![0; 64];
    q[..9].copy_from_slice(&[0x4d, 1, 1, 0, 0, 9, 0, 0, 8]);
    assert_eq!(rig.backend.writes(), vec![("m".into(), q, 500)]);
    let mut r = modern_reply(29);
    r[3] = 1;
    r[8] = 255;
    let mut rig = Rig::new(vec![c]);
    rig.reads("m", [r]);
    let out = rig.poll(poll_mchose_modern);
    assert!(out[0].asleep);
    assert_eq!(out[0].percent, None);
}
#[test]
fn mchose_modern_retries_three_times_and_rejects_corruption() {
    let c = collection(0x3837, 0x1014, "m", 0xff01, 1, 64, 64, 0);
    let mut bad = modern_reply(29);
    bad[24] ^= 255;
    let mut rig = Rig::new(vec![c]);
    rig.reads("m", [bad, modern_reply(101)]);
    assert!(rig.poll(poll_mchose_modern).is_empty());
    assert_eq!(rig.backend.writes().len(), 3);
    assert!(rig.claimed.is_empty());
}
fn finalmouse_reply(id: u8, cmd: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[0] = id;
    r[1] = 2 + data.len() as u8;
    r[2] = cmd;
    r[3] = data.len() as u8;
    r[4..4 + data.len()].copy_from_slice(data);
    r
}
#[test]
fn finalmouse_ulx_burst_soc_priority_and_read_only_gets() {
    let c = collection(0x361d, 0x100, "f", 0xff00, 1, 64, 64, 0);
    let mut rig = Rig::new(vec![c]);
    rig.reads(
        "f",
        [
            finalmouse_reply(3, 10, b"1.0"),
            finalmouse_reply(5, 5, &3880u16.to_le_bytes()),
            finalmouse_reply(5, 38, &[64, 0x2c, 0xf]),
            finalmouse_reply(5, 37, &[1]),
        ],
    );
    let out = rig.poll(poll_finalmouse);
    assert_eq!(out[0].percent, Some(64));
    assert_eq!(out[0].millivolts, 3884);
    assert!(out[0].charging);
    assert_eq!(out[0].grace_secs, 1800);
    assert_eq!(out[0].key, "finalmouse:0100");
    assert_eq!(
        rig.backend.writes(),
        vec![
            ("f".into(), vec![4, 2, 0x95, 0], 500),
            ("f".into(), vec![4, 2, 0xe0, 0], 500)
        ]
    );
}
#[test]
fn finalmouse_slx_waits_for_soc_and_unlinked_has_no_level() {
    let c = collection(0x361d, 0x300, "f", 0xff00, 2, 64, 64, 0);
    let mut rig = Rig::new(vec![c.clone()]);
    rig.reads(
        "f",
        [
            finalmouse_reply(2, 5, &3880u16.to_le_bytes()),
            finalmouse_reply(2, 37, &[0]),
            finalmouse_reply(2, 38, &[82, 0x10, 0x10]),
        ],
    );
    let out = rig.poll(poll_finalmouse);
    assert_eq!(out[0].percent, Some(82));
    assert!(!out[0].charging);
    assert_eq!(rig.backend.writes()[0].1, vec![1, 2, 0xb9, 0]);
    let mut rig = Rig::new(vec![c]);
    rig.reads("f", [finalmouse_reply(2, 36, &[0])]);
    let out = rig.poll(poll_finalmouse);
    assert!(out[0].asleep);
    assert_eq!(out[0].percent, None);
}
#[test]
fn finalmouse_rejects_inflated_frames_and_invalid_voltage_without_panic() {
    let c = collection(0x361d, 0x100, "f", 0xff00, 1, 64, 64, 0);
    let mut rig = Rig::new(vec![c]);
    rig.reads(
        "f",
        [
            vec![5, 255, 38, 255],
            finalmouse_reply(5, 38, &[101, 0, 0]),
            finalmouse_reply(5, 5, &5000u16.to_le_bytes()),
            finalmouse_reply(5, 37, &[1]),
        ],
    );
    assert!(rig.poll(poll_finalmouse).is_empty());
    assert!(rig.claimed.is_empty());
}
fn ninjutso_reply(pct: u8, charge: u8, online: u8) -> Vec<u8> {
    let mut r = vec![0; 32];
    r[0] = 5;
    r[1] = 0x15;
    r[9] = pct;
    r[10] = charge;
    r[12] = online;
    r
}
#[test]
fn ninjutso_sora_cable_online_override_zero_means_full_and_exact_query() {
    for (pid, pct, online, expect) in [
        (0xae1c, 91, 1, 91),
        (0xae11, 73, 0, 73),
        (0xae1c, 0, 1, 100),
        (0xae11, 0, 0, 100),
    ] {
        let mut rig = Rig::new(vec![collection(0x1915, pid, "n", 0xffa0, 1, 0, 0, 32)]);
        rig.features("n", [ninjutso_reply(pct, 1, online)]);
        let out = rig.poll(poll_ninjutso);
        assert!(out[0].connected);
        assert_eq!(out[0].percent, Some(expect));
        assert!(out[0].charging);
        let mut q = vec![0; 32];
        q[0] = 5;
        q[1] = 0x15;
        q[4] = 1;
        assert_eq!(rig.backend.features_sent(), vec![("n".into(), q)]);
    }
}
#[test]
fn ninjutso_ten_queries_online_battery_and_charging_in_order() {
    let mut rig = Rig::new(vec![collection(0x093a, 0xeb01, "n", 0xff01, 1, 0, 0, 16)]);
    let replies = [(0x13, 1), (0x12, 63), (0x11, 1)].map(|(cmd, value)| {
        let mut r = vec![0; 16];
        r[0] = 6;
        r[1] = cmd;
        r[8] = value;
        r
    });
    rig.features("n", replies);
    let out = rig.poll(poll_ninjutso);
    assert_eq!(out[0].percent, Some(63));
    assert!(out[0].charging);
    let sent = rig.backend.features_sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(
        sent.iter().map(|(_, q)| q[1]).collect::<Vec<_>>(),
        [0x13, 0x12, 0x11]
    );
}
#[test]
fn sprime_full_flag_differs_from_sora_zero_semantics() {
    let mut r = ninjutso_reply(42, 1, 1);
    r[11] = 1;
    let mut rig = Rig::new(vec![collection(0x1915, 0xac1c, "s", 0xffa0, 1, 0, 0, 32)]);
    rig.features("s", [r]);
    let out = rig.poll(poll_sprime);
    assert_eq!(out[0].percent, Some(100));
    assert!(!out[0].charging);
}
fn vaxee_reply(cmd: u8, value: u8) -> Vec<u8> {
    vec![0xe, 0xa5, cmd, 0, 1, value]
}
#[test]
fn vaxee_five_percent_units_and_disappearance_end_grace() {
    let mut rig = Rig::new(vec![collection(0x3057, 0x1002, "v", 0xff05, 1, 0, 0, 64)]);
    rig.features("v", [vaxee_reply(0xb, 13), vaxee_reply(0x10, 1)]);
    let out = rig.poll(poll_vaxee);
    assert_eq!(out[0].percent, Some(65));
    assert!(out[0].charging);
    let key = out[0].key.clone();
    let sent = rig.backend.features_sent();
    assert_eq!(sent.len(), 2);
    for ((_, q), cmd) in sent.iter().zip([0xb, 0x10]) {
        assert_eq!(&q[..5], &[0xe, 0xa5, cmd, 1, 1]);
        assert!(q[5..].iter().all(|b| *b == 0));
    }
    rig.reset_poll();
    rig.colls.clear();
    let out = rig.poll(poll_vaxee);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, key);
    assert!(!out[0].connected);
    assert_eq!(out[0].percent, None);
    assert!(!out[0].charging);
}
#[test]
fn vaxee_retries_invalid_level_only_twice() {
    let mut rig = Rig::new(vec![collection(0x3057, 0x2002, "v", 0xff05, 1, 0, 0, 64)]);
    rig.features("v", [vaxee_reply(0xb, 21), vaxee_reply(0xb, 255)]);
    assert!(rig.poll(poll_vaxee).is_empty());
    assert_eq!(rig.backend.features_sent().len(), 2);
    assert!(rig.claimed.is_empty());
}
fn rapoo_status(cable: bool, pct: u8) -> Vec<u8> {
    vec![
        7,
        if cable { 0x22 } else { 0x20 },
        3,
        0x20,
        3,
        0x20,
        3,
        if cable { 2 } else { 1 },
        pct,
        0,
        4,
        0x84,
        0,
        0x17,
        0x46,
        0,
        2,
        3,
        0xbc,
    ]
}
#[test]
fn rapoo_deduplicates_cable_and_receiver_without_sending_commands() {
    let mut rig = Rig::new(vec![
        collection(0x24ae, 0x1417, "r", 0xff00, 2, 19, 0, 0),
        collection(0x24ae, 0x4617, "c", 0xff00, 2, 19, 0, 0),
    ]);
    rig.reads("r", [vec![0xbc, 0], rapoo_status(false, 25)]);
    rig.reads("c", [rapoo_status(true, 27)]);
    let out = rig.poll(poll_rapoo);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, "rapoo:4617");
    assert_eq!(out[0].percent, Some(27));
    assert!(out[0].charging);
    assert_eq!(out[0].via, "USB cable");
    assert!(rig.backend.writes().is_empty());
    assert!(rig.backend.features_sent().is_empty());
}
#[test]
fn rapoo_retains_handles_drains_latest_and_releases_on_unplug() {
    let c = collection(0x24ae, 0x1417, "r", 0xff00, 2, 19, 0, 0);
    let mut rig = Rig::new(vec![c.clone()]);
    rig.reads("r", [rapoo_status(false, 98)]);
    assert_eq!(rig.poll(poll_rapoo)[0].percent, Some(98));
    assert_eq!(rig.backend.opened().len(), 1);
    rig.reset_poll();
    rig.reads("r", [rapoo_status(false, 98), rapoo_status(false, 97)]);
    assert_eq!(rig.poll(poll_rapoo)[0].percent, Some(97));
    assert!(rig.backend.opened().is_empty());
    assert_eq!(rig.memory.handles.len(), 1);
    rig.reset_poll();
    rig.colls.clear();
    assert!(rig.poll(poll_rapoo).is_empty());
    assert!(rig.memory.handles.is_empty());
    rig.colls.push(c);
    rig.reads("r", [rapoo_status(false, 96)]);
    assert_eq!(rig.poll(poll_rapoo)[0].percent, Some(96));
    assert_eq!(rig.backend.opened().len(), 1);
}
#[test]
fn rapoo_legacy_unknown_charging_level_retains_receiver_value() {
    let mut rig = Rig::new(vec![
        collection(0x24ae, 0x1215, "r", 0xff00, 2, 7, 0, 0),
        collection(0x24ae, 0x4415, "c", 0xff00, 2, 7, 0, 0),
    ]);
    rig.reads("r", [vec![0xbb, 0xb0, 0x81, 0x20, 3, 1, 37]]);
    rig.reads("c", [vec![0xbb, 0xb0, 0x81, 0x20, 3, 2, 0x7f]]);
    let out = rig.poll(poll_rapoo);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].percent, Some(37));
    assert!(out[0].charging);
    assert_eq!(out[0].via, "USB cable");
}
#[test]
fn atk_keyboard_receiver_throttle_is_per_engine_and_cache_survives() {
    let mut c = collection(0x320f, 0x5088, "a", 0xff1c, 0x92, 32, 32, 0);
    c.product = "ATK V75X 2.4G Dongle  ".into();
    let mut r = vec![0; 32];
    r[0] = 4;
    r[1] = 1;
    r[3] = 0x1a;
    r[8] = 83;
    r[9] = 2;
    let mut rig = Rig::new(vec![c.clone()]);
    rig.reads("a", [r.clone()]);
    assert_eq!(rig.poll_at(poll_atk_keyboard, 1000)[0].percent, Some(83));
    assert_eq!(rig.backend.writes().len(), 1);
    rig.reset_poll();
    let out = rig.poll_at(poll_atk_keyboard, 600_999);
    assert_eq!(out[0].percent, Some(83));
    assert!(out[0].charging);
    assert!(rig.backend.opened().is_empty());
    rig.reset_poll();
    r[1] = 2;
    r[8] = 82;
    rig.reads("a", [r]);
    assert_eq!(rig.poll_at(poll_atk_keyboard, 601_000)[0].percent, Some(82));
    assert_eq!(rig.backend.writes()[0].1[1], 2);
    let mut another = Rig::new(vec![c]);
    assert!(another.poll_at(poll_atk_keyboard, 1001)[0].asleep);
    assert_eq!(another.backend.writes()[0].1[1], 1);
}
#[test]
fn unsupported_hid_collections_are_never_opened_by_any_peripheral_driver() {
    let drivers: [fn(&mut PollContext<'_>); 36] = [
        poll_glorious,
        poll_aula,
        poll_dareu,
        poll_darmoshark,
        poll_atk_keyboard,
        poll_pulsar,
        poll_atk_bitmouse,
        poll_kysona,
        poll_keychron,
        poll_cherry,
        poll_arbiter,
        poll_lamzu,
        poll_endgame,
        poll_endgame_we,
        poll_vaxee,
        poll_wlmouse,
        poll_finalmouse,
        poll_ninjutso,
        poll_sprime,
        poll_rongyuan,
        poll_sonix,
        poll_semico,
        poll_zowie,
        poll_royal_kludge,
        poll_mchose,
        poll_rapoo,
        poll_areson,
        poll_mchose_g3,
        poll_msi,
        poll_machenike,
        poll_niceboy,
        poll_mchose_modern,
        poll_misc_mice,
        poll_fantech,
        poll_nzxt,
        poll_coolermaster,
    ];
    for poll in drivers {
        let mut rig = Rig::new(vec![collection(
            0xdead,
            0xbeef,
            "unrelated",
            1,
            2,
            65,
            65,
            65,
        )]);
        assert!(rig.poll(poll).is_empty());
        assert!(rig.backend.opened().is_empty());
    }
}
