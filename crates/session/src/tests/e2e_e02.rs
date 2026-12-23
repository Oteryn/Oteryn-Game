//! E02 client replay: NPC gold-to-platinum exchange changes the backpack coins. The owning client state is the CharacterInventory domain, decoded
//! by `SnapshotState::decode` and applied by `Session::apply_state_delta`
//! (`crates/session/src/domain_dispatch.rs`), read through `Session::inventory`.
//!
//! The before inventory and the applied after inventory are session-owned views of the same
//! character, re-encoded by the row with the production encoder (the C09/I11 practice).
use super::*;
use crate::tests::{BoxError, replay_session};
use oteryn_protocol_oteryn::{encode_state_delta, item_view};

const SELECTED: &[u32] = &[
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
];

/// The capabilities that decide how the captured inventory is encoded.
const RELEVANT: &[u32] = &[
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
    item_view::CAPABILITY_ITEM_APPEARANCE_V1,
];

struct Capture {
    selected: Vec<u32>,
    before: Vec<u8>,
    after: Vec<u8>,
    /// (definition reference, count) of every carried entry, before then after.
    before_units: Vec<(u32, u32)>,
    after_units: Vec<(u32, u32)>,
}

fn units(inventory: Option<&CharacterInventory>) -> Vec<(u32, u32)> {
    inventory.map_or_else(Vec::new, |inventory| {
        inventory
            .entries
            .iter()
            .map(|item| (item.item_definition_ref.get(), item.count.get()))
            .collect()
    })
}

fn parse(line: &str) -> Result<Vec<(u32, u32)>, BoxError> {
    line.split(';')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (reference, count) = pair.split_once(':').ok_or("E02 pair lacks ':'")?;
            Ok((reference.parse()?, count.parse()?))
        })
        .collect()
}

fn entry(handle: u64, reference: u32, count: u32) -> Result<ItemEntry, BoxError> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: ItemHandle::new(handle).ok_or("handle")?,
        item_definition_ref: std::num::NonZeroU32::new(reference).ok_or("reference")?,
        count: std::num::NonZeroU32::new(count).ok_or("count")?,
        sub_type: 0,
    })
}

fn fixture() -> Result<Capture, BoxError> {
    if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let path = std::path::Path::new(&path);
        let expected = std::fs::read_to_string(path.join("e02-expected.txt"))?;
        let value = |key: &str| -> Result<&str, BoxError> {
            expected
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .ok_or_else(|| format!("e02 expected lacks {key}").into())
        };
        return Ok(Capture {
            selected: replay_session::captured_capabilities(
                &path.join("e02-session.txt"),
                RELEVANT,
            )?,
            before: std::fs::read(path.join("e02-before.bin"))?,
            after: std::fs::read(path.join("e02-after.bin"))?,
            before_units: parse(value("before=")?)?,
            after_units: parse(value("after=")?)?,
        });
    }
    let encode = |entries: Vec<ItemEntry>| -> Result<Vec<u8>, BoxError> {
        let inventory = CharacterInventory {
            main_backpack: Some(entry(2, 2854, 1)?),
            entries,
            ..CharacterInventory::default()
        };
        item_view::encode_character_inventory(&inventory).map_err(|e| format!("{e:?}").into())
    };
    Ok(Capture {
        selected: SELECTED.to_vec(),
        before: encode(vec![entry(3, 31, 100)?])?,
        after: encode(vec![entry(4, 35, 1)?])?,
        before_units: vec![(31, 100)],
        after_units: vec![(35, 1)],
    })
}

#[test]
fn e02_coin_inventory_replay() -> Result<(), BoxError> {
    crate::tests::block_on(async {
        let capture = fixture()?;
        let (mut session, mut server) = replay_session::join(
            capture.selected.clone(),
            replay_session::own_actor_snapshot(
                [0x11; 32],
                [0xa0; 16],
                ActorPosition {
                    x: 0,
                    y: 0,
                    floor: 0,
                },
            )?,
            5,
            vec![(
                STATE_DOMAIN_CHARACTER_INVENTORY,
                1,
                item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                capture.before.clone(),
            )],
        )
        .await?;
        write_frame(
            &mut server,
            &encode_state_delta(
                1,
                replay_session::JOIN_SEQUENCE + 1,
                STATE_DOMAIN_CHARACTER_INVENTORY,
                1,
                2,
                item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                &capture.after,
            )?,
        )
        .await?;
        assert_eq!(units(session.inventory()), capture.before_units);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while units(session.inventory()) != capture.after_units {
            if tokio::time::Instant::now() >= deadline {
                return Err("E02 coin delta never reached the inventory".into());
            }
            session.service_liveness(Duration::from_millis(50)).await?;
        }
        assert_eq!(units(session.inventory()), capture.after_units);
        assert_ne!(capture.before_units, capture.after_units);

        // A malformed inventory delta is rejected and leaves the converted coins unchanged.
        let kept = session.inventory().cloned();
        let malformed = encode_state_delta(
            1,
            42,
            STATE_DOMAIN_CHARACTER_INVENTORY,
            2,
            3,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &[0xff],
        )?;
        let envelope = decode_wire_envelope(&malformed)?;
        assert!(session.apply_state_delta(42, envelope.payload()).is_err());
        assert_eq!(session.inventory(), kept.as_ref());
        Ok(())
    })?
}
