use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::condition_persistence::BEFORE_CONDITION_CHECKPOINT;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, LogoutReply,
    serve_admitted,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::party_skull::{
    CAPABILITY_PARTY_SKULL_V1, COMMAND_TYPE_PARTY_SKULL_QUERY, PartyIcon, decode_party_icons,
};
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, ClientCommandValue, CommandStatus, decode_command_result,
    encode_client_command, party::CAPABILITY_PARTY_V1,
    world_spatial_entities::{CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef},
};
use std::{
    future::{Future, poll_fn},
    sync::Arc,
    task::Poll,
    time::Duration,
};
use tokio::{
    io::{AsyncWriteExt, DuplexStream},
    sync::Notify,
};

#[test]
fn logout_waits_for_gameplay_fence_holder_at_condition_checkpoint() -> TestResult {
    with_player("s02l_logout", async |h, owner, admitted| {
        let barrier = Arc::new((Notify::new(), Notify::new()));
        let logout = BEFORE_CONDITION_CHECKPOINT.scope(
            Arc::clone(&barrier),
            owner.logout_command(admitted, admitted.continuity.next_command_id),
        );
        tokio::pin!(logout);
        tokio::select! {
            reply = &mut logout => return Err(format!("logout before checkpoint: {reply:?}").into()),
            () = barrier.0.notified() => {}
        }
        // Poll the real character_authority gameplay-fence owner until it checks
        // out the holder, then leave that future parked during the release read.
        let read = h.root.observe_current_gameplay_fence(
            owner.character,
            admitted.game_session_id,
            false,
        );
        tokio::pin!(read);
        assert!(poll_fn(|cx| Poll::Ready(read.as_mut().poll(cx))).await.is_pending());
        assert!(!h.root.is_ready());
        barrier.1.notify_one();
        assert!(poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx))).await.is_pending());
        assert!(read.await.map_err(debug)?.is_some());
        assert_eq!(logout.await, LogoutReply::Result(LogoutResult::Accepted));
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?;
        assert_eq!(current.session_state(), GameSessionState::Terminal);
        Ok(())
    })
}

#[test]
fn party_icon_query_retries_and_returns_typed_busy_until_holder_returns() -> TestResult {
    with_player("s02l_icons", async |h, owner, mut admitted| {
        install_policy(h, admitted.world_id).await?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[CAPABILITY_WORLD_SPATIAL_ENTITIES, CAPABILITY_PARTY_V1, CAPABILITY_PARTY_SKULL_V1],
        )
        .ok_or("party icon capabilities")?;
        let actor = admitted.runtime_actor.ok_or("observer")?;
        let entity = owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .players
            .into_iter()
            .find(|player| player.actor == actor)
            .ok_or("positioned observer")?;
        let expected = [PartyIcon {
            entity: EntityRef {
                identity: actor.placement_identity(),
                generation: entity.generation,
            },
            shield: 0,
            skull: 0,
        }];

        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let read = owner.observe_party_icons(admitted);
        tokio::pin!(read);
        assert!(
            poll_fn(|cx| Poll::Ready(read.as_mut().poll(cx))).await.is_pending(),
            "icon query must wait for a returning holder"
        );
        assert!(owner.runtime.try_lock().is_ok());
        assert!(owner.states.spell_states.try_lock().is_ok());
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert_eq!(read.await?, expected);

        let (mut server, mut client) = tokio::io::duplex(32_768);
        let serving = async move {
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await
        };
        let driving = async move {
            let generation = admitted.continuity.connection_generation;
            super::party_skull_fixtures::icon_snapshot_revision(&mut client, generation).await?;
            let id = admitted.continuity.next_command_id;
            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            assert_eq!(
                query(&mut client, generation, id).await?,
                (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL.to_vec())
            );
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            let (status, payload) = query(&mut client, generation, id + 1).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(decode_party_icons(&payload).map_err(debug)?, expected);
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (_, result) = tokio::time::timeout(
            Duration::from_secs(10),
            super::fixture::join_two(serving, driving),
        )
        .await?;
        result
    })
}

/// What a client asks for every second or oftener leaves the one write connection to the
/// players' actions: it is answered while a write holds that connection.
#[test]
fn periodic_looks_are_answered_while_the_write_connection_is_busy() -> TestResult {
    with_player_and_reads("s02l_looks", 2, async |h, owner, mut admitted| {
        let world = admitted.world_id;
        install_policy(h, world).await?;
        // This fixture has no bundle World, whose offer alone holds the inventory capacity.
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                // The inventory capacity needs it; without it the selection drops 508.
                oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_PARTY_V1,
                CAPABILITY_PARTY_SKULL_V1,
                CAPABILITY_INVENTORY_CAPACITY_V1,
            ],
        )
        .ok_or("periodic look capabilities")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_INVENTORY_CAPACITY_V1)
        );
        assert_eq!(
            admitted.item_fence.ok_or("fence")?.connection_generation.get(),
            admitted.continuity.connection_generation
        );
        // The same look with the write connection free: the busy one must change nothing.
        let capacity = owner
            .observe_inventory_capacity(admitted)
            .await
            .ok_or("idle capacity")?;
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let icons = owner.observe_party_icons_for_push(admitted).await?;
        assert_eq!(
            icons.iter().map(|icon| (icon.shield, icon.skull)).collect::<Vec<_>>(),
            [(0, 0)]
        );
        assert!(
            owner
                .take_party_membership_notices(admitted)
                .await
                .is_some_and(|notices| notices.is_empty())
        );
        assert_eq!(owner.observe_inventory_capacity(admitted).await, Some(capacity));
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;

        // An unannounced change shows after the shared read is renewed, and the pushed icons
        // are the ones a query answers.
        let character = admitted.item_fence.ok_or("fence")?.character_id;
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,white_skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '1 hour') ON CONFLICT(character_id) DO UPDATE SET white_skull_until=EXCLUDED.white_skull_until")
            .bind(character.as_bytes().as_slice())
            .bind(world.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        let expected = owner.observe_party_icons(admitted).await?;
        assert_eq!(expected.iter().map(|icon| icon.skull).collect::<Vec<_>>(), [3]);
        tokio::time::timeout(Duration::from_secs(5), async {
            while owner.observe_party_icons_for_push(admitted).await.ok().as_ref()
                != Some(&expected)
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await?;
        Ok(())
    })
}

/// Two characters that log in together share one write connection. A login that finds it busy
/// at its reservation waits there: it does not start its whole admission round again.
#[test]
fn a_login_reserves_its_place_while_another_login_holds_the_write_connection() -> TestResult {
    with_player_and_reads("s02l_reserve_read", 2, async |h, owner, _| {
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let reserved = reserve(h, owner, 110).await;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        owner.rollback_runtime_player(reserved?).await.map_err(debug)?;
        Ok(())
    })?;
    with_player("s02l_reserve_wait", async |h, owner, _| {
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let (reserved, released) = tokio::join!(reserve(h, owner, 111), async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await
        });
        released?;
        owner.rollback_runtime_player(reserved?).await.map_err(debug)?;
        Ok(())
    })
}

async fn reserve(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    seed: u8,
) -> TestResult<oteryn_gameplay_entities::carrier::PlayerActorReservation> {
    let session = crate::foundation::GameSessionId::decode(&super::fixture::id(seed)).map_err(debug)?;
    let budget = crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, &h.root);
    owner
        .reserve_runtime_player(session, [seed; 32], [seed; 16], &budget)
        .await
        .map_err(debug)
}

async fn install_policy(h: &Harness, world: crate::foundation::WorldId) -> TestResult {
    let policy = "policy-1";
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2) ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).bind(policy).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'party-skull-fixture') ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).bind(policy).execute(&h.pool).await?;
    Ok(())
}

async fn query(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_PARTY_SKULL_QUERY,
            payload: &[],
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = super::party_membership_fixtures::read_live_frame(client, generation).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, id);
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
}

fn with_player(
    tag: &'static str,
    case: impl for<'a, 'f, 's> AsyncFnOnce(
        &'a Harness,
        &'a crate::gameplay_transport::ComposedFreshAdmission<'a, 'f, 's>,
        AdmittedSession,
    ) -> TestResult + Send + 'static,
) -> TestResult {
    with_player_and_reads(tag, 0, case)
}

fn with_player_and_reads(
    tag: &'static str,
    read_connections: u32,
    case: impl for<'a, 'f, 's> AsyncFnOnce(
        &'a Harness,
        &'a crate::gameplay_transport::ComposedFreshAdmission<'a, 'f, 's>,
        AdmittedSession,
    ) -> TestResult + Send + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let mut h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        h.root = h.root.clone().with_test_read_connections(read_connections);
        prepare_current_session(&h).await?;
        let deps = Dependencies::new()?;
        // Looks at carried things weigh them, which needs the active content.
        let content = if read_connections > 0 {
            Some(super::death_ml_loss_composed::production_generation_with_pin(deps.admitted.world_id, "content-1")?.0)
        } else {
            None
        };
        let result = {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = content.as_ref().and_then(|content| content.active());
            let mut admitted = deps.admitted;
            let current = FreshAdmissionStore::from_root(h.root.clone())
                .current_session(admitted.game_session_id)
                .await?;
            admitted.controller.as_mut().ok_or("controller")?.transport =
                current.current_transport().ok_or("transport")?;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;
                runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
            }
            deps.initialize(&owner).await;
            track(&owner, &deps)?;
            case(&h, &owner, admitted).await
        };
        h.cleanup().await?;
        result
    })
}
