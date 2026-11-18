//! Samsung RFCOMM framing; port of upstream GalaxyBuds parser and GalaxyBudsClient's
//! CRC-16/XMODEM protocol. No outgoing command is needed for these status reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
}
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}
fn level(v: u8) -> Option<u8> {
    (1..=100).contains(&v).then_some(v)
}
pub fn find_status(data: &[u8], legacy: bool) -> Option<Status> {
    let (start, end) = if legacy { (0xfe, 0xee) } else { (0xfd, 0xdd) };
    let mut result = None;
    let mut i = 0;
    while i + 6 <= data.len() {
        if data[i] != start {
            i += 1;
            continue;
        }
        let header = u16::from_le_bytes([data[i + 1], data[i + 2]]);
        if !legacy && header & 0x2000 != 0 {
            i += 1;
            continue;
        }
        let len = if legacy {
            usize::from(data[i + 2])
        } else {
            usize::from(header & 0x3ff)
        };
        if len < 3 || i + 3 + len >= data.len() || data[i + 3 + len] != end {
            i += 1;
            continue;
        }
        let body = &data[i + 3..i + 3 + len];
        if crc16(&body[..len - 2]) != u16::from_le_bytes([body[len - 2], body[len - 1]]) {
            i += 1;
            continue;
        }
        let p = &body[1..len - 2];
        let status = match body[0] {
            0x61 if p.len() >= 4 => Some(Status {
                left: level(p[2]),
                right: level(p[3]),
                case: if !legacy {
                    p.get(7).copied().and_then(level)
                } else {
                    None
                },
            }),
            0x60 if p.len() >= 3 => Some(Status {
                left: level(p[1]),
                right: level(p[2]),
                case: if !legacy {
                    p.get(6).copied().and_then(level)
                } else {
                    None
                },
            }),
            _ => None,
        };
        if status.is_some() {
            result = status;
            i += 4 + len;
        } else {
            i += 1;
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    const ORIGINAL: &[u8] = &[
        0xfe, 1, 0x12, 0x61, 3, 0, 0x46, 0x5f, 1, 0, 0, 0, 0, 2, 1, 7, 0, 0x22, 1, 0xa5, 0x75, 0xee,
    ];
    const PLUS: &[u8] = &[
        0xfd, 0x1b, 0x10, 0x61, 0x0d, 0, 0x57, 0x54, 1, 0, 0x11, 0x65, 0, 0, 0, 3, 0, 0x22, 1, 4,
        1, 4, 1, 0, 0, 0, 3, 0, 0x1e, 0x55, 0xdd,
    ];
    const PRO: &[u8] = &[
        0xFD, 0x31, 0x00, 0x61, 0x0D, 0x04, 0x64, 0x64, 0x01, 0x00, 0x33, 0x58, 0x00, 0x01, 0xBF,
        0x22, 0x00, 0x01, 0x46, 0x01, 0x46, 0x01, 0x00, 0x00, 0x03, 0x35, 0x00, 0x03, 0x00, 0x10,
        0x01, 0x01, 0x01, 0x01, 0x32, 0x03, 0x01, 0x01, 0x01, 0x00, 0x0C, 0xAE, 0x01, 0x00, 0x03,
        0x00, 0x01, 0x00, 0x01, 0x01, 0xB6, 0x37, 0xDD,
    ];
    const FE: &[u8] = &[
        0xFD, 0x31, 0x10, 0x61, 0x02, 0x06, 0x3A, 0x59, 0x01, 0x00, 0x11, 0x00, 0x00, 0x00, 0x8F,
        0x33, 0x00, 0x00, 0x4A, 0x01, 0x4A, 0x01, 0x03, 0x00, 0x04, 0x65, 0x00, 0x01, 0x00, 0x10,
        0x00, 0x00, 0x01, 0x01, 0x11, 0x03, 0x00, 0x00, 0x00, 0x00, 0xE8, 0x03, 0x00, 0x00, 0x9D,
        0x0E, 0x1D, 0x00, 0x50, 0x00, 0xC2, 0xCF, 0xDD,
    ];
    #[test]
    fn upstream_captures() {
        assert_eq!(
            find_status(ORIGINAL, true),
            Some(Status {
                left: Some(70),
                right: Some(95),
                case: None
            })
        );
        assert_eq!(
            find_status(PLUS, false),
            Some(Status {
                left: Some(87),
                right: Some(84),
                case: None
            })
        );
        assert_eq!(
            find_status(PRO, false),
            Some(Status {
                left: Some(100),
                right: Some(100),
                case: Some(88)
            })
        );
        assert_eq!(
            find_status(FE, false),
            Some(Status {
                left: Some(58),
                right: Some(89),
                case: None
            })
        );
        assert!(find_status(ORIGINAL, false).is_none());
    }
    #[test]
    fn corrupt_fragment_and_every_truncation_are_rejected() {
        for n in 0..PLUS.len() {
            assert!(find_status(&PLUS[..n], false).is_none());
        }
        let mut bad = PLUS.to_vec();
        bad[6] ^= 1;
        assert!(find_status(&bad, false).is_none());
        let mut fragment = PLUS.to_vec();
        fragment[2] |= 0x20;
        assert!(find_status(&fragment, false).is_none());
    }
    #[test]
    fn crc_known_vector() {
        assert_eq!(crc16(b"123456789"), 0x31c3);
    }
    proptest! {#[test]fn arbitrary_bytes_are_safe(data in proptest::collection::vec(any::<u8>(),0..8192),legacy in any::<bool>()){let _=find_status(&data,legacy);}}
}
