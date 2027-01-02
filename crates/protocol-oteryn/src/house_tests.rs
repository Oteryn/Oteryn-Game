use super::*;
fn id(n: u8) -> [u8; 16] {
    let mut b = [n; 16];
    b[6] = 0x70;
    b[8] = 0x80;
    b
}
fn target_body() -> Vec<u8> {
    let mut b = Vec::new();
    bytes(&mut b, 1, &id(1));
    bytes(&mut b, 2, b"oteryn:content.house.test");
    b
}
fn intent(tag: u64, nested: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    bytes(&mut b, tag, nested);
    bytes(&mut b, 8, &target_body());
    b
}
fn acl(count: usize) -> Vec<u8> {
    let mut b = Vec::new();
    scalar(&mut b, 1, 1);
    scalar(&mut b, 2, 0);
    for n in 0..count {
        bytes(&mut b, 3, &id(n as u8));
    }
    b
}
#[test]
fn house_intent_strict_bounds_oneof_and_list() {
    assert!(matches!(
        decode_house_intent(&intent(4, &acl(200))),
        Ok(HouseIntent {
            action: HouseAction::Acl { revision: 0, .. },
            ..
        })
    ));
    assert_eq!(
        decode_house_intent(&intent(4, &acl(201))),
        Err(Error::LimitExceeded)
    );
    assert!(decode_house_intent(&vec![0; MAX_INTENT_BYTES + 1]).is_err());
    let mut b = intent(4, &acl(1));
    bytes(&mut b, 3, &[]);
    assert!(decode_house_intent(&b).is_err());
    let mut b = acl(1);
    bytes(&mut b, 3, &id(0));
    assert!(decode_house_intent(&intent(4, &b)).is_err());
    for b in [
        vec![],
        vec![0x08],
        vec![0x80; 10],
        intent(3, &[0]),
        intent(9, &[]),
    ] {
        assert!(decode_house_intent(&b).is_err());
    }
    let mut b = intent(3, &[]);
    bytes(&mut b, 8, &target_body());
    assert!(decode_house_intent(&b).is_err());
    let mut bad = Vec::new();
    bytes(&mut bad, 1, &[0; 16]);
    bytes(&mut bad, 2, b"h");
    let mut b = Vec::new();
    bytes(&mut b, 3, &[]);
    bytes(&mut b, 8, &bad);
    assert!(decode_house_intent(&b).is_err());
}
#[test]
fn house_door_native_coordinates_and_empty_clear() {
    for floor in [0, 30] {
        let mut p = Vec::new();
        scalar(&mut p, 1, 65535);
        scalar(&mut p, 2, 0);
        scalar(&mut p, 3, floor);
        let mut d = Vec::new();
        bytes(&mut d, 1, &p);
        scalar(&mut d, 2, 0);
        assert!(decode_house_intent(&intent(5, &d)).is_ok());
    }
    for (x, floor) in [(65536, 0), (0, 1), (0, 32), (0, 31)] {
        let mut p = Vec::new();
        scalar(&mut p, 1, x);
        scalar(&mut p, 2, 0);
        scalar(&mut p, 3, floor);
        let mut d = Vec::new();
        bytes(&mut d, 1, &p);
        scalar(&mut d, 2, 0);
        assert!(decode_house_intent(&intent(5, &d)).is_err());
    }
}
#[test]
fn house_door_guild_selector_wire_requires_capability_and_preserves_empty_clear() {
    // Door position (6, 0, 7), revision 8, guild selectors field 4.
    let door = [
        b"\x0a\x06\x08\x06\x10\x00\x18\x0e\x10\x08".as_slice(),
        b"\x22\x14\x0a\x12Member@House Guild",
    ]
    .concat();
    let body = intent(5, &door);
    assert_eq!(decode_house_intent(&body), Err(Error::Malformed));
    assert!(matches!(
        decode_house_intent_selected(&body, true),
        Ok(HouseIntent {
            action: HouseAction::Door { guild_selectors: Some(selectors), .. },
            ..
        }) if selectors == ["Member@House Guild"]
    ));

    let clear = [&door[..10], &[0x22, 0]].concat();
    assert!(matches!(
        decode_house_intent_selected(&intent(5, &clear), true),
        Ok(HouseIntent {
            action: HouseAction::Door { guild_selectors: Some(selectors), .. },
            ..
        }) if selectors.is_empty()
    ));
    assert!(matches!(
        decode_house_intent_selected(&intent(5, &door[..10]), true),
        Ok(HouseIntent {
            action: HouseAction::Door {
                guild_selectors: None,
                ..
            },
            ..
        })
    ));
}
#[test]
fn house_query_strict_cursor_and_town() {
    let mut b = Vec::new();
    bytes(&mut b, 1, &id(1));
    bytes(&mut b, 2, b"oteryn:content.area.city.thais");
    bytes(&mut b, 3, &[]);
    assert!(matches!(
        decode_house_query(&b),
        Ok(HouseQuery { cursor: None, .. })
    ));
    bytes(&mut b, 3, &[]);
    assert!(decode_house_query(&b).is_err());
    assert!(decode_house_query(&vec![0; MAX_QUERY_BYTES + 1]).is_err());
    for town in [
        b"".as_slice(),
        b"thais",
        b"oteryn:content.area.city.",
        b"\xff",
    ] {
        let mut b = Vec::new();
        bytes(&mut b, 1, &id(1));
        bytes(&mut b, 2, town);
        assert!(decode_house_query(&b).is_err());
    }
}
#[test]
fn house_results_page_limit_and_typed_refusal() {
    assert_eq!(
        encode_house_result(HouseDisposition::Conflict, 0),
        vec![8, 3, 16, 0]
    );
    let row = HouseSummary {
        details: None,
        house: "h".into(),
        kind: HouseKind::Guildhall,
        state: 3,
        rent: 0,
        revision: 1,
        acl_revision: 1,
        owned: true,
        move_out_ms: None,
        price: 0,
        ends_ms: None,
        own_maximum: None,
    };
    let encoded = encode_house_page(std::slice::from_ref(&row), None, true);
    assert!(encoded.is_ok());
    let encoded = encoded.unwrap_or_default();
    assert!(encoded.windows(2).any(|field| field == [88, 3]));
    let legacy = encode_house_page(std::slice::from_ref(&row), None, false).unwrap_or_default();
    assert!(!legacy.is_empty());
    assert!(!legacy.windows(2).any(|field| field == [88, 3]));
    assert!(encode_house_page(&vec![row.clone(); PAGE_SIZE], None, true).is_ok());
    assert!(encode_house_page(&vec![row; PAGE_SIZE + 1], None, true).is_err());
}

#[test]
fn guildhall_leadership_codec_is_bounded_and_strict() {
    let intent = GuildhallLeadershipIntent {
        guild: id(1),
        successor: id(2),
        expected_revision: 1,
    };
    let encoded = encode_guildhall_leadership(intent).unwrap_or_default();
    assert!(!encoded.is_empty());
    assert_eq!(decode_guildhall_leadership(&encoded), Ok(intent));
    for n in 0..encoded.len() {
        assert!(decode_guildhall_leadership(&encoded[..n]).is_err());
    }
    let mut duplicate = encoded.clone();
    duplicate.extend_from_slice(&encoded);
    assert!(decode_guildhall_leadership(&duplicate).is_err());
    assert!(decode_guildhall_leadership(&[0; 65]).is_err());
    assert!(
        encode_guildhall_leadership(GuildhallLeadershipIntent {
            expected_revision: 0,
            ..intent
        })
        .is_err()
    );
}

#[test]
fn house_acl_read_round_trips_the_exact_list_and_bounded_snapshot()
-> std::result::Result<(), String> {
    let read = HouseAclRead {
        house: "oteryn:content.house.test".into(),
        selector: HouseAclSelector::Door {
            x: 6,
            y: 0,
            floor: 7,
        },
    };
    let encoded = encode_house_acl_read_query(id(1), "oteryn:content.area.city.thais", &read)
        .map_err(|e| format!("{e:?}"))?;
    let decoded = decode_house_query(&encoded).map_err(|e| format!("{e:?}"))?;
    assert_eq!(decoded.acl, Some(read));
    let mut snapshot = HouseAclSnapshot {
        member_names: Vec::new(),
        revision: 7,
        members: vec![id(2), id(3)],
        guild_selectors: None,
    };
    let encoded = encode_house_acl_snapshot(&snapshot).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        decode_house_acl_snapshot(&encoded).map_err(|e| format!("{e:?}"))?,
        snapshot
    );
    for rules in [vec![], vec!["@Explorers".into(), "Officer@Rangers".into()]] {
        snapshot.guild_selectors = Some(rules);
        let encoded = encode_house_acl_snapshot(&snapshot).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            decode_house_acl_snapshot(&encoded).map_err(|e| format!("{e:?}"))?,
            snapshot
        );
    }
    let mut duplicate = snapshot.clone();
    duplicate.members.push(id(2));
    assert!(encode_house_acl_snapshot(&duplicate).is_err());
    let mut oversized = snapshot;
    oversized.members = (0..=200).map(|i| id(i as u8)).collect();
    assert!(encode_house_acl_snapshot(&oversized).is_err());
    Ok(())
}

#[test]
fn house_metadata_is_explicitly_requested_and_bounded()
-> std::result::Result<(), crate::charm_wire::CyclopediaWireError> {
    let mut query = Vec::new();
    bytes(&mut query, 1, &id(1));
    bytes(&mut query, 2, b"oteryn:content.area.city.thais");
    assert!(!decode_house_query(&query)?.details);
    scalar(&mut query, 4, 1);
    assert!(decode_house_query(&query)?.details);
    scalar(&mut query, 4, 1);
    assert!(decode_house_query(&query).is_err());
    Ok(())
}

#[test]
fn house_metadata_encoder_rejects_invalid_geometry() {
    let mut row = HouseSummary {
        details: Some(HouseDetails {
            name: "Home".into(),
            size: 25,
            beds: 2,
            entrance: (100, 110, 7),
        }),
        house: "h".into(),
        kind: HouseKind::PrivateHouse,
        state: 1,
        rent: 1,
        revision: 1,
        acl_revision: 1,
        owned: false,
        move_out_ms: None,
        price: 0,
        ends_ms: None,
        own_maximum: None,
    };
    assert!(encode_house_page(std::slice::from_ref(&row), None, true).is_ok());
    if let Some(details) = &mut row.details {
        details.entrance.2 = 16;
    }
    assert!(encode_house_page(std::slice::from_ref(&row), None, true).is_err());
    if let Some(details) = &mut row.details {
        details.entrance.2 = 7;
        details.size = 0;
    }
    assert!(encode_house_page(std::slice::from_ref(&row), None, true).is_err());
}

#[test]
fn ordered_acl_preserves_rule_precedence_and_rejects_duplicate_mode() {
    let mut body = acl(0);
    bytes(&mut body, 3, b"!Bad*");
    bytes(&mut body, 3, b"*");
    scalar(&mut body, 4, 1);
    assert!(matches!(
        decode_house_guild_acl(&intent(4, &body)),
        Ok(HouseIntent {action: HouseAction::GuildAcl {rules, ..}, ..}) if rules == ["!Bad*", "*"]
    ));
    scalar(&mut body, 4, 1);
    assert!(decode_house_guild_acl(&intent(4, &body)).is_err());
}

#[test]
fn ordered_acl_snapshot_round_trips_blank_lines_and_denials() -> Result<()> {
    let snapshot = HouseAclSnapshot {
        member_names: Vec::new(),
        revision: 8,
        members: vec![id(3)],
        guild_selectors: None,
    };
    let rules = HouseAclRules {
        ordered: true,
        lines: vec![
            "# Visitors".into(),
            String::new(),
            "!Bad*".into(),
            "*".into(),
        ],
    };
    let body = encode_house_acl_rules_snapshot(&snapshot, &rules)?;
    assert_eq!(decode_house_acl_rules_snapshot(&body)?, (snapshot, rules));
    assert!(decode_house_acl_snapshot(&body).is_err());
    Ok(())
}

#[test]
fn house_named_members_are_bounded_and_only_allowed_for_access_lists() {
    let mut guest = intent(4, &acl(1));
    bytes(&mut guest, 9, b"Sir Aldric");
    assert!(matches!(decode_house_intent(&guest), Ok(HouseIntent {
        action: HouseAction::Acl { names, members, .. }, ..
    }) if names == ["Sir Aldric"] && members == [id(0)]));
    bytes(&mut guest, 9, b"Sir Aldric");
    assert!(decode_house_intent(&guest).is_err());
    let mut leave = intent(7, &[]);
    bytes(&mut leave, 9, b"Sir Aldric");
    assert!(decode_house_intent(&leave).is_err());
    let mut full = intent(4, &acl(MAX_MEMBERS));
    bytes(&mut full, 9, b"Sir Aldric");
    assert!(decode_house_intent(&full).is_err());
    for name in ["", "A", "A  B", "A\nB", "A@B", "*"] {
        let mut invalid = intent(4, &acl(0));
        bytes(&mut invalid, 9, name.as_bytes());
        assert!(decode_house_intent(&invalid).is_err());
    }
}
