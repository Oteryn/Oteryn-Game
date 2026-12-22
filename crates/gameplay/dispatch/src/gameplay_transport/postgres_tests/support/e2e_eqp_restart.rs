use super::{
    Dependencies, TestResult,
    e2e_eqp_wire::*,
    fixture::{Harness, debug, id, registered_node},
    house_transfer_fixtures::RecoverySource,
    source_boss_handoff_fixtures::publish_source_boss_successor_readiness,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentReceipt, AssignmentRequest, ControlActor,
    NodeIncarnationProof, OperationKey, RuntimeScopeAssignmentWriter,
};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CharacterId, GameSessionState, RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission, SeamRooms, SecureIdentifiers,
    connection::{
        AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, admit_frame,
        serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
    world_required_capabilities::BoundRequiredCapabilities,
};
use oteryn_protocol_oteryn::{self as wire, item_view as items, timed_item};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub(super) async fn exercise(
    h: &Harness,
    deps: &Dependencies,
    mut owner: ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    (recovery, replay): (&RecoverySource, &Replay<'_>),
    (gold, ring): (NonZeroU32, NonZeroU32),
    equipped: Durable,
) -> TestResult {
    let actor = lost.runtime_actor.ok_or("equipped actor")?;
    let session = lost.game_session_id;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("active timed item rules")?;
    let ring_definition = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: super::e2e_eqp_cases::RING.into(),
        revision_ref: "definition-r1".into(),
    };
    let worn = crate::gameplay_transport::timed_item_content::equipped_definition(
        native,
        &ring_definition,
    )
    .ok_or("active ring display definition")?;
    let worn_ref = native
        .item_index()
        .and_then(|index| {
            index.definition_ref(&worn.family, &worn.production_key, &worn.revision_ref)
        })
        .ok_or("active ring display reference")?;
    assert_ne!(worn_ref, ring, "the ring has a separate worn form");
    let (facts, _) = crate::gameplay_transport::timed_item::facts(native, &ring_definition)
        .ok_or("timed ring policy")?;
    let baseline = i64::try_from(facts.full.remaining_ms().ok_or("ring full duration")?)?;
    // The worn clock starts at the committed placement, so the checkpoint that settles the equip
    // already debits the time since then.
    let full = baseline;
    let baseline = equipped.timed[0]["remaining_ms"]
        .as_i64()
        .ok_or("equipped ring remaining_ms")?;
    assert!(
        baseline > 0 && baseline < full,
        "the equip debit is worn time"
    );
    let equip_writes = equipped.timed[1].as_array().ok_or("equip clock writes")?;
    assert_eq!(equip_writes.len(), 1);
    assert_eq!(equip_writes[0]["remaining_ms_before"], full);
    assert_eq!(equip_writes[0]["remaining_ms_after"], baseline);
    let clock_at = owner
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .get(&session)
        .and_then(|clock| clock.items.get(&id(71)))
        .ok_or("running equipped ring clock")?
        .at_ms;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(20))
        .ok_or("advance clock origin")?;
    let elapsed_since_equip = || -> TestResult<i64> {
        Ok(i64::try_from(owner.clock_origin.elapsed().as_millis())? - i64::try_from(clock_at)?)
    };
    let elapsed_before = elapsed_since_equip()?;
    {
        let _lane = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("timed equipment lane")?;
        assert!(owner.checkpoint_timed_equipment(actor, session, true).await);
    }
    let elapsed_after = elapsed_since_equip()?;
    let settled = durable(&h.pool, session).await?;
    let remaining = settled.timed[0]["remaining_ms"]
        .as_i64()
        .ok_or("settled ring remaining_ms")?;
    assert!(elapsed_before >= 20_000);
    assert!(remaining > 0 && (elapsed_before..=elapsed_after).contains(&(baseline - remaining)));
    let settled_writes = settled.timed[1].as_array().ok_or("settled clock writes")?;
    assert_eq!(settled_writes.len(), 2);
    assert_eq!(settled_writes[0], equip_writes[0]);
    let advance = settled_writes.last().ok_or("clock advance")?;
    assert_eq!(advance["remaining_ms_before"], baseline);
    assert_eq!(advance["remaining_ms_after"], remaining);
    assert_eq!(
        settled.audit, equipped.audit,
        "a partial duration tick has no item audit event"
    );
    assert_eq!(settled.placement, equipped.placement);
    assert_eq!(settled.unchanged_values, equipped.unchanged_values);
    assert_eq!(settled.equipment_revision, equipped.equipment_revision);
    assert_eq!(settled.bag_occupancy, equipped.bag_occupancy);
    assert_eq!(settled.move_capacity, equipped.move_capacity);
    assert_eq!(settled.receipts, equipped.receipts);
    assert_eq!(
        (settled.gold, settled.instances),
        (equipped.gold, equipped.instances)
    );

    // This signed resume succeeds with the original incarnation. It is the
    // positive control for the same continuity through the replacement owner.
    publish_loss(&owner, lost).await?;
    assert_eq!(durable(&h.pool, session).await?, settled);
    let (successor, inventory, reply) = signed_successor(
        &h.pool,
        &owner,
        lost,
        (82, &RecoverySource::token(82)?),
        replay,
    )
    .await?;
    assert_eq!(
        reply,
        items::encode_item_move_result(items::ItemMoveOutcome::Moved).map_err(debug)?
    );
    assert_inventory(&inventory, gold, worn_ref, 0, 1);
    assert!(
        inventory
            .entries
            .iter()
            .all(|entry| entry.item_definition_ref != ring)
    );
    assert_eq!(durable(&h.pool, session).await?, settled);
    publish_loss(&owner, successor).await?;
    assert_eq!(durable(&h.pool, session).await?, settled);

    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let prior = store.current_session(session).await?;
    let before_reassignment = fresh_admission_counts(&h.pool).await?;
    let deadline = prior
        .current_original_grace_deadline()
        .ok_or("published grace deadline")?;
    let epoch = prior
        .current_control_loss_epoch()
        .ok_or("published loss epoch")?;

    let world = owner.world_id;
    let channel = owner.channel_id;
    let active = owner.active_generation;
    let character = owner.character;
    drop(owner);
    let scope = RuntimeScopeRefV1::channel(world, channel);
    let node = registered_node(&h.root, 2).await?;
    assert_ne!(
        h.node.fact(),
        node.fact(),
        "restart uses an independent node incarnation"
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    let replacement = replace_scope(h, scope, &node).await?;
    let generation = replacement.assignment.ownership_generation;
    publish_source_boss_successor_readiness(h, &node, &replacement).await?;
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    h.root.claim_native_admission_source_custody(&node).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        *runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node.fact().node_id(),
            node.fact().registration_revision(),
            generation,
            replacement.assignment.source_revision,
            &replacement.assignment.decision_identity,
            2,
            runtime.content_pin().clone(),
        )
        .map_err(debug)?;
    }
    let scope_generation = ScopeOwnershipGeneration::new(generation).map_err(debug)?;
    let door_content =
        crate::world_runtime::ReferenceContentGeneration::from_content(deps.room.door())
            .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        scope_generation,
        door_content,
    );
    *deps.door.lock().await = crate::world_runtime::bind_native_entry_door(
        deps.room.door(),
        &door_fence,
        scope,
        scope_generation,
    )
    .map_err(debug)?;

    let mut restarted = deps.owner_from(&h.root, &node, character);
    restarted.active_generation = active;
    restarted.evidence = &recovery.evidence;
    restarted.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        scope,
        generation,
        "policy-1",
        restarted.offered_capabilities(),
    )
    .map_err(debug)?;

    let (reassigned, now) = store.current_session_at(session).await?;
    assert_eq!(
        reassigned.current_control_loss_epoch(),
        Some(epoch),
        "scope reassignment preserves the loss epoch"
    );
    assert_eq!(
        reassigned.current_original_grace_deadline(),
        Some(deadline),
        "scope reassignment preserves the original grace deadline"
    );
    assert!(
        now < deadline,
        "restart refusal must be exercised within grace"
    );
    assert_eq!(fresh_admission_counts(&h.pool).await?, before_reassignment);
    assert_eq!(durable(&h.pool, session).await?, settled);
    refuse_resume(h, &restarted, successor, 93, false).await?;
    assert_eq!(fresh_admission_counts(&h.pool).await?, before_reassignment);
    assert_eq!(durable(&h.pool, session).await?, settled);
    assert!(store.recovery_runtime_publication(session).await?.is_none());
    let after_refusal = store.current_session(session).await?;
    assert_eq!(
        after_refusal.session_state(),
        GameSessionState::Reconnectable
    );
    assert_eq!(
        after_refusal.current_original_grace_deadline(),
        Some(deadline)
    );
    assert_eq!(after_refusal.current_control_loss_epoch(), Some(epoch));
    assert_eq!(
        after_refusal.current_connection_generation(),
        prior.current_connection_generation()
    );
    let (reset_content, reset_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )?;
    let reset_room = reset_pin.qualified_room();
    let sequence = restarted
        .runtime
        .lock()
        .await
        .content_pin()
        .activation_sequence();
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: world,
                    channel_id: channel,
                    activation_sequence: sequence + 1,
                    previous_sequence: Some(sequence),
                    server_artifact_digest: reset_pin.identity().server_artifact_digest(),
                    client_artifact_digest: reset_pin.identity().client_artifact_digest(),
                    frame_binding_digest: reset_pin.frame_binding().digest(),
                },
            )
            .await?
    );
    let (ready, reset_epoch) = drain_retired_holder(h, &restarted, reset_room, deadline).await?;
    assert_eq!(
        store.current_session(session).await?.session_state(),
        GameSessionState::Terminal
    );
    assert_eq!(
        durable(&h.pool, session).await?,
        settled,
        "boot drain preserves the settled ring and audit rows"
    );

    let map = crate::map::spell_tiles::tests::movement_arena::world();
    let cells = map
        .movement_cells(reset_room.movement_cells())
        .map_err(debug)?;
    let entry = crate::content::NativeEntryStart {
        x: 100,
        y: 100,
        floor: 7,
    };
    let bundle_room = reset_room
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            entry,
        )
        .ok_or("fresh bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        sequence + 2,
        reset_pin.identity().server_artifact_digest(),
        reset_pin.identity().client_artifact_digest(),
        bundle_room.frame_binding().digest(),
        bundle_room.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let fresh_deps = Dependencies::with_content(
        pin.clone(),
        reset_room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let generation = ready.assignment.ownership_generation;
    let scope_generation = ScopeOwnershipGeneration::new(generation).map_err(debug)?;
    let runtime = tokio::sync::Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node.fact().node_id(),
            node.fact().registration_revision(),
            generation,
            ready.assignment.source_revision,
            &ready.assignment.decision_identity,
            2,
            pin,
        )
        .map_err(debug)?,
    );
    let mut restarted = fresh_deps.owner_from(&h.root, &node, character);
    restarted.runtime = (&runtime).into();
    restarted.movement_cells = (&cells).into();
    restarted.rooms = SeamRooms::new(None, Some(&bundle_room));
    restarted.evidence = &recovery.evidence;
    restarted.active_generation = reset_content.active();
    restarted.reset_epoch = reset_epoch;
    restarted.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[
            wire::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            wire::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            wire::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
        ],
        scope,
        generation,
        "policy-1",
        restarted.offered_capabilities(),
    )
    .map_err(debug)?;
    let native = restarted
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("fresh item rules")?;
    let index = native.item_index().ok_or("fresh item definitions")?;
    let gold = index
        .definition_ref("Item", super::e2e_eqp_cases::GOLD, "definition-r1")
        .ok_or("fresh gold definition")?;
    let ring = index
        .definition_ref("Item", super::e2e_eqp_cases::RING, "definition-r1")
        .ok_or("fresh ring definition")?;
    let worn_ref = index
        .definition_ref(&worn.family, &worn.production_key, &worn.revision_ref)
        .ok_or("fresh worn ring definition")?;
    let token = RecoverySource::fresh_token_for_generation(94, id(40), id(41), generation)?;
    let before_login = fresh_admission_counts(&h.pool).await?;
    assert_eq!(before_login, before_reassignment);
    let mut supported = successor
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    supported.extend_from_slice(restarted.required_capabilities.effective());
    supported.sort_unstable();
    supported.dedup();
    let frame = wire::encode_client_bootstrap(&wire::ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "item-continuity-fresh",
        supported_capabilities: &supported,
    })?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        let admitted = admit_frame(&mut server, &bootstrap, &restarted, &SecureIdentifiers)
            .await
            .map_err(|error| format!("fresh login after boot drain: {error:?}"))?;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        assert_ne!(admitted.game_session_id, session);
        assert_eq!(
            admitted
                .runtime_actor
                .ok_or("fresh actor")?
                .scope_generation(),
            scope_generation
        );
        disconnected(
            serve_admitted(&mut server, admitted, &restarted, IDLE_LIVENESS).await,
            "fresh",
        )
    };
    let driving = async {
        write_frame(&mut client, &frame).await?;
        let accepted = read_frame(&mut client).await?;
        let accepted = wire::decode_wire_envelope(&accepted)?;
        assert_eq!(accepted.message_type(), wire::MessageType::ServerAccepted);
        let accepted = wire::decode_server_accepted(accepted.payload())?;
        assert_ne!(accepted.game_session_id, session);
        assert!(
            accepted
                .selected_capabilities
                .contains(&items::CAPABILITY_ITEM_EQUIP_DROP_V1)
        );
        assert!(
            accepted
                .selected_capabilities
                .contains(&timed_item::CAPABILITY_TIMED_ITEM_V1)
        );
        let inventory =
            read_inventory_snapshot(&mut client, accepted.connection_generation).await?;
        assert_inventory(&inventory, gold, worn_ref, 0, 1);
        assert_inventory(&inventory, gold, ring, 0, 0);
        let [equipped] = inventory.equipment.as_slice() else {
            return Err("expected one equipped ring in the fresh snapshot".into());
        };
        assert_eq!(equipped.slot, items::EquipmentSlot::Ring);
        let inspect = timed_item::encode_timed_item_intent(timed_item::TimedItemIntent {
            action: timed_item::TimedAction::Inspect,
            target: equipped.item.handle,
            expected_revision: 0,
            npc: None,
        })
        .map_err(debug)?;
        send_command(
            &mut client,
            accepted.connection_generation,
            accepted.next_command_id,
            timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT,
            &inspect,
        )
        .await?;
        let result = read_result(
            &mut client,
            accepted.connection_generation,
            accepted.next_command_id,
            wire::CommandStatus::Accepted,
        )
        .await?;
        let inspected = timed_item::decode_timed_item_result(&result).map_err(debug)?;
        assert_eq!(inspected.disposition, timed_item::TimedDisposition::Ok);
        assert_eq!(inspected.remaining_ms, Some(u64::try_from(remaining)?));
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (fresh, ()) = tokio::try_join!(serving, driving)?;
    let after_login = fresh_admission_counts(&h.pool).await?;
    assert_eq!(
        after_login,
        (
            before_login.0 + 1,
            before_login.1 + 1,
            before_login.2 + 1,
            before_login.3 + 1,
        ),
        "fresh login advances the session ledger and reserves one transport"
    );
    let matching_membership: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_durability_fresh_admission_receipts f
          JOIN game_durability_session_use_memberships m USING(game_session_id,character_id)
          JOIN game_durability_transport_ref_reservations r USING(game_session_id,transport_ref)
          WHERE f.game_session_id=encode($1,'hex')::uuid AND m.membership_revision=$2
            AND m.operation_binding=f.transport_ref AND r.fresh_replay_key=f.replay_key
            AND r.reservation_owner=2 AND r.reconnect_attempt_ref IS NULL)",
    )
    .bind(fresh.game_session_id.as_bytes().as_slice())
    .bind(after_login.0)
    .fetch_one(&h.pool)
    .await?;
    assert!(
        matching_membership,
        "fresh session owns the new reservation"
    );
    assert_eq!(
        durable(&h.pool, session).await?,
        settled,
        "fresh login preserves the single settled clock interval"
    );
    assert_eq!(
        durable(&h.pool, fresh.game_session_id).await?.receipts,
        (0, 0)
    );
    refuse_resume(h, &restarted, successor, 95, false).await?;
    let after_refusal = store.current_session(session).await?;
    assert_eq!(fresh_admission_counts(&h.pool).await?, after_login);
    assert_eq!(
        after_refusal.current_control_loss_epoch(),
        Some(epoch),
        "terminal refusal preserves the original loss epoch"
    );
    assert_eq!(
        after_refusal.current_original_grace_deadline(),
        Some(deadline),
        "terminal refusal preserves the original grace deadline"
    );
    assert_eq!(
        durable(&h.pool, session).await?,
        settled,
        "retrying obsolete continuity cannot decrement the clock"
    );
    Ok(())
}

async fn fresh_admission_counts(pool: &sqlx::PgPool) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT revision::bigint, revision_floor::bigint,
          (SELECT count(*) FROM game_durability_session_use_memberships m WHERE m.character_id=l.character_id),
          (SELECT count(*) FROM game_durability_transport_ref_reservations r
            JOIN game_durability_reconnect_sessions s USING(game_session_id) WHERE s.character_id=l.character_id)
         FROM game_durability_session_use_ledgers l WHERE character_id=encode($1,'hex')::uuid AND complete",
    )
    .bind(id(41).as_slice())
    .fetch_one(pool)
    .await?)
}

async fn replace_scope(
    h: &Harness,
    scope: RuntimeScopeRefV1,
    node: &NodeIncarnationProof,
) -> TestResult<AssignmentReceipt> {
    use sha2::Digest;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("scope predecessor")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(moved) = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes(
                sha2::Sha256::digest(predecessor.ownership_generation.to_be_bytes()).into(),
            ),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: node.fact(),
            },
        })
        .await
        .map_err(debug)?
    else {
        return Err("runtime scope reassignment refused".into());
    };
    assert_eq!(
        moved.assignment.ownership_generation,
        predecessor.ownership_generation + 1
    );
    Ok(moved)
}

async fn drain_retired_holder(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    room: &crate::content::QualifiedNativeEntryRoom,
    deadline: i64,
) -> TestResult<(AssignmentReceipt, u64)> {
    let world = owner.world_id;
    let cells = room.movement_cells();
    let map = cells.scope().map_revision.as_str();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)",
    ).bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(map)
      .bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)",
    ).bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(map)
      .bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    let reset = h
        .root
        .retiring_world_reset(world)
        .await?
        .ok_or("retiring ring reset")?;
    let scope = RuntimeScopeRefV1::channel(world, owner.channel_id);
    let moved = replace_scope(h, scope, owner.holder).await?;

    let mut clock = tokio::time::interval(Duration::from_secs(1));
    tokio::time::timeout(Duration::from_secs(65), async {
        loop {
            clock.tick().await;
            let expired: bool = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint >= $1",
            )
            .bind(deadline)
            .fetch_one(&h.pool)
            .await?;
            if expired {
                return Ok::<(), sqlx::Error>(());
            }
        }
    })
    .await??;
    let epoch = h
        .root
        .finish_world_reset(owner.character, owner.holder, &reset, room, room)
        .await
        .map_err(debug)?
        .ok_or("ring boot reset did not drain")?;
    publish_source_boss_successor_readiness(h, owner.holder, &moved).await?;
    Ok((moved, epoch))
}
