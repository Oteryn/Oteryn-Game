use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_use_audit::decode_item_use_envelope;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1, EquipmentSlot, durable_slot,
};
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_ITEM_USE_V1, COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget,
    decode_use_result, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

#[test]
fn equipped_hotkey_food_retires_last_unit_and_replays_on_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "equipped hotkey use scenario panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "equipped_hotkey_use", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let generation = controller.active().ok_or("active generation")?;
    let index = generation
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let room = activation.qualified_room().clone();
    let pin = ChannelContentPin::from_activation(
        world,
        activation.activation_sequence(),
        activation.identity().server_artifact_digest(),
        activation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        room.map_revision_digest(),
        (0, 0, 0),
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(id(43).as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let deps = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                deps.actor,
                deps.admitted.game_session_id,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("spell state")?;
    }

    let food = "oteryn:item.tibia.i3577";
    let backpack = "oteryn:item.tibia.i2854";
    let equipped = id(80);
    let spare = id(90);
    let bag = id(70);
    let slot = i16::from(durable_slot(EquipmentSlot::RightHand).ok_or("equipment slot")?);
    let character = fence.character_id.as_bytes().as_slice();
    // Seed already-loaded custody. The real USE runs with the normal database guards.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (item, key) in [(bag, backpack), (equipped, food), (spare, food)] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($1,'hex')::uuid)")
            .bind(item.as_slice()).bind(world.as_bytes().as_slice()).bind(key)
            .bind(index.revision(key).ok_or("item revision")?).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(character).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(character).bind(world.as_bytes().as_slice()).bind(slot).bind(equipped.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(character).bind(bag.as_slice()).bind(world.as_bytes().as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($1,'hex')::uuid)")
        .bind(spare.as_slice()).bind(world.as_bytes().as_slice()).bind(character).bind(bag.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    eprintln!("POSTGRES_STARTED I14-EQUIP equipped_hotkey_use");

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            // The item view requires the entity view (capability 4 `requires` 6): without it
            // the selection drops 4 and with it the item use and equipment capabilities.
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_ITEM_EQUIP_DROP_V1,
        ],
    )
    .ok_or("item use capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_ITEM_USE_V1)
    );
    let definition = index
        .definition_ref("Item", food, index.revision(food).ok_or("food revision")?)
        .ok_or("food definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (status, reply) =
        exchange(&owner, &mut admitted, 1, COMMAND_TYPE_USE_INTENT, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed
    );
    let replay = exchange(&owner, &mut admitted, 1, COMMAND_TYPE_USE_INTENT, &payload).await?;
    assert_eq!(replay, (CommandStatus::DuplicateReplay, reply));

    let spent: (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(equipped.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(spent, (0, 2));
    let equipped_after: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND slot=$2)")
        .bind(character).bind(slot).fetch_one(&h.pool).await?;
    assert!(!equipped_after);
    let spare_quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(spare.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(spare_quantity, 1);
    let receipts: Vec<(i16, String, String, Vec<u8>)> = sqlx::query_as(
        "SELECT u.source_equipment_slot, u.source_equipment_revision::text, e.revision::text, a.envelope
         FROM game_item_use_records u
         JOIN game_character_equipment_state e ON e.character_id = u.character_id
         JOIN game_item_audit_outbox a ON a.event_id = u.event_id
         WHERE u.character_id=encode($1,'hex')::uuid AND u.source_item_instance_id=encode($2,'hex')::uuid",
    )
    .bind(character)
    .bind(equipped.as_slice())
    .fetch_all(&h.pool)
    .await?;
    let [(recorded_slot, before, after, envelope)] = receipts.as_slice() else {
        return Err("equipped USE must have exactly one receipt and audit event".into());
    };
    assert_eq!(*recorded_slot, slot);
    assert_eq!(after.parse::<u64>()?, before.parse::<u64>()? + 1);
    let (_, audit) = decode_item_use_envelope(envelope).map_err(debug)?;
    // Field 16 is the optional equipment slot on the V1 USE audit payload.
    let mut slot_field = Vec::new();
    prost::encoding::uint32::encode(16, &u32::try_from(slot)?, &mut slot_field);
    assert!(prost::Message::encode_to_vec(&audit).ends_with(&slot_field));
    assert!(audit.source_entry.is_none());
    Ok(())
}
