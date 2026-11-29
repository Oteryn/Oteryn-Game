//! C20b live inventory replay and independent malformed-delta regression.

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

/// Replay only the admitted server's exact domain payload and negotiated layout.
#[test]
#[ignore = "requires a fresh C20b live capture"]
fn c20b_inventory_loss_snapshot_replays_and_invalid_payload_is_atomic() -> Result<(), BoxError> {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("C20b replay requires a fresh capture directory")?;
    let directory = std::path::Path::new(&directory);
    let payload = std::fs::read(directory.join("c20b-inventory.bin"))?;
    let metadata = std::fs::read_to_string(directory.join("c20b-expected.txt"))?;
    let field = |key: &str| -> Result<&str, BoxError> {
        let mut values = metadata.lines().filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        });
        let value = values.next().ok_or_else(|| format!("C20b missing {key}"))?;
        if values.next().is_some() {
            return Err(format!("C20b duplicate {key}").into());
        }
        Ok(value)
    };
    let session = field("session")?;
    assert_eq!(session, std::env::var("OTERYN_C20B_REPLAY_SESSION")?);
    assert_eq!(
        field("domain")?.parse::<u32>()?,
        STATE_DOMAIN_CHARACTER_INVENTORY
    );
    assert_eq!(field("sequence")?.parse::<u64>()?, 0);
    assert!(field("revision")?.parse::<u64>()? > 0);
    assert!(!payload.is_empty());
    assert_eq!(payload.len(), field("bytes")?.parse::<usize>()?);
    let inventory = item_view::decode_character_inventory_with_appearances(
        &payload,
        field("equip_drop")?.parse()?,
        field("appearances")?.parse()?,
    )
    .map_err(|error| format!("C20b inventory decode: {error:?}"))?;
    let backpack = inventory
        .main_backpack
        .ok_or("C20b replay backpack missing")?;
    assert_eq!(
        backpack.item_definition_ref.get(),
        field("backpack")?.parse::<u32>()?
    );
    assert_eq!(backpack.appearance_id, 2853);
    assert_eq!(backpack.count.get(), 1);
    assert!(inventory.entries.is_empty());
    assert_eq!(field("entries")?.parse::<usize>()?, 0);
    assert_eq!(
        inventory.equipment.len(),
        field("equipment")?.parse::<usize>()?
    );
    Ok(())
}
