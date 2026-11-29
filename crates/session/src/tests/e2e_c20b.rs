//! Independent malformed inventory delta regression.

use super::*;

#[test]
fn c20b_invalid_inventory_payload_is_atomic() -> Result<(), BoxError> {
    block_on(async {
        let payload = item_view::encode_character_inventory(&CharacterInventory::default())
            .map_err(|error| format!("C20b fixture encode: {error:?}"))?;
        let expected = (7, 0, 0, 0);
        let inventory = item_view::decode_character_inventory(&payload)
            .map_err(|error| format!("C20b inventory decode: {error:?}"))?;
        assert_eq!(usize::from(inventory.main_backpack.is_some()), expected.1);
        assert_eq!(inventory.entries.len(), expected.2);
        assert_eq!(inventory.equipment.len(), expected.3);

        let (client, peer) = item_peer(
            item_snapshot(vec![])?,
            vec![(
                STATE_DOMAIN_CHARACTER_INVENTORY,
                expected.0,
                item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload.clone(),
            )],
            vec![],
        );
        let session = Session::admit(client, item_admission()?).await?;
        assert_eq!(session.inventory(), Some(&inventory));
        let (sequence, revision, raw) = session
            .raw_inventory_snapshot()
            .ok_or("missing raw inventory snapshot")?;
        assert_eq!(sequence, 40);
        assert_eq!(revision, expected.0);
        assert_eq!(raw, payload);
        drop(session);
        peer.await??;

        let mut invalid = payload;
        invalid.push(0xff);
        let invalid_delta = encode_state_delta(
            1,
            41,
            STATE_DOMAIN_CHARACTER_INVENTORY,
            expected.0,
            expected.0 + 1,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &invalid,
        )?;
        let (client, peer) = item_peer(
            item_snapshot(vec![])?,
            vec![(
                STATE_DOMAIN_CHARACTER_INVENTORY,
                expected.0,
                item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                item_view::encode_character_inventory(&inventory)
                    .map_err(|error| format!("C20b before-invalid encode: {error:?}"))?,
            )],
            vec![ItemStep::Send(Step::Send(invalid_delta))],
        );
        let mut session = Session::admit(client, item_admission()?).await?;
        let before = session.inventory().cloned();
        assert!(matches!(
            session.service_liveness(Duration::from_millis(50)).await,
            Err(SessionError::ItemView(_))
        ));
        assert_eq!(session.inventory(), before.as_ref());
        drop(session);
        peer.await??;
        Ok(())
    })?
}
