use oteryn_session::test_support::wire::item_view::{self, STATE_DOMAIN_CHARACTER_INVENTORY};

/// Replay only the admitted server's exact domain payload and negotiated layout.
#[test]
#[ignore = "requires a fresh C20b live capture"]
fn c20b_inventory_loss_renders_in_live_panel() -> Result<(), crate::play::capture_test_support::Error> {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("C20b replay requires a fresh capture directory")?;
    let directory = std::path::Path::new(&directory);
    let payload = std::fs::read(directory.join("c20b-inventory.bin"))?;
    let metadata = std::fs::read_to_string(directory.join("c20b-expected.txt"))?;
    let field = |key: &str| -> Result<&str, crate::play::capture_test_support::Error> {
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
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
    use crate::play::capture_test_support::epoch;
    use oteryn_session::test_support::wire::{self, world_spatial_entities as entities};
    let sequence = field("sequence")?.parse::<u64>()?;
    let revision = field("revision")?.parse::<u64>()?;
    let mut caps = vec![4, 6];
    if field("equip_drop")?.parse()? { caps.push(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1); }
    if field("appearances")?.parse()? { caps.push(item_view::CAPABILITY_ITEM_APPEARANCE_V1); }
    caps.sort_unstable();
    let mut character = [2; 16];
    character[6] = 0x70;
    character[8] = 0x80;
    let own = entities::WorldSpatialEntity {
        motion: None,
        display_name: None,
        entity: entities::EntityRef { identity: character, generation: 1 },
        kind: entities::EntityKind::Player,
        position: wire::world_spatial::ActorPosition { x: 100, y: 200, floor: 7 },
        detail: entities::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let own_position = own.position;
    let spatial = entities::encode_world_spatial_entities_snapshot_with_fields(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32], actor_position: own_position,
            own_identity: character, entities: vec![own],
        }, entities::EntityFields::selected(&caps), &entities::EntityLights::new(),
    ).map_err(|error| format!("C20b fixture spatial: {error:?}"))?;
    let initial = wire::encode_single_chunk_snapshot(1, 1, sequence, &[
        wire::DomainSnapshot { domain_id: 1, revision: 1, snapshot_type: 2, payload: &spatial },
        wire::DomainSnapshot { domain_id: STATE_DOMAIN_CHARACTER_INVENTORY, revision,
            snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1, payload: &payload },
    ])?;
    let mut malformed = payload.clone();
    malformed.push(0xff);
    let delta = wire::encode_state_delta(
        1, sequence + 1, STATE_DOMAIN_CHARACTER_INVENTORY, revision, revision + 1,
        item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1, &malformed,
    )?;
    let uuid = |tag: u8| format!("{tag:02x}000000000070008000000000000000");
    let mut replay = epoch(serde_json::json!({
        "selected_capabilities": caps, "connection_generation": 1, "next_command_id": 1,
        "current_server_sequence": sequence, "schema_revision": 1,
        "game_session_id": session.replace('-', ""), "world_id": uuid(3), "channel_id": uuid(4)
    }), character, initial.into(), None, vec![delta]).await?;
    assert_eq!(replay.session.raw_inventory_snapshot(), Some((sequence, revision, payload.as_slice())));
    let (link, _commands, outbox) = crate::play::play_channel();
    crate::play::initialize_capture_admission(&replay.session, &outbox)?;
    let panel = link.inventory_panel();
    let inventory = panel.inventory.as_ref().ok_or("C20b inventory panel unavailable")?;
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
    assert_eq!(panel.rows(), vec![backpack]);
    assert!(link.inventory_select(backpack.handle));
    assert_eq!(link.inventory_panel().selected_item(), Some(backpack));
    assert_eq!(field("entries")?.parse::<usize>()?, 0);
    assert_eq!(
        inventory.equipment.len(),
        field("equipment")?.parse::<usize>()?
    );
    let before = replay.session.inventory().cloned();
    assert!(before.is_some());
    replay.trigger.send(()).await?;
    assert!(matches!(
        replay.session.service_liveness(std::time::Duration::from_secs(1)).await,
        Err(oteryn_session::SessionError::ItemView(_)),
    ));
    assert_eq!(replay.session.inventory(), before.as_ref());
    assert_eq!(link.inventory_panel().inventory, before);
    replay.trigger.send(()).await?;
    replay.peer.await??;
    Ok(())
    })
}
