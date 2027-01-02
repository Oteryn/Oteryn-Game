// Assertions name malformed fixtures directly; a fixture encoding failure is a test failure.
#![allow(clippy::expect_used)]
use super::*;

fn reply() -> Reply {
    Reply {
        weekly_results: None,
        refusal: 0,
        period: 2965,
        points: 150,
        bounty_points: 20,
        soulseals: 2,
        weekly: Weekly {
            started: true,
            difficulty: 0,
            expanded: false,
            multiplier: 1,
            kill_experience: 1850,
            delivery_experience: 1850,
            pending_points: 25,
            pending_soulseals: 0,
            kills: vec![
                KillTask {
                    race: String::new(),
                    required: 500,
                    current: 51,
                },
                KillTask {
                    race: "oteryn:creature.rat".into(),
                    required: 50,
                    current: 50,
                },
            ],
            deliveries: vec![DeliveryTask {
                item: 3031,
                required: 100,
                current: 0,
                delivered: false,
            }],
        },
        bounty: Bounty {
            elite: false,
            state: 2,
            difficulty: 0,
            selected: 1,
            current: 4,
            rerolls: 3,
            daily_reroll_at: 1_800_000_000,
            daily_bounty_claimed_for_committed_reset: false,
            offers: vec![BountyOffer {
                elite: false,
                dust: 0,
                race: "oteryn:creature.rat".into(),
                required: 25,
                experience: 100,
                points: 3,
                grade: 0,
            }],
            active: Some(BountyOffer {
                elite: false,
                dust: 0,
                race: "oteryn:creature.rat".into(),
                required: 25,
                experience: 100,
                points: 3,
                grade: 0,
            }),
            lists: vec![ListSlot {
                unlocked: true,
                preferred: "oteryn:creature.rat".into(),
                unwanted: String::new(),
            }],
        },
        talisman: [TalismanPath {
            level: 1,
            bonus: 250,
            next_cost: 17,
        }; TALISMAN_PATHS],
        shop: vec![ShopOffer {
            index: 0,
            kind: 2,
            price: 100_000,
            primary: 1907,
            secondary: 0,
            addon: 0,
            bought: false,
        }],
    }
}

#[test]
fn full_task_board_request_roundtrips_every_action_and_rejects_ambiguous_fields() {
    for action in (4..=ACTION_CLAIM_DAILY_BOUNTY_TOKEN).filter(|action| *action != 12) {
        let request = Request {
            action,
            selection: 0,
            race: if action == 13 {
                "oteryn:creature.rat".into()
            } else {
                String::new()
            },
        };
        let encoded = encode_request(&request).expect("every full action has a wire request");
        assert_eq!(decode_request(&encoded), Ok(request));
        for end in 0..encoded.len() {
            assert!(decode_request(&encoded[..end]).is_err());
        }
        let mut duplicate = encoded.clone();
        duplicate.extend_from_slice(&[8, action]);
        assert!(decode_request(&duplicate).is_err());
        let mut unknown = encoded;
        unknown.extend_from_slice(&[32, 0]);
        assert!(decode_request(&unknown).is_err());
    }
    for (action, selection) in [
        (3, 0),
        (21, 0),
        (ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 1),
        (19, 2),
        (4, 1),
        (5, 4),
        (6, 9),
        (8, 3),
        (13, 5),
        (15, 1),
        (16, 32),
        (18, 4),
    ] {
        assert!(
            encode_request(&Request {
                action,
                selection,
                race: String::new()
            })
            .is_err()
        );
    }
    assert!(
        encode_request(&Request {
            action: 13,
            selection: 0,
            race: "rat".into()
        })
        .is_err()
    );
    assert!(
        encode_request(&Request {
            action: 4,
            selection: 0,
            race: "oteryn:creature.rat".into()
        })
        .is_err()
    );
    assert!(decode_request(&[8, 4, 16, 0, 26, 0, 26, 0]).is_err());
    assert!(decode_request(&[16, 0, 8, 4, 26, 0]).is_err());
    assert!(decode_request(&[8, 0x84, 0, 16, 0, 26, 0]).is_err());
    assert_eq!(
        decode_request(&[0; MAX_REQUEST_BYTES + 1]),
        Err(Error::LimitExceeded)
    );
    // Full actions deliberately cannot be mistaken for a TASKBOARD-1 request.
    assert!(
        super::super::decode_task_board_request(&encode_request(&Request::query()).expect("query"))
            .is_err()
    );
}

#[test]
fn full_task_board_reply_preserves_progress_rewards_lists_shop_and_talisman() {
    let expected = reply();
    let encoded = encode_reply(&expected).expect("full reply");
    assert_eq!(decode_reply(&encoded), Ok(expected));
    let mut duplicate = encoded.clone();
    duplicate.extend_from_slice(&[8, 0]);
    assert!(decode_reply(&duplicate).is_err());
    let mut unknown = encoded;
    unknown.extend_from_slice(&[80, 0]);
    assert!(decode_reply(&unknown).is_err());
    let mut invalid = reply();
    invalid.weekly.kills[0].current = 501;
    assert!(encode_reply(&invalid).is_err());
    invalid = reply();
    invalid.weekly.deliveries[0].delivered = true;
    assert!(encode_reply(&invalid).is_err());
    invalid = reply();
    invalid.bounty.lists[0].unlocked = false;
    assert!(encode_reply(&invalid).is_err());
    invalid = reply();
    invalid.bounty.current = 26;
    assert!(encode_reply(&invalid).is_err());
    assert_eq!(
        decode_reply(&[0; MAX_REPLY_BYTES + 1]),
        Err(Error::LimitExceeded)
    );
}

#[test]
fn full_task_board_expanded_board_is_bounded_without_truncation() {
    let mut board = reply();
    let longest = format!("oteryn:{}", "a".repeat(128 - 7));
    board.weekly.expanded = true;
    board.weekly.kills = vec![
        KillTask {
            race: longest.clone(),
            required: u32::MAX,
            current: u32::MAX
        };
        MAX_KILL_TASKS
    ];
    board.weekly.deliveries = vec![
        DeliveryTask {
            item: u32::MAX,
            required: u32::MAX,
            current: u32::MAX,
            delivered: true
        };
        MAX_DELIVERY_TASKS
    ];
    board.bounty.offers = vec![
        BountyOffer {
            elite: false,
            dust: 0,
            race: longest.clone(),
            required: u32::MAX,
            experience: u64::MAX,
            points: u32::MAX,
            grade: 2
        };
        MAX_BOUNTY_OFFERS
    ];
    board.bounty.lists = vec![
        ListSlot {
            unlocked: true,
            preferred: longest.clone(),
            unwanted: longest
        };
        MAX_LIST_SLOTS
    ];
    board.shop = (0..MAX_SHOP_OFFERS)
        .map(|index| ShopOffer {
            index: index as u16,
            kind: 0,
            price: u32::MAX,
            primary: u32::MAX,
            secondary: u32::MAX,
            addon: 0,
            bought: false,
        })
        .collect();
    let encoded = encode_reply(&board).expect("maximum legal board");
    assert!(encoded.len() < MAX_REPLY_BYTES);
    assert_eq!(decode_reply(&encoded), Ok(board.clone()));
    board.weekly.kills.push(board.weekly.kills[0].clone());
    assert_eq!(encode_reply(&board), Err(Error::LimitExceeded));
    board.weekly.kills.pop();
    board
        .weekly
        .deliveries
        .push(board.weekly.deliveries[0].clone());
    assert_eq!(encode_reply(&board), Err(Error::LimitExceeded));
}

#[test]
fn bounty_token_balance_is_not_limited_by_the_daily_claim_limit() {
    // Owner decision #2764/6542842489: completion awards keep the existing wide
    // resource balance; ten is only the daily-claim refusal threshold.
    for balance in [10, 11, 255, 256, i64::MAX as u64] {
        let mut value = reply();
        value.bounty.rerolls = balance;
        let bytes = encode_reply(&value).expect("wide token balance encodes");
        assert_eq!(decode_reply(&bytes), Ok(value));
    }
}

// Mutate one canonical field in a valid encoded fixture so decoder rejection is
// checked independently of the public encoder's refusal to construct it.
fn replace_encoded_field(bytes: &[u8], field: u64, replacement: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let tag = read_varint(bytes, &mut at).ok()?;
        match tag & 7 {
            0 => {
                read_varint(bytes, &mut at).ok()?;
            }
            2 => {
                read_bytes(bytes, &mut at).ok()?;
            }
            _ => return None,
        }
        if tag >> 3 == field {
            let mut changed = bytes[..start].to_vec();
            changed.extend_from_slice(replacement);
            changed.extend_from_slice(&bytes[at..]);
            return Some(changed);
        }
    }
    None
}

#[test]
fn full_task_board_reply_closes_refusals_and_owner_balance_ranges() {
    let mut empty_balances = reply();
    empty_balances.points = 0;
    empty_balances.bounty_points = 0;
    empty_balances.soulseals = 0;
    empty_balances.bounty.rerolls = 0;
    let bytes = encode_reply(&empty_balances)
        .expect("zero balances are present values, not missing fields");
    assert_eq!(decode_reply(&bytes), Ok(empty_balances));

    let mut boundary = reply();
    boundary.points = i64::MAX.unsigned_abs();
    boundary.bounty_points = u64::from(u32::MAX);
    boundary.soulseals = u64::from(u32::MAX);
    boundary.bounty.rerolls = i64::MAX.unsigned_abs();
    for refusal in 0..=17 {
        boundary.refusal = refusal;
        let bytes =
            encode_reply(&boundary).expect("all closed refusals and exact owner maxima encode");
        assert_eq!(decode_reply(&bytes), Ok(boundary.clone()));
    }
    let valid_bytes = encode_reply(&boundary).expect("boundary fixture");
    for (field, value) in [
        (1, 18),
        (1, 255),
        (3, i64::MAX.unsigned_abs() + 1),
        (4, u64::from(u32::MAX) + 1),
        (5, u64::from(u32::MAX) + 1),
    ] {
        let mut invalid = boundary.clone();
        match field {
            1 => {
                invalid.refusal = u8::try_from(value).expect("refusal fixture fits its wire field")
            }
            3 => invalid.points = value,
            4 => invalid.bounty_points = value,
            _ => invalid.soulseals = value,
        }
        assert_eq!(
            encode_reply(&invalid),
            Err(Error::Malformed),
            "field {field}: {value}"
        );
        let mut replacement = Vec::new();
        push_varint_field(&mut replacement, field, value);
        let malformed = replace_encoded_field(&valid_bytes, field, &replacement)
            .expect("existing scalar field");
        assert_eq!(
            decode_reply(&malformed),
            Err(Error::Malformed),
            "decoded field {field}: {value}"
        );
    }

    let mut invalid = boundary.clone();
    invalid.bounty.rerolls = i64::MAX.unsigned_abs() + 1;
    assert_eq!(encode_reply(&invalid), Err(Error::Malformed));
    let valid_bounty = encode_bounty(&boundary.bounty, false).expect("valid nested bounty fixture");
    let mut replacement = Vec::new();
    push_varint_field(&mut replacement, 5, invalid.bounty.rerolls);
    let malformed_bounty =
        replace_encoded_field(&valid_bounty, 5, &replacement).expect("existing reroll field");
    let mut nested = Vec::new();
    push_message_field(&mut nested, 7, &malformed_bounty);
    let malformed =
        replace_encoded_field(&valid_bytes, 7, &nested).expect("existing bounty message");
    assert_eq!(decode_reply(&malformed), Err(Error::Malformed));
}

#[test]
fn full_task_board_delivery_availability_can_exceed_the_requirement() {
    let mut value = reply();
    let required = value.weekly.deliveries[0].required;
    for available in [0, required - 1, required, required + 1, u32::MAX] {
        value.weekly.deliveries[0].current = available;
        let bytes =
            encode_reply(&value).expect("undelivered availability is not capped by required");
        assert_eq!(decode_reply(&bytes), Ok(value.clone()));
    }
    value.weekly.deliveries[0].delivered = true;
    value.weekly.deliveries[0].current = required;
    let bytes = encode_reply(&value).expect("completed delivery reports its required quantity");
    assert_eq!(decode_reply(&bytes), Ok(value.clone()));
    for invalid in [required - 1, required + 1, u32::MAX] {
        value.weekly.deliveries[0].current = invalid;
        assert_eq!(encode_reply(&value), Err(Error::Malformed));
    }
}

#[test]
fn retired_daily_reroll_is_not_a_task_board_request() {
    assert!(decode_request(&[8, 12, 16, 0, 26, 0]).is_err());
    assert!(
        encode_request(&Request {
            action: 12,
            selection: 0,
            race: String::new()
        })
        .is_err()
    );
}

#[test]
fn daily_token_has_its_own_canonical_action() {
    let claim = Request {
        action: ACTION_CLAIM_DAILY_BOUNTY_TOKEN,
        selection: 0,
        race: String::new(),
    };
    assert_eq!(encode_request(&claim), Ok(vec![8, 20, 16, 0, 26, 0]));
    assert_eq!(decode_request(&[8, 20, 16, 0, 26, 0]), Ok(claim));
    assert!(decode_request(&[8, 20, 16, 1, 26, 0]).is_err());
    let replace = Request {
        action: ACTION_REPLACE_OLDEST_BOUNTY_TOKEN,
        selection: 0,
        race: String::new(),
    };
    assert_eq!(encode_request(&replace), Ok(vec![8, 23, 16, 0, 26, 0]));
    assert_eq!(decode_request(&[8, 23, 16, 0, 26, 0]), Ok(replace));
    assert!(decode_request(&[8, 23, 16, 1, 26, 0]).is_err());
}

#[test]
fn monday_results_are_optional_bounded_and_cannot_accompany_an_active_week() {
    let mut reply = reply();
    reply.weekly.started = false;
    reply.weekly.kills.clear();
    reply.weekly.deliveries.clear();
    reply.weekly_results = Some(WeeklyResults {
        period: reply.period - 7,
        points: 75,
        soulseals: 3,
    });
    let bytes = encode_reply(&reply).expect("Monday result");
    assert_eq!(decode_reply(&bytes), Ok(reply.clone()));
    reply.weekly.started = true;
    assert!(encode_reply(&reply).is_err());
    reply.weekly.started = false;
    reply.weekly_results.as_mut().expect("results").period = reply.period;
    assert!(encode_reply(&reply).is_err());
}

#[test]
fn elite_platinum_offer_roundtrips_and_rejects_dust_without_elite() {
    let mut state = reply();
    state.bounty.elite = true;
    let task = &mut state.bounty.offers[0];
    task.grade = 3;
    task.elite = true;
    task.dust = 8;
    let bytes = encode_reply(&state).expect("Elite Platinum reply");
    assert_eq!(decode_reply(&bytes), Ok(state.clone()));
    state.bounty.offers[0].elite = false;
    assert!(encode_reply(&state).is_err());
}

#[test]
fn task_board_reply_extensions_preserve_legacy_bytes() {
    let mut reply = reply();
    reply.bounty.offers[0].grade = 1;
    reply.bounty.active.as_mut().expect("active fixture").grade = 1;
    reply.bounty.daily_bounty_claimed_for_committed_reset = true;
    let legacy = encode_reply(&reply).expect("legacy reply");
    assert_eq!(
        legacy,
        b"\x08\x00\x10\x95\x17\x18\x96\x01\x20\x14\x28\x02\x32\x41\x08\
        \x01\x10\x00\x18\x00\x20\x01\x28\xba\x0e\x30\xba\x0e\x38\x19\
        \x40\x00\x4a\x07\x0a\x00\x10\xf4\x03\x18\x33\x4a\x19\x0a\x13\
        \x6f\x74\x65\x72\x79\x6e\x3a\x63\x72\x65\x61\x74\x75\x72\x65\
        \x2e\x72\x61\x74\x10\x32\x18\x32\x52\x09\x08\xd7\x17\x10\x64\
        \x18\x00\x20\x00\x3a\x69\x08\x02\x10\x00\x18\x01\x20\x04\x28\
        \x03\x30\x80\xa4\xa7\xda\x06\x3a\x1d\x0a\x13\x6f\x74\x65\x72\
        \x79\x6e\x3a\x63\x72\x65\x61\x74\x75\x72\x65\x2e\x72\x61\x74\
        \x10\x19\x18\x64\x20\x03\x28\x01\x42\x1d\x0a\x13\x6f\x74\x65\
        \x72\x79\x6e\x3a\x63\x72\x65\x61\x74\x75\x72\x65\x2e\x72\x61\
        \x74\x10\x19\x18\x64\x20\x03\x28\x01\x4a\x19\x08\x01\x12\x13\
        \x6f\x74\x65\x72\x79\x6e\x3a\x63\x72\x65\x61\x74\x75\x72\x65\
        \x2e\x72\x61\x74\x1a\x00\x42\x07\x08\x01\x10\xfa\x01\x18\x11\
        \x42\x07\x08\x01\x10\xfa\x01\x18\x11\x42\x07\x08\x01\x10\xfa\
        \x01\x18\x11\x42\x07\x08\x01\x10\xfa\x01\x18\x11\x4a\x11\x08\
        \x00\x10\x02\x18\xa0\x8d\x06\x20\xf3\x0e\x28\x00\x30\x00\x38\
        \x00"
    );
    let markers = Markers {
        weekly_bestiary: 1 << 1,
        bounty_bestiary: 1 | ACTIVE_BOUNTY_MARKER,
        bounty_rarity_bonus: 1 | ACTIVE_BOUNTY_MARKER,
    };
    for claimed in [false, true] {
        reply.bounty.daily_bounty_claimed_for_committed_reset = claimed;
        let bytes = encode_reply_with_extensions(&reply, markers, true).expect("combined reply");
        assert_eq!(
            decode_reply_with_extensions(&bytes, true, true),
            Ok((reply.clone(), markers))
        );
        assert!(decode_reply_with_markers(&bytes).is_err());
    }
    assert!(decode_reply_with_extensions(&legacy, true, true).is_err());
    reply.bounty.daily_bounty_claimed_for_committed_reset = false;
    let extended = encode_reply_with_markers(&reply, markers).expect("extended reply");
    assert_eq!(&extended[..legacy.len()], legacy.as_slice());
    assert_eq!(&extended[legacy.len()..], &[90, 4, 2, 0, 9, 9]);
    assert_eq!(decode_reply(&legacy).expect("old-client decode"), reply);
    assert!(decode_reply(&extended).is_err());
    assert_eq!(
        decode_reply_with_markers(&extended).expect("new-client decode"),
        (reply.clone(), markers)
    );
    assert_eq!(
        decode_reply_with_markers(&legacy).expect("legacy without markers"),
        (reply.clone(), Markers::default())
    );
    assert!(
        encode_reply_with_markers(
            &reply,
            Markers {
                weekly_bestiary: 1,
                ..markers
            }
        )
        .is_err()
    );
}
