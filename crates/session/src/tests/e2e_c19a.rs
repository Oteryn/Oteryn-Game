//! C19a client replay: the first-entry starter backpack arrives in the CharacterInventory join
//! snapshot, consumed by `SnapshotState::decode` (`snapshot_state.rs`) and exposed by
//! `Session::inventory` (`session_access.rs`).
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

/// Starter backpack row as the client shows it, plus every carried entry line.
fn visible(inventory: Option<&CharacterInventory>) -> String {
    inventory.map_or_else(String::new, |inventory| {
        let mut text = inventory.main_backpack.map_or_else(String::new, |item| {
            format!(
                "backpack={} {} {}\n",
                item.handle, item.item_definition_ref, item.count
            )
        });
        for item in &inventory.entries {
            text.push_str(&format!(
                "entry={} {} {}\n",
                item.handle, item.item_definition_ref, item.count
            ));
        }
        text
    })
}

fn fixture() -> Result<(Vec<u32>, Vec<u8>, u64, String), BoxError> {
    if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let path = std::path::Path::new(&path);
        let expected = std::fs::read_to_string(path.join("c19a-expected.txt"))?;
        let revision = expected
            .lines()
            .find_map(|line| line.strip_prefix("revision="))
            .ok_or("c19a expected lacks revision")?
            .parse()?;
        let body = expected
            .lines()
            .filter(|line| !line.starts_with("revision="))
            .map(|line| format!("{line}\n"))
            .collect();
        return Ok((
            replay_session::captured_capabilities(&path.join("c19a-session.txt"), RELEVANT)?,
            std::fs::read(path.join("c19a-snapshot.bin"))?,
            revision,
            body,
        ));
    }
    let backpack = ItemEntry {
        appearance_id: 0,
        handle: ItemHandle::new(3).unwrap_or(ItemHandle::MIN),
        item_definition_ref: std::num::NonZeroU32::new(2854).unwrap_or(std::num::NonZeroU32::MIN),
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let inventory = CharacterInventory {
        main_backpack: Some(backpack),
        ..CharacterInventory::default()
    };
    Ok((
        SELECTED.to_vec(),
        item_view::encode_character_inventory(&inventory).map_err(|error| format!("{error:?}"))?,
        1,
        visible(Some(&inventory)),
    ))
}

#[test]
fn e2e_c19a_starter_backpack_replay() -> Result<(), BoxError> {
    crate::tests::block_on(async {
        let (selected, snapshot, revision, expected) = fixture()?;
        let (mut session, _server) = replay_session::join(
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
                revision,
                item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                snapshot,
            )],
        )
        .await?;
        let inventory = session.inventory().ok_or("inventory not decoded")?;
        assert!(inventory.main_backpack.is_some());
        assert_eq!(visible(Some(inventory)), expected);

        // A malformed delta is rejected and leaves the starter inventory unchanged.
        let before = session.inventory().cloned();
        let malformed = encode_state_delta(
            1,
            1,
            STATE_DOMAIN_CHARACTER_INVENTORY,
            revision,
            revision + 1,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &[0xff],
        )?;
        let envelope = decode_wire_envelope(&malformed)?;
        assert!(session.apply_state_delta(1, envelope.payload()).is_err());
        assert_eq!(session.inventory(), before.as_ref());
        Ok(())
    })?
}
