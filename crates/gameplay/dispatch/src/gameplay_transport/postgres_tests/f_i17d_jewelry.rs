use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
use oteryn_protocol_oteryn::{self as protocol, CommandStatus, item_view::ItemMoveOutcome};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

const SWORD: &str = "oteryn:item.tibia.i3264";
const RING: &str = "oteryn:item.tibia.i3004";
const NECKLACE: &str = "oteryn:item.tibia.i3056";

#[test]
fn jewelry_hotkeys_refuse_early_and_commit_at_independent_deadlines() -> TestResult {
    run(
        "jewelry_hotkeys_refuse_early_and_commit_at_independent_deadlines",
        Case::Deadlines,
    )
}

#[test]
fn pending_spell_and_death_refuse_jewelry_without_advancing_clock_or_custody() -> TestResult {
    run(
        "pending_spell_and_death_refuse_jewelry_without_advancing_clock_or_custody",
        Case::Locks,
    )
}

#[test]
fn disconnect_during_coalesced_hotkey_recovers_one_commit_after_lost_ack() -> TestResult {
    run(
        "disconnect_during_coalesced_hotkey_recovers_one_commit_after_lost_ack",
        Case::LostAck,
    )
}

#[test]
fn replacing_session_generation_while_hotkey_waits_preserves_custody() -> TestResult {
    run(
        "replacing_session_generation_while_hotkey_waits_preserves_custody",
        Case::ReplacedGeneration,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Deadlines,
    Locks,
    LostAck,
    ReplacedGeneration,
}

fn run(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "i17d_jewelry", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let index = generation
            .native_gameplay()
            .ok_or("native gameplay")?
            .item_index()
            .ok_or("item index")?;
        let [sword, ring, necklace] = [SWORD, RING, NECKLACE].map(|key| {
            index
                .definition_ref("Item", key, "definition-r1")
                .map(|definition| protocol::hotkey_equip::Request { definition }.encode())
        });
        let (sword, ring, necklace) = (
            sword.ok_or("sword definition")?,
            ring.ok_or("ring definition")?,
            necklace.ok_or("necklace definition")?,
        );
        let room = pin.qualified_room().clone();
        let frame_digest = pin.frame_binding().digest();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                crate::foundation::MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        let recovery = if matches!(case, Case::LostAck) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.runtime_actor = Some(deps.actor);
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let capabilities: &[u32] = if matches!(case, Case::LostAck) {
            &[4, 6, 12, 14, 39, 179]
        } else {
            &[4, 6, 12, 14, 179]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, capabilities)
                .ok_or("hotkey capabilities")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_digest.as_slice()).execute(&harness.pool).await?;
        item_look_fixtures::seed_main_backpack(&harness, &[(SWORD, 1), (RING, 1), (NECKLACE, 1)])
            .await?;

        let clock = owner.freeze_owner_clock_for_test();
        let time = &owner.states.test_owner_time;
        let start = time.load(Ordering::Relaxed);
        if matches!(case, Case::LostAck) {
            recover_pending(&owner, admitted, &harness.pool, &sword, start).await?;
            drop(clock);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serve = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
        let exercise = async {
            while protocol::decode_wire_envelope(
                &item_look_fixtures::read_frame(&mut client).await?,
            )
            .map_err(debug)?
            .message_type()
                != protocol::MessageType::SnapshotCommit
            {}
            use CommandStatus::{Accepted, DuplicateReplay};
            use ItemMoveOutcome::{Moved, Rejected};
            if matches!(case, Case::Locks) {
                lock_refusals(
                    &mut client,
                    &harness.pool,
                    &owner,
                    deps.actor,
                    admitted.game_session_id,
                    &ring,
                )
                .await?;
                client.shutdown().await?;
                return Ok(());
            }
            if matches!(case, Case::ReplacedGeneration) {
                fence_pending(&mut client, &harness.pool, &owner, admitted, &sword, start).await?;
                client.shutdown().await?;
                return Ok(());
            }
            // Crystal 201189f8 src/game/game.cpp:3712-3732,3796-3804 separates
            // the three timers. config.lua.dist:454,456-457 sets 200/500/500 ms.
            // This route test uses Oteryn's 200 ms for all three slots.
            for (at, command, payload, status, outcome, receipts, slots) in [
                (0, 1, &sword, Accepted, Moved, 1, &[5][..]),
                (50, 2, &ring, Accepted, Moved, 2, &[5, 8][..]),
                (100, 3, &necklace, Accepted, Moved, 3, &[5, 7, 8][..]),
                (199, 4, &ring, Accepted, Rejected, 3, &[5, 7, 8][..]),
                (200, 5, &sword, Accepted, Moved, 4, &[7, 8][..]),
                (249, 6, &ring, Accepted, Rejected, 4, &[7, 8][..]),
                (250, 7, &ring, Accepted, Moved, 5, &[7][..]),
                (299, 7, &ring, DuplicateReplay, Moved, 5, &[7][..]),
                (299, 8, &necklace, Accepted, Rejected, 5, &[7][..]),
                (300, 9, &necklace, Accepted, Moved, 6, &[][..]),
                (449, 10, &ring, Accepted, Rejected, 6, &[][..]),
                (450, 11, &ring, Accepted, Moved, 7, &[8][..]),
            ] {
                let before = custody(&harness.pool).await?;
                if command == 5 {
                    // The earlier command's replay is a barrier inside the pending
                    // ordinary wait. Keep Tokio from auto-advancing during SQL I/O.
                    let (release, released) = std::sync::mpsc::channel::<()>();
                    let (ready, started) = tokio::sync::oneshot::channel();
                    let watchdog = tokio::task::spawn_blocking(move || {
                        let _ = ready.send(());
                        let _ = released.recv_timeout(Duration::from_secs(15));
                    });
                    started.await?;
                    tokio::time::pause();
                    send(&mut client, command, payload).await?;
                    press(&mut client, 1, &sword, DuplicateReplay, Moved).await?;
                    assert_eq!(custody(&harness.pool).await?, before);
                    time.store(start + at * 1000, Ordering::Relaxed);
                    tokio::time::advance(Duration::from_millis(1)).await;
                    tokio::time::resume();
                    drop(release);
                    watchdog.await?;
                    receive(&mut client, command, status, outcome).await?;
                } else {
                    time.store(start + at * 1000, Ordering::Relaxed);
                    press(&mut client, command, payload, status, outcome).await?;
                }
                let after = custody(&harness.pool).await?;
                assert_eq!(after.0, receipts, "command {command}");
                assert_eq!(
                    after.1.iter().map(|row| row.0).collect::<Vec<_>>(),
                    slots,
                    "command {command}"
                );
                if status == DuplicateReplay || outcome == Rejected {
                    assert_eq!(after, before, "command {command} changed custody");
                }
            }
            client.shutdown().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (result, _) = tokio::time::timeout(Duration::from_secs(45), async {
            tokio::join!(exercise, serve)
        })
        .await?;
        result?;
        drop(clock);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })?;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn lock_refusals(
    client: &mut DuplexStream,
    pool: &sqlx::PgPool,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    ring: &[u8],
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::actor_spell::PendingSpellMarker;
    use protocol::actor_spell::{SpellCastIntent, SpellTarget};
    use std::num::NonZeroU32;

    let marker = CommandRef::new(session, CommandId::new(900).map_err(debug)?);
    {
        let mut states = owner.states.spell_states.lock().await;
        states.pending_world_items.push(PendingSpellMarker {
            actor,
            session,
            command: marker,
            intent: SpellCastIntent {
                spell: NonZeroU32::MIN,
                target: SpellTarget::None,
                aim_at_target: false,
            },
            attempt: None,
        });
        assert!(states.has_pending_spell_commit(actor, session));
    }
    let before = custody(pool).await?;
    press(
        client,
        1,
        ring,
        CommandStatus::Rejected,
        ItemMoveOutcome::Rejected,
    )
    .await?;
    assert_eq!(custody(pool).await?, before);
    owner
        .states
        .spell_states
        .lock()
        .await
        .pending_world_items
        .retain(|pending| pending.command != marker);
    press(
        client,
        2,
        ring,
        CommandStatus::Accepted,
        ItemMoveOutcome::Moved,
    )
    .await?;
    let equipped = custody(pool).await?;
    assert_eq!(equipped.0, 1);
    assert_eq!(equipped.1.len(), 1);
    assert_eq!(equipped.1[0].0, 8);

    owner
        .states
        .test_owner_time
        .fetch_add(200_000, Ordering::Relaxed);
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let hit = states
            .apply_creature_damage_native(
                &runtime,
                actor,
                session,
                100_000,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                    owner.owner_now().get(),
                ),
            )
            .ok_or("lethal hit")?;
        assert_eq!(hit.damage.health_after, 0);
        assert!(states.is_dead(actor));
    }
    press(
        client,
        3,
        ring,
        CommandStatus::Rejected,
        ItemMoveOutcome::Rejected,
    )
    .await?;
    assert_eq!(custody(pool).await?, equipped);
    let now = Duration::from_micros(owner.owner_now().get());
    let gate = owner.states.world_gate.lock().map_err(debug)?;
    assert_eq!(gate.equip_delay(actor, 8, now), None);
    Ok(())
}

async fn recover_pending(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    sword: &[u8],
    start: u64,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::{ConnectionEnd, ControlLossResult};
    use CommandStatus::{Accepted, DuplicateReplay};
    use ItemMoveOutcome::{Moved, Rejected};
    use protocol::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let (inject_fault, switch_to_fault) = tokio::sync::oneshot::channel();
    let serve = async {
        let mut serve = std::pin::pin!(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS));
        tokio::select! {
            end = &mut serve => Err(Box::<dyn std::error::Error>::from(format!("connection ended before the pending burst: {end:?}"))),
            next = switch_to_fault => {
                next?;
                Ok(crate::durability::character_equipment::with_lost_equipment_move_ack(serve).await)
            }
        }
    };
    let drive = async move {
        while protocol::decode_wire_envelope(&item_look_fixtures::read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != protocol::MessageType::SnapshotCommit
        {}
        press(&mut client, 1, sword, Accepted, Moved).await?;
        let equipped = custody(pool).await?;
        assert_eq!(equipped.0, 1);
        assert_eq!(equipped.1.len(), 1);
        inject_fault
            .send(())
            .map_err(|()| "fault scope already closed")?;

        let (release, released) = std::sync::mpsc::channel::<()>();
        let (ready, started) = tokio::sync::oneshot::channel();
        let watchdog = tokio::task::spawn_blocking(move || {
            let _ = ready.send(());
            let _ = released.recv_timeout(Duration::from_secs(15));
        });
        started.await?;
        tokio::time::pause();
        owner
            .states
            .test_owner_time
            .store(start + 199_000, Ordering::Relaxed);
        send(&mut client, 2, sword).await?;
        send(&mut client, 3, sword).await?;
        send(&mut client, 1, sword).await?;
        receive(&mut client, 2, Accepted, Rejected).await?;
        let sequence = receive(&mut client, 1, DuplicateReplay, Moved).await?;
        assert_eq!(custody(pool).await?, equipped);
        drop(client);
        owner
            .states
            .test_owner_time
            .store(start + 200_000, Ordering::Relaxed);
        tokio::time::advance(Duration::from_millis(1)).await;
        tokio::time::resume();
        drop(release);
        watchdog.await?;
        Ok::<_, Box<dyn std::error::Error>>(sequence)
    };
    let ((end, lost_ack), sequence) = tokio::time::timeout(Duration::from_secs(45), async {
        tokio::try_join!(serve, drive)
    })
    .await??;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("pending hotkey ended with {end:?}").into());
    };
    assert!(lost_ack, "the surviving command reached its durable commit");
    let committed = custody(pool).await?;
    assert_eq!(committed.0, 2);
    assert!(committed.1.is_empty());
    let receipt_commands: Vec<String> = sqlx::query_scalar(
        "SELECT command_id::text FROM game_character_equipment_receipts ORDER BY command_id",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(receipt_commands, ["1", "3"]);

    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let command = CommandRef::new(lost.game_session_id, CommandId::new(3).map_err(debug)?);
    let (resumed, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        command,
        COMMAND_TYPE_HOTKEY_EQUIP,
        sword,
        sequence,
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    assert_eq!(
        protocol::hotkey_equip::decode_reply(&reply).map_err(debug)?,
        Moved
    );
    assert_eq!(custody(pool).await?, committed);
    Ok(())
}

async fn fence_pending(
    client: &mut DuplexStream,
    pool: &sqlx::PgPool,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    sword: &[u8],
    start: u64,
) -> TestResult {
    use CommandStatus::{Accepted, DuplicateReplay};
    use ItemMoveOutcome::{Moved, Stale};
    press(client, 1, sword, Accepted, Moved).await?;
    let before = custody(pool).await?;
    assert_eq!(before.0, 1);

    let (release, released) = std::sync::mpsc::channel::<()>();
    let (ready, started) = tokio::sync::oneshot::channel();
    let watchdog = tokio::task::spawn_blocking(move || {
        let _ = ready.send(());
        let _ = released.recv_timeout(Duration::from_secs(15));
    });
    started.await?;
    tokio::time::pause();
    owner
        .states
        .test_owner_time
        .store(start + 199_000, Ordering::Relaxed);
    send(client, 2, sword).await?;
    press(client, 1, sword, DuplicateReplay, Moved).await?;
    assert_eq!(custody(pool).await?, before);
    let fence = admitted.item_fence.ok_or("initial item fence")?;
    super::set_receipt_replay_generation(pool, fence, fence.connection_generation.get() + 1)
        .await?;
    owner
        .states
        .test_owner_time
        .store(start + 200_000, Ordering::Relaxed);
    tokio::time::advance(Duration::from_millis(1)).await;
    tokio::time::resume();
    drop(release);
    watchdog.await?;
    receive(client, 2, Accepted, Stale).await?;
    assert_eq!(custody(pool).await?, before);
    Ok(())
}

type Custody = (i64, Vec<(i16, String)>, Vec<(String, bool, String)>);

async fn custody(pool: &sqlx::PgPool) -> TestResult<Custody> {
    let receipts = sqlx::query_scalar("SELECT count(*) FROM game_character_equipment_receipts")
        .fetch_one(pool)
        .await?;
    let slots = sqlx::query_as("SELECT slot::smallint,item_instance_id::text FROM game_character_equipment_slots ORDER BY slot")
        .fetch_all(pool).await?;
    let sources = sqlx::query_as(
        "SELECT i.item_instance_id::text, e.item_instance_id IS NOT NULL, i.state_revision::text
         FROM game_item_instances i LEFT JOIN game_item_container_entries e USING (item_instance_id)
         WHERE i.definition_production_key IN ($1,$2,$3) ORDER BY i.item_instance_id",
    )
    .bind(SWORD)
    .bind(RING)
    .bind(NECKLACE)
    .fetch_all(pool)
    .await?;
    Ok((receipts, slots, sources))
}

async fn press(
    client: &mut DuplexStream,
    command_id: u64,
    payload: &[u8],
    status: CommandStatus,
    outcome: ItemMoveOutcome,
) -> TestResult {
    send(client, command_id, payload).await?;
    receive(client, command_id, status, outcome).await?;
    Ok(())
}

async fn send(client: &mut DuplexStream, command_id: u64, payload: &[u8]) -> TestResult {
    let frame = protocol::encode_client_command(
        1,
        &protocol::ClientCommandValue {
            command_id,
            command_type: protocol::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn receive(
    client: &mut DuplexStream,
    command_id: u64,
    status: CommandStatus,
    outcome: ItemMoveOutcome,
) -> TestResult<u64> {
    loop {
        let frame = item_look_fixtures::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!((result.command_id, result.status), (command_id, status));
            assert_eq!(
                protocol::item_view::decode_item_move_result_with_equip_drop(result.payload, true)
                    .map_err(debug)?,
                outcome,
                "command {command_id}"
            );
            return Ok(envelope.server_sequence());
        }
    }
}
