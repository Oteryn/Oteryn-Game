use std::fmt::Debug;
use std::num::NonZeroU64;

use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::{
    container_batch, container_sort, guild_war, house_podium, house_wrap,
};
use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;

fn codec<T: Debug + PartialEq>(
    value: T,
    legal: bool,
    encode: impl Fn(&T) -> Option<Vec<u8>>,
    decode: impl Fn(&[u8]) -> Option<T>,
) -> TestCaseResult {
    let bytes = encode(&value);
    prop_assert_eq!(bytes.is_some(), legal, "encoder admission for {:?}", value);
    if let Some(bytes) = bytes {
        let decoded = decode(&bytes).ok_or_else(|| {
            TestCaseError::fail(format!("decoder rejected encoded value {value:?}"))
        })?;
        prop_assert_eq!(encode(&decoded), Some(bytes));
        prop_assert_eq!(decoded, value);
    }
    Ok(())
}

fn sort_key() -> impl Strategy<Value = container_sort::SortKey> {
    use container_sort::SortKey::*;
    prop_oneof![
        Just(Name),
        Just(Weight),
        Just(Expiry),
        Just(StackSize),
        Just(Charges)
    ]
}

fn item_id() -> impl Strategy<Value = [u8; 16]> {
    any::<[u8; 16]>().prop_map(|mut id| {
        id[6] = (id[6] & 15) | 0x70;
        id[8] = (id[8] & 63) | 0x80;
        id
    })
}

proptest! {
    #[test]
    fn container_sort_request_round_trip(
        view in prop_oneof![0..=15u8, 16..=u8::MAX],
        key in sort_key(),
        containers_first in any::<bool>(),
        descending in any::<bool>(),
        recursive in any::<bool>(),
    ) {
        codec(
            container_sort::Request { view, key, descending, recursive, containers_first },
            view <= 15,
            |value| value.encode().map(|bytes| bytes.to_vec()),
            container_sort::Request::decode,
        )?;
    }

    #[test]
    fn container_batch_messages_round_trip(
        id in 1..=u64::MAX,
        recursive in any::<bool>(),
        quantity in prop_oneof![Just(0), 1..=u32::MAX],
    ) {
        let id = NonZeroU64::new(id).ok_or_else(|| TestCaseError::fail("nonzero id"))?;
        for request in [
            container_batch::Request::Preview { source: id, recursive },
            container_batch::Request::Confirm { preview: id },
        ] {
            codec(request, true, |value| Some(value.encode()), container_batch::Request::decode)?;
        }
        for reply in [container_batch::Reply::Preview(quantity), container_batch::Reply::Committed(quantity)] {
            codec(reply, quantity != 0, |value| value.encode().map(|bytes| bytes.to_vec()), container_batch::Reply::decode)?;
        }
    }

    #[test]
    fn podium_messages_round_trip(
        item in item_id(),
        revision in any::<u64>(),
        kind in prop_oneof![1..=3u8, Just(0), 4..=u8::MAX],
        direction in prop_oneof![0..=3u8, 4..=u8::MAX],
        key in "[a-zé]{1,60}",
        flags in any::<[bool; 3]>(),
    ) {
        use house_podium::{DisplayFlags, Projection, SetRequest};

        let request = SetRequest { item, expected_revision: revision, display_kind: kind, direction, key: key.clone() };
        let flags = DisplayFlags {
            show_platform: flags[0], show_outfit: flags[1], show_mount: flags[2],
        };
        let legal = (1..=3).contains(&kind) && direction <= 3;
        codec((request.clone(), None), legal, |(value, _)| value.encode(),
            |bytes| SetRequest::decode_selected(false, bytes))?;
        codec((request, Some(flags)), legal,
            |(value, flags)| value.encode_flagged((*flags)?),
            |bytes| SetRequest::decode_selected(true, bytes))?;
        let projection = Projection { podium_kind: 1, display_kind: kind, direction, revision, key };
        for value in [None, Some(projection)] {
            codec(value, true, |value| Projection::encode(value.as_ref()), Projection::decode)?;
        }
    }

    #[test]
    fn wrap_catalogue_messages_round_trip(
        item in item_id(),
        revision in 1..=u64::MAX,
        page in 0..=252u16,
        name in "[a-zé]{1,60}",
        position in any::<[i32; 3]>(),
        duplicate_item in any::<bool>(),
        duplicate_handle in any::<bool>(),
    ) {
        use house_wrap::{Action, Catalogue, CatalogueEntry};

        let mut second = item;
        if !duplicate_item {
            second[0] ^= 1;
        }
        let values = Catalogue {
            page, more: false, acl_revision: revision, position,
            entries: vec![
                CatalogueEntry { item, revision, action: Action::Wrap, name: name.clone() },
                CatalogueEntry { item: second, revision, action: Action::Unwrap, name },
            ],
        };
        codec(values.clone(), !duplicate_item, Catalogue::encode, Catalogue::decode)?;
        let handles = vec![ItemHandle::new(1), ItemHandle::new(if duplicate_handle { 1 } else { 2 })];
        codec((values, handles), !duplicate_item && !duplicate_handle,
            |(catalogue, handles)| {
                let mut handles = handles.iter();
                catalogue.encode_with_handles(|_| handles.next().copied().flatten())
            },
            Catalogue::decode_with_handles)?;
        codec(page, true, |page| house_wrap::encode_catalogue_query(*page), house_wrap::decode_catalogue_query)?;
    }

    #[test]
    fn guild_war_messages_round_trip(
        opponent in item_id(),
        frag_limit in any::<u16>(),
        duration_days in any::<u16>(),
        declaring in prop_oneof![Just(0), Just(guild_war::MAX_GUILD_WAR_STAKE), any::<u32>()],
        opposing in prop_oneof![Just(0), Just(guild_war::MAX_GUILD_WAR_STAKE), any::<u32>()],
        code in any::<u8>(),
    ) {
        use guild_war::{GuildWarIntent as Intent, GuildWarResult, GuildWarStakes, MAX_GUILD_WAR_STAKE};

        let stakes = GuildWarStakes { declaring, opposing };
        let bounded = declaring <= MAX_GUILD_WAR_STAKE && opposing <= MAX_GUILD_WAR_STAKE;
        for (value, legal) in [
            (Intent::Declare { opponent, frag_limit, duration_days }, true),
            (Intent::DeclareStaked { opponent, frag_limit, duration_days, stake_gold: declaring },
                (1..=MAX_GUILD_WAR_STAKE).contains(&declaring)),
            (Intent::DeclareWithStakes { opponent, frag_limit, duration_days, stakes }, bounded),
            (Intent::Accept { war: opponent }, true),
            (Intent::Refuse { war: opponent }, true),
            (Intent::Cancel { war: opponent }, true),
        ] {
            codec(value, legal, |value| guild_war::encode_guild_war_intent(value).ok(),
                |bytes| guild_war::decode_guild_war_intent(bytes).ok())?;
        }
        for result in [
            GuildWarResult { code, war: opponent, stakes: None },
            GuildWarResult { code: 1, war: opponent, stakes: Some(stakes) },
        ] {
            codec(result, result.stakes.is_none() || bounded,
                |value| guild_war::encode_guild_war_result(value).ok(),
                |bytes| guild_war::decode_guild_war_result(bytes).ok())?;
        }
    }
}

#[test]
fn guild_war_field_five_bounds() -> Result<(), oteryn_protocol_oteryn::charm::CyclopediaWireError> {
    use guild_war::{GuildWarIntent, GuildWarStakes, MAX_GUILD_WAR_STAKE};
    let mut opponent = [1; 16];
    opponent[6] = 0x71;
    opponent[8] = 0x81;
    let plain = GuildWarIntent::Declare {
        opponent,
        frag_limit: u16::MAX,
        duration_days: u16::MAX,
    };
    for opposing in [None, Some(0), Some(MAX_GUILD_WAR_STAKE)] {
        for declaring in [0, 1, MAX_GUILD_WAR_STAKE, MAX_GUILD_WAR_STAKE + 1, u32::MAX] {
            let legal = declaring <= MAX_GUILD_WAR_STAKE && (opposing.is_some() || declaring != 0);
            let mut wire = guild_war::encode_guild_war_intent(&plain)?;
            push_stake(&mut wire, 5, declaring);
            if let Some(opposing) = opposing {
                push_stake(&mut wire, 6, opposing);
            }
            let decoded = guild_war::decode_guild_war_intent(&wire);
            assert_eq!(decoded.is_ok(), legal, "{declaring}, {opposing:?}");
            if let Ok(decoded) = decoded {
                assert_eq!(guild_war::encode_guild_war_intent(&decoded)?, wire);
            }
        }
    }
    let maximum = GuildWarIntent::DeclareWithStakes {
        opponent,
        frag_limit: u16::MAX,
        duration_days: u16::MAX,
        stakes: GuildWarStakes {
            declaring: MAX_GUILD_WAR_STAKE,
            opposing: MAX_GUILD_WAR_STAKE,
        },
    };
    let wire = guild_war::encode_guild_war_intent(&maximum)?;
    assert!(wire.len() <= guild_war::MAX_GUILD_WAR_REQUEST_BYTES);
    assert_eq!(guild_war::decode_guild_war_intent(&wire)?, maximum);
    let result = guild_war::GuildWarResult {
        code: 1,
        war: opponent,
        stakes: Some(GuildWarStakes {
            declaring: MAX_GUILD_WAR_STAKE,
            opposing: MAX_GUILD_WAR_STAKE,
        }),
    };
    let wire = guild_war::encode_guild_war_result(&result)?;
    assert!(wire.len() <= guild_war::MAX_GUILD_WAR_RESULT_BYTES);
    assert_eq!(guild_war::decode_guild_war_result(&wire)?, result);
    assert_eq!(
        guild_war::decode_guild_war_intent(&[0; guild_war::MAX_GUILD_WAR_REQUEST_BYTES + 1]),
        Err(oteryn_protocol_oteryn::charm::CyclopediaWireError::LimitExceeded),
    );
    assert_eq!(
        guild_war::decode_guild_war_result(&[0; guild_war::MAX_GUILD_WAR_RESULT_BYTES + 1]),
        Err(oteryn_protocol_oteryn::charm::CyclopediaWireError::LimitExceeded),
    );
    Ok(())
}

fn push_stake(bytes: &mut Vec<u8>, field: u8, amount: u32) {
    bytes.push(field << 3);
    let mut value = amount;
    while value >= 128 {
        bytes.push(value as u8 | 128);
        value >>= 7;
    }
    bytes.push(value as u8);
}

#[test]
fn podium_and_wrap_fit_at_maximum_field_sizes() -> Result<(), Box<dyn std::error::Error>> {
    use house_podium::{
        DisplayFlags, FullProjection, MAX_KEY_BYTES, OutfitSex, Projection, RenownAppearance,
        SetRequest,
    };
    use house_wrap::{Action, CATALOGUE_PAGE_SIZE, Catalogue, CatalogueEntry};
    let key = "é".repeat(MAX_KEY_BYTES / 2);
    let flags = DisplayFlags::default();
    let appearance = RenownAppearance {
        outfit_sex: Some(OutfitSex::Male),
        addons: 3,
        illuminated: true,
        mount_key: Some(key.clone()),
    };
    let request = SetRequest {
        item: [1; 16],
        expected_revision: u64::MAX,
        display_kind: 1,
        direction: 3,
        key: key.clone(),
    };
    let encoded = request
        .encode_full(flags, &appearance)
        .ok_or("full podium request")?;
    assert_eq!(
        encoded.len(),
        27 + MAX_KEY_BYTES + DisplayFlags::BYTES + 4 + MAX_KEY_BYTES
    );
    assert_eq!(
        SetRequest::decode_full(&encoded),
        Some((request.clone(), flags, appearance.clone()))
    );
    let mut oversized = request.encode().ok_or("podium request")?;
    oversized[26] += 1;
    oversized.push(b'a');
    assert!(SetRequest::decode(&oversized).is_none());
    let mut oversized_mount = encoded;
    oversized_mount[27 + MAX_KEY_BYTES + DisplayFlags::BYTES + 3] += 1;
    oversized_mount.push(b'a');
    assert!(SetRequest::decode_full(&oversized_mount).is_none());
    let projection = FullProjection {
        display: Projection {
            podium_kind: 1,
            display_kind: 1,
            direction: 3,
            revision: u64::MAX,
            key,
        },
        flags,
        renown: Some(appearance),
    };
    let encoded =
        FullProjection::encode(Some(projection.clone())).ok_or("full podium projection")?;
    assert_eq!(
        encoded.len(),
        13 + MAX_KEY_BYTES + DisplayFlags::BYTES + 4 + MAX_KEY_BYTES
    );
    assert_eq!(FullProjection::decode(&encoded), Some(Some(projection)));

    let catalogue = Catalogue {
        page: 252,
        more: true,
        acl_revision: u64::MAX,
        position: [i32::MIN, i32::MAX, i32::MAX],
        entries: (1..=u8::try_from(CATALOGUE_PAGE_SIZE)?)
            .map(|id| CatalogueEntry {
                item: [id; 16],
                revision: u64::MAX,
                action: Action::Unwrap,
                name: "é".repeat(60),
            })
            .collect(),
    };
    let wire = catalogue
        .encode_with_handles(|item| ItemHandle::new(u64::MAX - u64::from(item[0])))
        .ok_or("maximum catalogue")?;
    // Command 402 shares this budget across legacy and selected layouts.
    let registry: serde_json::Value =
        serde_json::from_str(oteryn_protocol_oteryn::PROTOCOL_OTERYN_V1_REGISTRY_JSON)?;
    let bound = registry["command_types"]
        .as_array()
        .ok_or("command registry")?
        .iter()
        .find(|command| command["id"] == house_wrap::COMMAND_WRAP)
        .and_then(|command| command["max_result_payload_bytes"].as_u64())
        .ok_or("catalogue byte budget")?;
    assert!(wire.len() as u64 <= bound);
    let (decoded, handles) =
        Catalogue::decode_with_handles(&wire).ok_or("decode maximum catalogue")?;
    assert_eq!(decoded, catalogue);
    assert_eq!(handles.len(), CATALOGUE_PAGE_SIZE);
    let mut over_count = wire.clone();
    over_count[24] += 1;
    over_count.extend_from_within(25..25 + 26 + 120 + 8);
    assert!(Catalogue::decode_with_handles(&over_count).is_none());
    let mut over_size = wire;
    over_size.resize(usize::try_from(bound)? + 1, 0);
    assert!(Catalogue::decode_with_handles(&over_size).is_none());
    Ok(())
}
