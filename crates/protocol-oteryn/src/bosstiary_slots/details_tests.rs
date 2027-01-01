use super::*;
#[test]
fn detailed_boss_slots_are_opt_in_and_preserve_legacy_receipts() {
    let request = BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
        slot: 1,
        boss: "oteryn:creature.oberon".into(),
    }));
    let bytes = request.encode().unwrap_or_default();
    assert_eq!(bytes.get(..3), Some([3, 1, 1].as_slice()));
    assert_eq!(BossSlotRequest::decode(&bytes), Some(request));
    assert!(BossSlotRequest::decode(&[3, 3, 0]).is_none());
    let mut reply = BossSlotReply {
        status: 0,
        unlocked: 3,
        bonus: 106,
        points: 1500,
        remove_fee: 100000,
        ready_at_ms: 1490,
        bosses: ["oteryn:creature.oberon".into(), String::new()],
        details: None,
    };
    let legacy = reply.encode().unwrap_or_default();
    assert_eq!(BossSlotReply::decode(&legacy), Some(reply.clone()));
    reply.details = Some(SlotDetails {
        progress: None,
        base_bonus: 106,
        bonuses: [131, 0],
        boosted: "oteryn:creature.drume".into(),
        now: 1500,
    });
    let bytes = reply.encode().unwrap_or_default();
    assert_eq!(&bytes[..legacy.len()], legacy);
    assert_eq!(BossSlotReply::decode(&bytes), Some(reply.clone()));
    let query = BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query));
    assert_eq!(query.encode_for_panel(), Some(vec![4, 0]));
    assert_eq!(BossSlotRequest::decode(&[4, 0]), Some(query));
    assert!(BossSlotRequest::decode(&[3, 4, 0]).is_none());
    assert!(BossSlotRequest::decode(&[4, 2, 1]).is_none());
    if let Some(details) = &mut reply.details {
        details.progress = Some(SlotProgress {
            next: Some((1530, 107)),
            boosted_loot: 250,
            kill_multiplier: 3,
        });
    }
    let extended = reply.encode().unwrap_or_default();
    assert_eq!(extended.len(), bytes.len() + 9);
    assert_eq!(BossSlotReply::decode(&extended), Some(reply));
    for end in bytes.len()..extended.len() {
        assert!(BossSlotReply::decode(&extended[..end]).is_none());
    }
    for end in legacy.len() + 1..bytes.len() {
        assert!(BossSlotReply::decode(&bytes[..end]).is_none());
    }
}
