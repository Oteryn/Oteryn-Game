use super::decode;
use oteryn_client_runtime::death_protection::{
    DeathItemLoss, DeathOutcome, DeathProtection, DeathReport, DeathReportReply, DeathSkillLoss,
    DeathType,
};

const RECEIPT: [u8; 16] = [7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7];

fn base_reply() -> Vec<u8> {
    let mut bytes = vec![1];
    bytes.extend_from_slice(&RECEIPT);
    bytes.extend_from_slice(&[0, 2]);
    bytes.extend_from_slice(&1234_u64.to_le_bytes());
    bytes
}

fn item(instance: u8, count: u8, backpack: u8, key: &[u8]) -> Vec<u8> {
    let mut row = vec![instance; 16];
    row.extend_from_slice(&[count, backpack]);
    row.extend_from_slice(&(key.len() as u16).to_le_bytes());
    row.extend_from_slice(key);
    row
}

#[test]
fn death_outcome_decodes_full_and_empty_replies() -> Result<(), &'static str> {
    let blessing = b"oteryn:blessing.spiritual_shielding";
    let mut prefix = base_reply();
    prefix[17] = 1;
    prefix.splice(18..18, [blessing.len() as u8].into_iter().chain(*blessing));
    let mut bytes = prefix.clone();
    bytes.extend_from_slice(&[2, 0, 1, 0, 133, 255, 7, 0, 0, 0, 128, 2, 0]);
    bytes.extend(item(1, 3, 1, b"oteryn:item.tibia.i2854"));
    bytes.extend(item(2, 100, 0, "oteryn:item.épée".as_bytes()));
    let (report, outcome) = decode(&bytes, true).ok_or("full reply")?;
    let outcome = outcome.ok_or("full death outcome")?;
    assert_eq!(report.encode(), Some(prefix));
    assert_eq!(
        outcome,
        DeathOutcome {
            skills: vec![
                DeathSkillLoss {
                    family: 0,
                    levels_lost: 1,
                    progress_bps_lost: Some(-123),
                },
                DeathSkillLoss {
                    family: 7,
                    levels_lost: 0,
                    progress_bps_lost: None,
                },
            ],
            items: vec![
                DeathItemLoss {
                    instance: [1; 16],
                    count: 3,
                    backpack: true,
                    item_type: "oteryn:item.tibia.i2854".into(),
                },
                DeathItemLoss {
                    instance: [2; 16],
                    count: 100,
                    backpack: false,
                    item_type: "oteryn:item.épée".into(),
                },
            ],
        }
    );
    for end in 0..bytes.len() {
        assert!(decode(&bytes[..end], true).is_none(), "truncated at {end}");
    }
    assert!(decode(&bytes, false).is_none());
    let mut empty = base_reply();
    empty.extend_from_slice(&[0, 0, 0]);
    assert_eq!(
        decode(&empty, true).and_then(|(_, outcome)| outcome),
        Some(DeathOutcome::default())
    );
    Ok(())
}

#[test]
fn death_outcome_preserves_the_584_reply_layout() {
    let report = DeathReportReply(Some(DeathReport {
        protection: DeathProtection {
            occurrence: RECEIPT,
            consumed: vec![],
        },
        death_type: DeathType::Pvp,
        experience_lost: 1234,
    }));
    let old_bytes = base_reply();
    assert_eq!(decode(&old_bytes, false), Some((report.clone(), None)));
    assert_eq!(report.encode(), Some(old_bytes.clone()));
    assert!(decode(&old_bytes, true).is_none());
    for selected in [false, true] {
        assert_eq!(decode(&[0], selected), Some((DeathReportReply(None), None)));
        assert!(decode(&[0, 0], selected).is_none());
    }
}

#[test]
fn death_outcome_rejects_malformed_extensions() {
    let items = |rows: &[Vec<u8>]| {
        let mut bytes = vec![0, rows.len() as u8, 0];
        for row in rows {
            bytes.extend(row);
        }
        bytes
    };
    let first = item(1, 1, 0, b"x");
    let second = item(2, 1, 0, b"y");
    let too_many = (1..=116).map(|id| item(id, 1, 0, b"x")).collect::<Vec<_>>();
    let cases = [
        ("trailing byte", vec![0, 0, 0, 0]),
        ("skill count 9", vec![9]),
        ("item count 116", items(&too_many)),
        (
            "unordered skills",
            vec![2, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0],
        ),
        (
            "duplicate skills",
            vec![2, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0],
        ),
        ("family 8", vec![1, 8, 1, 0, 0, 0, 0, 0]),
        ("progress 10001", vec![1, 0, 1, 0, 17, 39, 0, 0]),
        ("zero instance", items(&[item(0, 1, 0, b"x")])),
        ("unordered items", items(&[second, first.clone()])),
        ("duplicate instance", items(&[first.clone(), first])),
        ("count 0", items(&[item(1, 0, 0, b"x")])),
        ("count 101", items(&[item(1, 101, 0, b"x")])),
        ("backpack 2", items(&[item(1, 1, 2, b"x")])),
        (
            "type length 0",
            items(&[item(1, 1, 0, b""), item(2, 1, 0, b"y")]),
        ),
        ("type length 513", items(&[item(1, 1, 0, &[b'x'; 513])])),
        ("invalid UTF-8", items(&[item(1, 1, 0, &[0xff])])),
        ("control character", items(&[item(1, 1, 0, b"x\ny")])),
    ];
    for (case, extension) in cases {
        let mut bytes = base_reply();
        bytes.extend(extension);
        assert!(decode(&bytes, true).is_none(), "accepted {case}");
    }
}
