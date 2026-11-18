use super::*;
fn payload(r: &[u8], op: u8) -> Option<Vec<u8>> {
    if r.len() < 17
        || r[0] != 9
        || r[1] != op
        || r[2..5] != [0, 0, 0]
        || r[..17].iter().fold(0u8, |s, v| s.wrapping_add(*v)) != 0x55
        || !(1..=10).contains(&r[5])
    {
        return None;
    }
    Some(r[6..6 + usize::from(r[5])].to_vec())
}
fn query(feature: &mut dyn HidIo, input: &mut dyn HidIo, op: u8) -> Option<Vec<u8>> {
    let mut q = [0; 17];
    q[0] = 8;
    q[1] = op;
    q[16] = checksum55(&q[..16]);
    input.flush();
    feature.set_feature(&q).ok()?;
    let r = read_match(input, 400, |r| payload(r, op).is_some())?;
    payload(&r, op)
}
fn receiver_key(path: &str) -> String {
    let p = path.to_lowercase();
    let parts: Vec<_> = p.split('#').collect();
    if parts.len() < 4 {
        return p;
    }
    let mut hw = parts[1].to_string();
    if let Some(i) = hw.find("&col") {
        let end = hw[i..]
            .char_indices()
            .nth(6)
            .map_or(hw.len(), |(offset, _)| i + offset);
        hw.replace_range(i..end, "");
    }
    let inst = parts[2].rsplit_once('&').map_or(parts[2], |(head, _)| head);
    format!("{hw}#{inst}")
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x3367, 0x1961) {
        return;
    }
    let inputs = ctx.find(0x3367, 0x1961, |c| {
        c.usage_page == 0xff01 && c.usage == 0 && c.in_len >= 17
    });
    for f in ctx.find(0x3367, 0x1961, |c| {
        c.usage_page == 0xff02 && c.usage == 2 && c.feature_len >= 17
    }) {
        let Some(i) = inputs
            .iter()
            .rfind(|i| receiver_key(&i.path) == receiver_key(&f.path))
        else {
            continue;
        };
        let Ok(mut feat) = ctx.open(&f, AccessMode::FeatureOnly) else {
            continue;
        };
        let Ok(mut input) = ctx.open(i, AccessMode::ReadWrite) else {
            continue;
        };
        let battery = query(&mut *feat, &mut *input, 4);
        let link = query(&mut *feat, &mut *input, 3);
        let Some(b) = battery.filter(|b| b[0] <= 100) else {
            continue;
        };
        let mut s = mouse("endgame:1961", "Endgame Gear XM2we", false);
        s.grace_secs = 1800;
        let charging = b.get(1) == Some(&1);
        if charging || link.is_some_and(|l| l[0] == 1) {
            s.percent = Some(b[0]);
            s.charging = charging;
        } else {
            s.asleep = true;
        }
        ctx.add(s, 0x3367, 0x1961);
        return;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_checksum() {
        let mut r = [0; 17];
        r[0] = 9;
        r[1] = 4;
        r[5] = 2;
        r[6] = 88;
        r[7] = 1;
        r[16] = checksum55(&r[..16]);
        assert_eq!(payload(&r, 4), Some(vec![88, 1]));
        r[16] ^= 1;
        assert_eq!(payload(&r, 4), None);
        for n in 0..17 {
            assert_eq!(payload(&r[..n], 4), None);
        }
    }
}
