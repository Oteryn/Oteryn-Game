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
    prop_oneof![Just(Name), Just(Weight), Just(Expiry), Just(StackSize)]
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
        descending in any::<bool>(),
        recursive in any::<bool>(),
    ) {
        codec(
            container_sort::Request { view, key, descending, recursive },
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
