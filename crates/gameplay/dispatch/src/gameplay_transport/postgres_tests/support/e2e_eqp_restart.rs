use super::{
    Dependencies, TestResult,
    e2e_eqp_wire::*,
    fixture::{Harness, debug, id, registered_node},
    fresh_fixture,
    house_transfer_fixtures::RecoverySource,
};
use crate::durability::{
    admission_authority_guards::{AdmissionGuardStore, GuardPublicationDisposition},
    runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    },
};
use crate::foundation::{
    ChannelRuntimeV1, CharacterId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    admission_authority_publication::*,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission, SecureIdentifiers,
    connection::{
        AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, admit_frame,
        serve_admitted,
    },
    world_required_capabilities::BoundRequiredCapabilities,
};
use oteryn_protocol_oteryn::{self as wire, item_view as items};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub(super) async fn exercise(
    h: &Harness,
    deps: &Dependencies,
    mut owner: ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    recovery: &RecoverySource,
    (gold, ring): (NonZeroU32, NonZeroU32),
    replay: &Replay<'_>,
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
    assert!(
        equipped.timed[0].is_null(),
        "a fresh duration budget is materialized lazily"
    );
    assert_eq!(equipped.timed[1], serde_json::json!([]));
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
    assert_eq!(settled_writes.len(), 1);
    let advance = settled_writes.last().ok_or("clock advance")?;
    assert_eq!(advance["remaining_ms_before"], baseline);
    assert_eq!(advance["remaining_ms_after"], remaining);
    assert_eq!(
        settled.audit, equipped.audit,
        "a partial duration tick has no item audit event"
    );
    assert_eq!(settled.placement, equipped.placement);
    assert_eq!(settled.receipts, equipped.receipts);
    assert_eq!(
        (settled.gold, settled.instances),
        (equipped.gold, equipped.instances)
    );

    // This signed resume succeeds with the original incarnation. It is the
    // positive control for the same continuity through the replacement owner.
    publish_loss(&owner, lost).await?;
    assert_eq!(durable(&h.pool, session).await?, settled);
    let (successor, inventory, reply) =
        signed_successor(&owner, lost, (82, &RecoverySource::token(82)?), replay).await?;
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

    let world = owner.world_id;
    let channel = owner.channel_id;
    let active = owner.active_generation;
    let character = owner.character;
    drop(owner);
    let scope = RuntimeScopeRefV1::channel(world, channel);
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("original scope owner")?;
    let node = registered_node(&h.root, 2).await?;
    assert_ne!(
        h.node.fact(),
        node.fact(),
        "restart uses an independent node incarnation"
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(replacement) = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([105; 32]),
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
    let generation = replacement.assignment.ownership_generation;
    assert_eq!(generation, predecessor.ownership_generation + 1);
    let key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    let guards = AdmissionGuardStore::from_root(h.root.clone());
    let previous = guards
        .load(std::slice::from_ref(&key))
        .await?
        .pop()
        .flatten()
        .ok_or("fenced readiness")?;
    assert_eq!(
        replacement.fenced_publication_revision,
        Some(previous.publication_revision)
    );
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut publisher = fresh_fixture::fresh::Source::new(now)?;
    publisher.rows.retain(|row| row.key == key);
    let row = publisher
        .rows
        .first_mut()
        .ok_or("runtime readiness fixture")?;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ownership_generation,
        ..
    } = &mut row.state
    else {
        return Err("runtime readiness fixture shape".into());
    };
    *ownership_generation = generation;
    row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
        expected_publication_revision: previous.publication_revision,
    };
    row.publication_revision = previous.publication_revision + 1;
    row.source.source_revision = previous.source.source_revision + 1;
    row.source.decision_identity = "eqp-restarted-runtime-ready".into();
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    assert_eq!(
        h.root
            .publish_runtime_readiness(&node, &publication)
            .await
            .map_err(debug)?,
        GuardPublicationDisposition::Applied
    );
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

    assert_eq!(durable(&h.pool, session).await?, settled);
    refuse_resume(h, &restarted, successor, 93, false).await?;
    assert_eq!(durable(&h.pool, session).await?, settled);
    // Fresh entry must respect the original durable grace deadline after a
    // crash. Observe that deadline without clearing the incumbent's claims.
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let mut poll = tokio::time::interval(Duration::from_millis(250));
    let expired = tokio::time::timeout(Duration::from_secs(65), async {
        loop {
            let (current, now) = store.current_session_at(session).await?;
            if current.session_state() == crate::foundation::GameSessionState::Terminal
                || current
                    .current_original_grace_deadline()
                    .is_some_and(|deadline| now >= deadline)
            {
                return Ok::<_, Box<dyn std::error::Error>>(current.session_state());
            }
            poll.tick().await;
        }
    })
    .await??;
    eprintln!("EQP ring post-restart grace elapsed state={expired:?}");
    assert_eq!(durable(&h.pool, session).await?, settled);
    let token = RecoverySource::fresh_token_for_generation(94, id(40), id(41), generation)?;
    let frame = wire::encode_client_bootstrap(&wire::ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "item-continuity-fresh",
        supported_capabilities: successor.continuity.selected_capabilities.as_slice(),
    })?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let admitted = match admit_frame(&mut server, &frame, &restarted, &SecureIdentifiers).await
        {
            Ok(admitted) => admitted,
            Err(error) => {
                assert_eq!(durable(&h.pool, session).await?, settled);
                let current = store.current_session(session).await?;
                let prior_claims: (bool, bool) = sqlx::query_as(
                    "SELECT EXISTS(SELECT 1 FROM game_durability_admission_account_guards WHERE holder_game_session_id=encode($1,'hex')::uuid),
                            EXISTS(SELECT 1 FROM game_durability_admission_character_guards WHERE holder_game_session_id=encode($1,'hex')::uuid)",
                ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
                return Err(format!(
                    "fresh login after reassignment and expired grace: {error:?}; old state={:?}, old scope generation={}, assigned generation={generation}, old account and character claims={prior_claims:?}",
                    current.session_state(), current.current_scope_generation().get(),
                ).into());
            }
        };
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        // This room offers inventory on fresh entry. The signed successor above
        // negotiated equipment, and the fresh session's equipment is checked in PostgreSQL.
        assert!(
            !admitted
                .continuity
                .selected_capabilities
                .contains(items::CAPABILITY_ITEM_EQUIP_DROP_V1)
        );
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
        let inventory = read_inventory_snapshot(&mut client).await?;
        assert_inventory(&inventory, gold, ring, 0, 0);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (fresh, ()) = tokio::try_join!(serving, driving)?;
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
    assert_eq!(
        durable(&h.pool, session).await?,
        settled,
        "retrying obsolete continuity cannot decrement the clock"
    );
    Ok(())
}
