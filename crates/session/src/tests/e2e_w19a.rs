//! SCENARIO_MATRIX W19a client replay.
//!
//! The blue surprise bag USE result is decoded by
//! `crates/client-runtime/src/features/0011-world-interaction/protocol.rs::use_target`, while
//! its client-visible reward is the character-inventory delta consumed by
//! `crates/session/src/domain_dispatch.rs::Session::apply_delta`; callers observe the applied
//! state through `crates/session/src/session_access.rs::Session::inventory` (the same accessor
//! exposed by `tools/dev-client/src/lib.rs::DevClientSession::inventory`).
use super::*;

fn captured() -> Result<(Vec<u8>, Vec<u8>, String), BoxError> {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W19a capture directory is required")?,
    );
    Ok((
        std::fs::read(root.join("w19a-before.bin"))?,
        std::fs::read(root.join("w19a-after.bin"))?,
        std::fs::read_to_string(root.join("w19a-expected.txt"))?,
    ))
}

fn fixture() -> Result<(Vec<u8>, Vec<u8>, String), BoxError> {
    let before = CharacterInventory {
        main_backpack: Some(entry(1, 2_854, 1)),
        entries: vec![entry(8, 40_100, 2)],
        equipment: vec![],
    };
    let after = CharacterInventory {
        main_backpack: before.main_backpack,
        entries: vec![entry(8, 40_100, 1), entry(9, 40_200, 1)],
        equipment: vec![],
    };
    Ok((
        item_view::encode_character_inventory_with_equip_drop(&before, true)
            .map_err(|error| format!("{error:?}"))?,
        item_view::encode_character_inventory_with_equip_drop(&after, true)
            .map_err(|error| format!("{error:?}"))?,
        "40100 1\n40200 1\n".into(),
    ))
}

fn visible(inventory: &CharacterInventory) -> String {
    inventory
        .entries
        .iter()
        .map(|item| format!("{} {}\n", item.item_definition_ref, item.count))
        .collect()
}

#[test]
fn blue_surprise_bag_inventory_payload_replays_and_invalid_delta_is_atomic() -> Result<(), BoxError>
{
    replay(fixture()?, None)
}

#[test]
#[ignore = "requires a live W19a capture"]
fn w19a_live_replay_requires_one_new_red_present() -> Result<(), BoxError> {
    let (before, after, expected) = captured()?;
    let (present, inventory) = expected.split_once('\n').ok_or("missing red present reference")?;
    replay((before, after, inventory.to_owned()), Some(present.parse()?))
}

fn replay(
    (before_payload, after_payload, expected): (Vec<u8>, Vec<u8>, String),
    present: Option<u32>,
) -> Result<(), BoxError> {
    block_on(async {
        let before = item_view::decode_character_inventory_with_equip_drop(&before_payload, true)
            .map_err(|error| format!("before inventory: {error:?}"))?;
        let _after = item_view::decode_character_inventory_with_equip_drop(&after_payload, true)
            .map_err(|error| format!("after inventory: {error:?}"))?;
        let before_visible = visible(&before);
        let admission_inventory = before.clone();
        let (client, mut server) = tokio::io::duplex(256 * 1024);
        let (valid_sent, valid_received) = tokio::sync::oneshot::channel();
        let (continue_invalid, continue_invalid_received) = tokio::sync::oneshot::channel();
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                CLIENT_SUPPORTED_CAPABILITIES,
                &[4, 6, 12],
                &[],
                item_snapshot(vec![])?,
                &[inventory_domain(3, &admission_inventory)?],
            )
            .await?;
            write_frame(
                &mut server,
                &encode_state_delta(
                    1,
                    41,
                    STATE_DOMAIN_CHARACTER_INVENTORY,
                    3,
                    4,
                    item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    &after_payload,
                )?,
            )
            .await?;
            let _ = valid_sent.send(());
            continue_invalid_received.await?;
            write_frame(
                &mut server,
                &encode_state_delta(
                    1,
                    42,
                    STATE_DOMAIN_CHARACTER_INVENTORY,
                    4,
                    5,
                    item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    &[0xff],
                )?,
            )
            .await?;
            Ok::<(), BoxError>(())
        });
        let mut session = Session::admit(client, item_admission()?).await?;
        assert_eq!(
            visible(session.inventory().ok_or("inventory absent at admission")?),
            before_visible
        );
        valid_received.await?;
        session.service_liveness(Duration::from_millis(20)).await?;
        assert_eq!(
            visible(session.inventory().ok_or("inventory absent after replay")?),
            expected
        );
        if let Some(present) = present {
            let quantity = |inventory: &CharacterInventory| {
                inventory.entries.iter()
                    .filter(|item| item.item_definition_ref.get() == present)
                    .map(|item| u64::from(item.count.get()))
                    .sum::<u64>()
            };
            let inventory = session.inventory().ok_or("inventory absent after replay")?;
            assert_eq!(quantity(inventory).checked_sub(quantity(&before)), Some(1));
        }
        let applied = session.inventory().cloned();
        let _ = continue_invalid.send(());
        assert!(
            session
                .service_liveness(Duration::from_millis(20))
                .await
                .is_err()
        );
        assert_eq!(session.inventory(), applied.as_ref());
        drop(session);
        peer.await??;
        Ok::<(), BoxError>(())
    })?
}
