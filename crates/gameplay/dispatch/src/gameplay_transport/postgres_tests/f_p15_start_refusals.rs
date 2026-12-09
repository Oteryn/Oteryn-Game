use super::*;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FreshAdmissionAuthority, UseCommand},
    item_view::{ItemKey, ItemViewContinuity, SessionItemView},
    loop_training::wire::dispatch,
};
use oteryn_protocol_oteryn::loop_training::{COMMAND_TYPE_EXERCISE_TRAINING, TrainingResult};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Instant,
};

fn field(out: &mut Vec<u8>, key: u8, mut value: u64) {
    out.push(key);
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

#[test]
fn malformed_exercise_start_preserves_charges_and_start_cooldown() -> TestResult {
    check(
        "malformed_exercise_start_preserves_charges_and_start_cooldown",
        Case::Malformed,
    )
}

#[test]
fn uncharged_item_refusal_preserves_charges_and_start_cooldown() -> TestResult {
    check(
        "uncharged_item_refusal_preserves_charges_and_start_cooldown",
        Case::Uncharged,
    )
}

#[test]
fn concurrent_trainers_leave_one_dummy_lease_and_preserve_the_losers_cooldown() -> TestResult {
    check(
        "concurrent_trainers_leave_one_dummy_lease_and_preserve_the_losers_cooldown",
        Case::Contention,
    )
}

#[test]
fn lost_final_charge_reply_resumes_with_one_burn_one_award_and_free_dummy() -> TestResult {
    check(
        "lost_final_charge_reply_resumes_with_one_burn_one_award_and_free_dummy",
        Case::LostReply,
    )
}

#[test]
fn public_and_private_dummies_bank_weapon_families_at_event_cutover() -> TestResult {
    for (private, magic) in [(false, false), (true, false), (false, true), (true, true)] {
        check(
            "public_and_private_dummies_bank_weapon_families_at_event_cutover",
            Case::Cutover { private, magic },
        )?;
    }
    Ok(())
}

enum Case {
    Malformed,
    Uncharged,
    Contention,
    LostReply,
    Cutover { private: bool, magic: bool },
}

fn check(name: &'static str, refusal: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let started = Instant::now();
                let result = scenario(admin, refusal).await;
                eprintln!(
                    "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
                    started.elapsed(),
                    result.is_ok()
                );
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "training refusal thread failed")??;
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let _neutral = test_clock::set(Schedule::parse(r#"{"events":[]}"#).map_err(debug)?, 0);
    let competing = matches!(case, Case::Contention);
    let lost_reply = matches!(case, Case::LostReply);
    let private = competing || lost_reply || matches!(case, Case::Cutover { private: true, .. });
    let magic = matches!(case, Case::Cutover { magic: true, .. });
    let h = Harness::create_with_admission_seed(admin, "p15_start_refusal", true, false).await?;
    let recovery = if lost_reply {
        use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
        let source = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        Some(source)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    if competing {
        h.seed_appearance_observer().await?;
        super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&h).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        deps.admitted.world_id,
        "content-1",
    )?;
    let active = controller.active().ok_or("active")?;
    let index = active
        .native_gameplay()
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let world = super::training_world_fixture::training_world(
        index,
        deps.admitted,
        [1, 1],
        u32::from(private),
        if private {
            "oteryn:item.tibia.i28559"
        } else {
            "oteryn:item.tibia.i16198"
        },
    )?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let cells = if private {
        use crate::content::{LogicalCell, ProjectV2DefinitionRef, ProjectV2Family};
        cells.with_bundle_house_for_test(
            ProjectV2DefinitionRef {
                family: ProjectV2Family::House,
                key: "oteryn:content.house.training-room".into(),
                revision: "definition-r1".into(),
            },
            [
                LogicalCell { x: 1, y: 0, z: 7 },
                LogicalCell { x: 2, y: 0, z: 7 },
            ]
            .into(),
            LogicalCell { x: 0, y: 0, z: 7 },
        )
    } else {
        cells
    };
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        world.map_revision_digest(),
        (1, 0, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        content_pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: 1,
                y: 0,
                floor: 7,
            },
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(source) = &recovery {
        owner.evidence = &source.evidence;
    }
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    let peer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let peer_actor = if competing {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(peer_session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        drop(runtime);
        deps.initialize_player(&owner, actor, peer_session).await;
        Some(actor)
    } else {
        None
    };
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 21, 54])
            .ok_or("selection")?;
    if lost_reply || matches!(case, Case::Cutover { .. }) {
        let gameplay = crate::durability::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: h
                .root
                .read_current_character(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .revision,
        };
        let formula = crate::content::training_formula::CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "content-1",
        )
        .map_err(debug)?;
        let before = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let after =
            crate::durability::character_build::convert_vocation(&formula, &before, "knight")
                .map_err(debug)?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        slot.commit_build(
            &h.root,
            &authority,
            &h.node,
            gameplay,
            crate::durability::character_build::BuildChangeRequest {
                occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(id(78))
                    .map_err(debug)?,
                cause: crate::durability::character_build::BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            &formula,
            None,
        )
        .await
        .map_err(|e| format!("vocation preparation: {e:?}"))?;
        drop(slot);
        owner.admit_loop_training(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    }
    // Existing fixture builders provision custody; production dispatch owns every tested write.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let weapon_key = if magic {
        "oteryn:item.tibia.i28556"
    } else {
        "oteryn:item.tibia.i28552"
    };
    seed_weapon(&mut tx, 41, 70, 72, 74, weapon_key).await?;
    if competing {
        seed_weapon(&mut tx, 101, 80, 82, 84, weapon_key).await?;
    }
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(
            73,
            "oteryn:item.tibia.i3271",
            "definition-r1",
            1,
        ),
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
                     VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,encode($5,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(73).as_slice()).bind(id(42).as_slice()).bind(id(76).as_slice())
            .execute(&mut *tx).await?;
    if lost_reply {
        sqlx::query(
            "INSERT INTO game_item_timed_states(item_instance_id, charges, state_revision)
                     VALUES(encode($1, 'hex')::uuid, 1, 1)",
        )
        .bind(id(72).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let dummy = ItemKey::MapBase {
        bundle_digest: world.base().digest(),
        placement_key: crate::map::view::placement_key(
            crate::map::overlay::TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
            if private { 1 } else { 2 },
        )
        .ok_or("placement")?,
        reset_epoch: 0,
    };
    if let Some(peer_actor) = peer_actor {
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session(peer_session)
            .await?;
        let peer = AdmittedSession {
            game_session_id: peer_session,
            runtime_actor: Some(peer_actor),
            item_fence: crate::gameplay_transport::item_fence_of(current),
            ..admitted
        };
        Box::pin(race_starts(&owner, &h.pool, [admitted, peer], dummy)).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    let weapon = ItemKey::Instance(id(72));
    let uncharged = ItemKey::Instance(id(73));
    let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    let handles = items
        .map_view(&[weapon, uncharged, dummy], |table| {
            Ok([weapon, uncharged, dummy].map(|key| table.handle(&key)))
        })
        .map_err(debug)?;
    let [Some(weapon), Some(uncharged), Some(dummy)] = handles else {
        return Err("fixture item handles absent".into());
    };
    let start = |handle| {
        let mut bytes = vec![8, 1];
        field(&mut bytes, 16, handle);
        field(&mut bytes, 24, dummy.get());
        bytes
    };
    let send = async |command_id, payload: &[u8]| {
        dispatch(
            &owner,
            admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            COMMAND_TYPE_EXERCISE_TRAINING,
            payload,
            Some(&items),
        )
        .await
    };
    owner
        .states
        .test_owner_time
        .store(owner.owner_now().get().saturating_add(1), Ordering::Relaxed);
    if lost_reply {
        let active = send(900, &start(weapon.get()))
            .await
            .ok_or("one-charge Start")?;
        assert_eq!((active.disposition, active.charges), (1, 1));
        Box::pin(reconnect_after_burn(&owner, &h, admitted)).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if matches!(case, Case::Cutover { .. }) {
        // Crystal 201189f8 data/scripts/actions/items/exercise_training_weapons.lua:
        // 111-119 (600 mana or 7 tries, dummy percentage, one charge), 133-141
        // (attack cadence), and lines 1 and 200-212 (ten-second Start exhaust).
        // Crystal data/items/items.xml:53481-53552 (500-charge exercise weapons).
        // TibiaWiki: https://tibia.fandom.com/wiki/Exercise_Weapons
        let edge = 1_788_494_400;
        let schedule = oteryn_gameplay_foundation::scheduled_events::content_schedule();
        let clock = test_clock::set(schedule.clone(), edge - 3);
        let start = start(weapon.get());
        let begun = send(1, &start).await.ok_or("cutover Start")?;
        assert_eq!((begun.disposition, begun.charges), (1, 500));
        let ticks = &owner.states.test_owner_time;
        ticks.fetch_add(1_999_999, Ordering::Relaxed);
        let before_tick = send(2, &[8, 2])
            .await
            .ok_or("Status just before first charge")?;
        assert_eq!((before_tick.disposition, before_tick.charges), (1, 500));
        drop(clock);
        let clock = test_clock::set(schedule.clone(), edge - 1);
        ticks.fetch_add(1, Ordering::Relaxed);
        let first_tick = send(3, &[8, 2]).await.ok_or("Status at first charge")?;
        assert_eq!((first_tick.disposition, first_tick.charges), (1, 499));
        drop(clock);
        let _clock = test_clock::set(schedule.clone(), edge + 1);
        ticks.fetch_add(2_000_000, Ordering::Relaxed);
        let ended = send(4, &[8, 3]).await.ok_or("cutover Stop")?;
        assert_eq!((ended.disposition, ended.charges), (2, 498));
        let receipts: Vec<(i16, i32, i32, i64)> = sqlx::query_as(
            "SELECT family, charges_before, charges_after, gain FROM game_character_exercise_receipts ORDER BY committed_character_revision"
        ).fetch_all(&h.pool).await?;
        let (family, gain) = match (private, magic) {
            (false, true) => (0, 600),
            (true, true) => (0, 660),
            (_, false) => (3, 7),
        };
        assert_eq!(
            receipts,
            [(family, 500, 499, gain), (family, 499, 498, gain * 2)]
        );
        ticks.fetch_add(5_999_999, Ordering::Relaxed);
        assert_eq!(send(5, &start).await, Some(TrainingResult::REFUSED));
        ticks.fetch_add(1, Ordering::Relaxed);
        let restarted = send(6, &start).await.ok_or("Start at cooldown boundary")?;
        assert_eq!((restarted.disposition, restarted.charges), (1, 498));
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    let payload = if matches!(case, Case::Malformed) {
        let mut malformed = start(weapon.get());
        malformed.pop();
        malformed
    } else {
        start(uncharged.get())
    };
    assert_eq!(send(1, &payload).await, Some(TrainingResult::REFUSED));
    let writes: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_timed_states),
                    (SELECT count(*) FROM game_character_exercise_receipts),
                    (SELECT count(*) FROM game_exercise_dummy_reservations),
                    (SELECT count(*) FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                     WHERE i.lifecycle=1)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(writes, (0, 0, 0, 2));
    let started = send(2, &start(weapon.get()))
        .await
        .ok_or("charged start reply")?;
    assert_eq!(
        (started.disposition, started.charges),
        (1, 500),
        "refusal must leave the start cooldown ready"
    );
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn seed_weapon(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: u8,
    backpack: u8,
    weapon: u8,
    transaction: u8,
    definition: &str,
) -> TestResult {
    let make_item = crate::durability::item_fee_burn::test_support::item;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "{}{}",
        make_item(backpack, "oteryn:item.tibia.i2854", "definition-r1", 1),
        make_item(weapon, definition, "definition-r1", 1),
    )))
    .execute(&mut **tx)
    .await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(character).as_slice()).bind(id(backpack).as_slice()).bind(id(42).as_slice()).bind(id(transaction).as_slice())
        .execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(character).as_slice()).bind(id(backpack).as_slice()).bind(id(weapon).as_slice()).bind(id(42).as_slice()).bind(id(transaction+1).as_slice())
        .execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(character).as_slice()).execute(&mut **tx).await?;
    Ok(())
}

async fn race_starts(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    players: [AdmittedSession; 2],
    dummy: ItemKey,
) -> TestResult {
    let send = async |player: usize, command_id, stop| -> TestResult<TrainingResult> {
        let admitted = players[player];
        let weapon = ItemKey::Instance(id([72, 82][player]));
        let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
        let (weapon, dummy) = items
            .map_view(&[weapon, dummy], |table| {
                Ok((table.handle(&weapon), table.handle(&dummy)))
            })
            .map_err(debug)?;
        let mut payload = vec![8, if stop { 3 } else { 1 }];
        if !stop {
            field(&mut payload, 16, weapon.ok_or("weapon handle")?.get());
            field(&mut payload, 24, dummy.ok_or("dummy handle")?.get());
        }
        dispatch(
            owner,
            admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: admitted.item_fence,
            },
            COMMAND_TYPE_EXERCISE_TRAINING,
            &payload,
            Some(&items),
        )
        .await
        .ok_or_else(|| "exercise reply missing".into())
    };
    owner
        .states
        .test_owner_time
        .store(owner.owner_now().get().saturating_add(1), Ordering::Relaxed);
    // Each dispatch can enter the spell-save owner. Keep the two futures off
    // the stack while both trainers are waiting for the same dummy.
    let first = Box::pin(send(0, 1, false));
    let second = Box::pin(send(1, 1, false));
    let (first, second) = tokio::join!(first, second);
    let replies = [first?, second?];
    let winner = usize::from(replies[0] == TrainingResult::REFUSED);
    let loser = 1 - winner;
    assert_eq!(replies[loser], TrainingResult::REFUSED);
    assert_eq!(
        (replies[winner].disposition, replies[winner].charges),
        (1, 500)
    );

    // Exercise the active reservation after both concurrent admission reads finish.
    assert_eq!(send(loser, 2, false).await?, TrainingResult::REFUSED);
    let leases: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(game_session_id) FROM game_exercise_dummy_reservations",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(
        leases,
        [players[winner].game_session_id.as_bytes().to_vec()]
    );
    let writes: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_timed_states),
                (SELECT count(*) FROM game_character_exercise_receipts),
                (SELECT count(*) FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.lifecycle=1)"
    ).fetch_one(pool).await?;
    assert_eq!(writes, (0, 0, 3));
    let stopped = send(winner, 2, true).await?;
    assert_eq!((stopped.disposition, stopped.charges), (2, 500));
    let started = send(loser, 3, false).await?;
    assert_eq!((started.disposition, started.charges), (1, 500));
    Ok(())
}

async fn reconnect_after_burn(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted},
        loop_training::EXERCISE_READBACK_BARRIER,
        tcp_tls::write_frame,
    };
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use std::time::Duration;

    let lease: i64 = sqlx::query_scalar("SELECT count(*) FROM game_exercise_dummy_reservations")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(lease, 1);
    owner
        .states
        .test_owner_time
        .fetch_add(2_000_000, Ordering::Relaxed);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let mut client = tokio::net::TcpStream::connect(listener.local_addr()?).await?;
    let (mut server, _) = listener.accept().await?;
    owner.states.command_ingress.admit(admitted.game_session_id);
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: COMMAND_TYPE_EXERCISE_TRAINING,
            payload: &[8, 3],
        },
    )
    .map_err(debug)?;
    let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let serving = EXERCISE_READBACK_BARRIER.scope(
        Arc::clone(&barrier),
        Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)),
    );
    let cut_transport = async {
        write_frame(&mut client, &frame).await?;
        barrier.0.notified().await;
        // The barrier is after COMMIT and before the command result is sent.
        let charges_after: i32 =
            sqlx::query_scalar("SELECT charges_after FROM game_character_exercise_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(charges_after, 0);
        drop(client);
        barrier.1.notify_one();
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, disconnected) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(serving, cut_transport)
    })
    .await?;
    disconnected?;
    drop(server);
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("expected socket disconnect, got {end:?}").into());
    };
    maintain_ready(&h.root).await?;
    assert_eq!(
        owner.lose_control(ended, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(7)?;
    let resumed = resume_same_session(
        owner,
        admitted.game_session_id,
        &token,
        7,
        &[4, 6, 18, 21, 54],
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    for (session, expected) in [(admitted, 4), (resumed, 2), (resumed, 2)] {
        let status = dispatch(
            owner,
            session,
            UseCommand {
                game_session_id: session.game_session_id,
                command_id: session.continuity.next_command_id,
                item_fence: session.item_fence,
            },
            COMMAND_TYPE_EXERCISE_TRAINING,
            &[8, 2],
            None,
        )
        .await
        .ok_or("exercise Status after reconnect")?;
        assert_eq!((status.disposition, status.charges), (expected, 0));
    }
    let committed_revision: String = sqlx::query_scalar(
        "SELECT committed_character_revision::text FROM game_character_exercise_receipts",
    )
    .fetch_one(&h.pool)
    .await?;
    let expected = oteryn_protocol_oteryn::loop_training::encode_training_result(TrainingResult {
        disposition: 2,
        revision: committed_revision.parse()?,
        pool_seconds: 0,
        charges: 0,
    })
    .map_err(debug)?;
    let replay = encode_client_command(
        resumed.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: COMMAND_TYPE_EXERCISE_TRAINING,
            payload: &[8, 3],
        },
    )
    .map_err(debug)?;
    let mut framed = u32::try_from(replay.len())?.to_be_bytes().to_vec();
    framed.extend(replay);
    let (_, output) = Box::pin(super::weather_wire_fixtures::fixture_access::serve_input(
        owner, resumed, &framed,
    ))
    .await?;
    let mut reader = output.as_slice();
    let mut replay_count = 0;
    while !reader.is_empty() {
        let bytes = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, admitted.continuity.next_command_id);
            assert_eq!(
                result.status,
                oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
            );
            assert_eq!(result.payload, expected);
            eprintln!("P15_BURN_REPLAY_BYTES {:?}", result.payload);
            replay_count += 1;
        }
    }
    assert_eq!(replay_count, 1);
    let receipts: Vec<(i32, i32, i64)> = sqlx::query_as(
        "SELECT charges_before, charges_after, gain FROM game_character_exercise_receipts",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, [(1, 0, 7)]);
    let persisted: (i16, i64, i64, i64) = sqlx::query_as(
        "SELECT lifecycle, (SELECT sword_tries FROM game_character_build_state),
             (SELECT count(*) FROM game_item_timed_state_writes WHERE event_id IS NOT NULL),
             (SELECT count(*) FROM game_exercise_dummy_reservations)
         FROM game_item_instances WHERE item_instance_id=encode($1, 'hex')::uuid",
    )
    .bind(id(72).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(persisted, (2, 7, 1, 0));
    Ok(())
}
