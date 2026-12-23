//! I11 client replay: food crafting changes domain 9, consumed by
//! `SnapshotState::decode` (`snapshot_state.rs`) and `Session::apply_state_delta`
//! (`domain_dispatch.rs`), then exposed by `Session::inventory` (`session_access.rs`).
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

#[test]
fn e2e_i11_inventory_replay() -> Result<(), BoxError> {
    crate::tests::block_on(async {
        let (selected, snapshot, delta, metadata, expected) = fixture()?;
        let numbers = metadata
            .split_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()?;
        let [
            snapshot_revision,
            base_revision,
            new_revision,
            captured_sequence,
        ] = numbers.as_slice()
        else {
            return Err("invalid I11 capture metadata".into());
        };
        assert!(*captured_sequence > 0);
        let (snapshot_revision, base_revision, new_revision) =
            (*snapshot_revision, *base_revision, *new_revision);
        let sequence = replay_session::JOIN_SEQUENCE + 1;
        let (mut session, mut server) = replay_session::join(
            selected,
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
                snapshot_revision,
                item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                snapshot,
            )],
        )
        .await?;
        write_frame(
            &mut server,
            &encode_state_delta(
                1,
                sequence,
                STATE_DOMAIN_CHARACTER_INVENTORY,
                base_revision,
                new_revision,
                item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                &delta,
            )?,
        )
        .await?;
        session
            .service_liveness(Duration::from_millis(50))
            .await
            .map_err(|error| format!("I11 delta: {error:?}"))?;
        assert_eq!(visible(session.inventory()), expected);

        let before = session.inventory().cloned();
        let malformed = encode_state_delta(
            1,
            sequence + 1,
            STATE_DOMAIN_CHARACTER_INVENTORY,
            new_revision,
            new_revision + 1,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &[0xff],
        )?;
        let envelope = decode_wire_envelope(&malformed)?;
        assert!(
            session
                .apply_state_delta(sequence + 1, envelope.payload())
                .is_err()
        );
        assert_eq!(session.inventory(), before.as_ref());
        Ok(())
    })?
}

type Fixture = (Vec<u32>, Vec<u8>, Vec<u8>, String, String);

fn fixture() -> Result<Fixture, BoxError> {
    if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let path = std::path::Path::new(&path);
        return Ok((
            replay_session::captured_capabilities(&path.join("i11-session.txt"), RELEVANT)?,
            std::fs::read(path.join("i11-snapshot.bin"))?,
            std::fs::read(path.join("i11-inventory.bin"))?,
            std::fs::read_to_string(path.join("i11-revisions.txt"))?,
            std::fs::read_to_string(path.join("i11-expected.txt"))?,
        ));
    }
    let item = |handle, definition| ItemEntry {
        appearance_id: 0,
        handle: ItemHandle::new(handle).unwrap_or(ItemHandle::MIN),
        item_definition_ref: std::num::NonZeroU32::new(definition)
            .unwrap_or(std::num::NonZeroU32::MIN),
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let dough = item(1, 3604);
    let bread = item(2, 3600);
    let backpack = item(3, 2854);
    let before = CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![dough],
        ..CharacterInventory::default()
    };
    let after = CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![bread],
        ..CharacterInventory::default()
    };
    Ok((
        SELECTED.to_vec(),
        item_view::encode_character_inventory(&before).map_err(|error| format!("{error:?}"))?,
        item_view::encode_character_inventory(&after).map_err(|error| format!("{error:?}"))?,
        "1 1 2 41".into(),
        visible(Some(&after)),
    ))
}

fn visible(inventory: Option<&CharacterInventory>) -> String {
    inventory.map_or_else(String::new, |inventory| {
        inventory
            .entries
            .iter()
            .map(|item| format!("{} {}\n", item.item_definition_ref, item.count))
            .collect()
    })
}
