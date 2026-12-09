use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, UseCommand, serve_admitted},
    equipment_move::move_equipment,
    item_move::{EquipmentMove, EquipmentMoveResult},
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::{
    self as protocol, ClientCommandValue,
    hotkey_equip::{COMMAND_TYPE_HOTKEY_EQUIP, Request},
    item_view::{EquipmentSlot, ItemMoveOutcome},
};
use tokio::io::AsyncWriteExt;

pub(super) fn scenario(carried: bool) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(
            admin,
            if carried { "a1h_hotkey_carried" } else { "a1h_hotkey_equipment" },
            true,
            false,
        )
        .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let sword = "oteryn:item.tibia.i3264";
        let definition = native
            .item_index()
            .ok_or("item index")?
            .definition_ref("Item", sword, "definition-r1")
            .ok_or("sword definition")?;
        let room = pin.qualified_room().clone();
        let frame = pin.frame_binding().digest();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let fence = current_fence(&owner, session).await?.item_fence();
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;

        let ring = "oteryn:item.tibia.i3052";
        item_look_fixtures::seed_main_backpack(&h, &[(ring, 1), (sword, 1)]).await?;
        let ring_item = ItemKey::Instance(id(71));
        assert_eq!(
            move_equipment(
                &owner,
                deps.actor,
                UseCommand { game_session_id: session, command_id: 90, item_fence: Some(fence) },
                EquipmentMove::Equip { item: ring_item, to: EquipmentSlot::Ring },
            )
            .await,
            EquipmentMoveResult::Committed
        );
        // Equip starts the clock at its full-budget default. Persist a known
        // elapsed interval before using the stored row as the comparison point.
        owner.clock_origin -= std::time::Duration::from_secs(1);
        {
            let _permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
            assert!(owner.checkpoint_timed_equipment(deps.actor, session, true).await);
        }
        let before: i64 = sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(20)).ok_or("test clock")?;

        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let requested: &[u32] = if carried {
            &[4, 6, 12, 14, 39, 179, 180]
        } else {
            &[4, 6, 12, 14, 39, 179]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, requested)
                .ok_or("hotkey capability selection")?;
        assert!(admitted.continuity.selected_capabilities.contains(179));
        assert_eq!(admitted.continuity.selected_capabilities.contains(180), carried);
        let command_id = admitted.continuity.next_command_id;
        let payload = Request { definition }.encode();
        let frame = protocol::encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue { command_id, command_type: COMMAND_TYPE_HOTKEY_EQUIP, payload: &payload },
        )
        .map_err(debug)?;
        let last_sequence = admitted.continuity.server_sequence;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
        client.shutdown().await?;
        let (end, commit_ack_lost) =
            crate::durability::character_equipment::with_lost_equipment_move_ack(
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
            )
            .await;
        assert!(commit_ack_lost, "the equipment COMMIT acknowledgement must be lost");
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("lost hotkey acknowledgement ended with {end:?}").into());
        };
        let checkpointed: i64 = sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        assert!(checkpointed <= before - 20_000, "the hotkey pre-write checkpoint advances the timed clock before receipt recovery");
        assert!(checkpointed > before - 60_000, "the hotkey pre-write checkpoint advances only one bounded interval");
        eprintln!("A1H_HOTKEY_PREWRITE_CHECKPOINT_OK carried={carried} remaining_ms={checkpointed}");
        let reference = crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(command_id).map_err(debug)?,
        );
        assert!(owner.states.command_ingress.pending_reconciliation(reference));
        assert_eq!(
            owner.lose_control_for_cause(lost, std::time::Duration::ZERO, None).await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );

        let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
            &owner,
            lost,
            reference,
            COMMAND_TYPE_HOTKEY_EQUIP,
            &payload,
            last_sequence,
        )
        .await?;
        assert_eq!(resumed.continuity.next_command_id, command_id + 1);
        assert_eq!(
            protocol::hotkey_equip::decode_reply(&replay).map_err(debug)?,
            ItemMoveOutcome::Moved
        );
        let equipped: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2")
            .bind(id(41).as_slice()).bind(sword).fetch_one(&h.pool).await?;
        assert_eq!(equipped, 1, "the hotkey item is equipped exactly once");
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_equipment_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
            .bind(session.as_bytes().as_slice()).bind(command_id.to_string()).fetch_one(&h.pool).await?;
        assert_eq!(receipts, 1, "the hotkey equipment transaction commits once");
        let after: i64 = sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        assert!(after <= before - 20_000, "replay preserves the elapsed timed clock");
        assert!(after > before - 60_000, "replay preserves one bounded interval");
        eprintln!("A1H_HOTKEY_DUPLICATE_REPLAY_OK carried={carried} receipts={receipts} equipped={equipped}");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
