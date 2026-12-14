use super::cyclopedia_fixtures::support;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MessageType, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::daily_boost as wire;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
#[path = "client_e2e/w13.rs"]
mod client_e2e;

use std::{io::ErrorKind, time::Duration};
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy)]
enum Case {
    Client,
    NoPools,
    ResetReadFailure,
    ReplacedConnection,
}

#[test]
fn f_w13_query_without_candidate_pools_refuses_cached_boost() -> TestResult {
    scenario(
        "f_w13_query_without_candidate_pools_refuses_cached_boost",
        Case::NoPools,
    )
}

#[test]
fn f_w13_reset_read_failure_closes_query_and_omits_stale_login_boost() -> TestResult {
    scenario(
        "f_w13_reset_read_failure_closes_query_and_omits_stale_login_boost",
        Case::ResetReadFailure,
    )
}

#[test]
fn f_w13_reconnect_after_lost_boost_reply_reads_the_new_epoch() -> TestResult {
    scenario(
        "f_w13_reconnect_after_lost_boost_reply_reads_the_new_epoch",
        Case::ReplacedConnection,
    )
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "w13_query", true, false).await?;
            let result = exercise(&h, case).await;
            h.cleanup().await?;
            result
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let recovery_source = if matches!(case, Case::ReplacedConnection) {
        let source = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(source)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let world = support::world(&deps, generation)?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation_pin.frame_binding().digest(),
        world.map_revision_digest(),
        (1, 0, 7),
    );
    support::seed(h, world.base().digest()).await?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    {
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
    }
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.active_generation = Some(generation);
    if let Some(source) = &recovery_source {
        owner.evidence = &source.evidence;
    }
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &crate::gameplay_transport::daily_boost::offered(
            owner.offered_capabilities(),
            owner.daily_boost_available(),
        ),
        &[wire::CAPABILITY_DAILY_BOOST_V1],
    )
    .ok_or("daily boost capability")?;
    if matches!(case, Case::Client) {
        return client_e2e::exercise(h, owner, admitted).await;
    }
    let kind = wire::COMMAND_TYPE_DAILY_BOOST_QUERY;
    let (status, payload) = support::exchange(&owner, &mut admitted, 1, kind, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let first = owner
        .runtime
        .lock()
        .await
        .daily_boost()
        .cloned()
        .ok_or("first selection")?;
    assert_eq!(
        payload,
        wire::encode_view(&wire::DailyBoostView {
            reset_epoch: 0,
            creature_key: first.creature.clone(),
            boss_key: first.boss.clone(),
        })
        .map_err(debug)?
    );
    assert_eq!(first.reset_epoch, 0);

    match case {
        Case::Client => return Err("client peer handled above".into()),
        Case::NoPools => {
            owner.active_generation = None;
            assert_eq!(owner.daily_boost_pools(), (vec![], vec![]));
            let (status, payload) = support::exchange(&owner, &mut admitted, 2, kind, &[]).await?;
            assert_eq!((status, payload), (CommandStatus::Rejected, Vec::new()));
            assert!(
                login_info(&owner, admitted)
                    .await?
                    .ok_or("World census")?
                    .boost
                    .is_none()
            );
        }
        Case::ResetReadFailure => {
            activate_next_epoch(h, admitted).await?;
            owner.reset_epoch = 1;
            // The disposable database's boost relation is unavailable to every holder role.
            sqlx::query("ALTER TABLE game_world_daily_boosts RENAME TO w13_unavailable_boosts")
                .execute(&h.pool)
                .await?;
            assert_query_closes_without_result(&owner, admitted).await?;
            assert_eq!(login_info(&owner, admitted).await?, None);
            let epochs: Vec<String> = sqlx::query_scalar(
                "SELECT reset_epoch::text FROM w13_unavailable_boosts ORDER BY reset_epoch",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(epochs, ["0"]);
        }
        Case::ReplacedConnection => {
            reconnect(h, &owner, admitted, &first).await?;
        }
    }
    Ok(())
}

async fn activate_next_epoch(h: &Harness, admitted: AdmittedSession) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let world = admitted.world_id.as_bytes().as_slice();
    let inserted = sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,
         server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
         SELECT world_id,1,target_digest,map_revision,server_digest,client_digest,frame_digest,
         calendar,calendar_revision,clock_timestamp(),reset_month FROM game_world_reset_epochs
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0",
    )
    .bind(world)
    .execute(&mut *tx)
    .await?;
    assert_eq!(inserted.rows_affected(), 1);
    let changed = sqlx::query(
        "UPDATE game_world_reset_active SET reset_epoch=1
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0",
    )
    .bind(world)
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn login_info(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<Option<wire::login::WorldInfo>> {
    let world = *admitted.world_id.as_bytes();
    let (mut server, mut client) = tokio::io::duplex(8192);
    assert!(
        crate::gameplay_transport::world_login_info::route(
            &mut server,
            &wire::login::encode_request(world),
            owner,
        )
        .await
    );
    drop(server);
    let frame = read_frame(&mut client).await?;
    let reply = wire::login::decode_reply(&frame).ok_or("login info reply")?;
    assert_eq!(reply.world_id, world);
    Ok(reply.info)
}

async fn assert_query_closes_without_result(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(8192);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: 2,
                command_type: wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
                payload: &[],
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &command).await?;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                        return Err(
                            format!("unavailable query published a result: {reply:?}").into()
                        );
                    }
                }
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        client.shutdown().await?;
        TestResult::Ok(())
    };
    let (_, result) = super::fixture::join_two(serving, driving).await;
    result
}

async fn reconnect(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    first: &crate::content::daily_boost::DailyBoostSelection,
) -> TestResult {
    use crate::gameplay_transport::daily_boost::{DailyBoostReply, PRE_DAILY_BOOST_REPLY};
    use crate::gameplay_transport::logout::RetryBarrier;

    assert!(owner.remember_activity_connection(admitted));
    let barrier = RetryBarrier::default();
    let old_query = PRE_DAILY_BOOST_REPLY.scope(
        barrier.clone(),
        owner.daily_boost_wire(admitted, 2, wire::COMMAND_TYPE_DAILY_BOOST_QUERY, &[]),
    );
    tokio::pin!(old_query);
    tokio::select! {
        result = &mut old_query => return Err(format!("old query finished before reset: {result:?}").into()),
        () = barrier.0.notified() => {}
    }
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded,
    );
    activate_next_epoch(h, admitted).await?;
    let mut new_owner = owner.clone();
    new_owner.reset_epoch = 1;
    let token = RecoverySource::token(90)?;
    let mut reconnected = resume_same_session(
        &new_owner,
        admitted.game_session_id,
        &token,
        90,
        &[wire::CAPABILITY_DAILY_BOOST_V1],
    )
    .await?;
    assert_eq!(reconnected.game_session_id, admitted.game_session_id);
    assert_eq!(reconnected.runtime_actor, admitted.runtime_actor);
    assert_eq!(
        reconnected.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    assert!(new_owner.remember_activity_connection(reconnected));
    barrier.1.notify_one();
    let stale = old_query.await;
    assert!(matches!(stale, DailyBoostReply::Rejected), "{stale:?}");

    let next_id = reconnected.continuity.next_command_id;
    let (status, payload) = support::exchange(
        &new_owner,
        &mut reconnected,
        next_id,
        wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
        &[],
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let durable: (String, String) = sqlx::query_as(
        "SELECT creature_key,boss_key FROM game_world_daily_boosts WHERE reset_epoch=1",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_ne!(durable.0, first.creature);
    assert_ne!(durable.1, first.boss);
    assert_eq!(
        payload,
        wire::encode_view(&wire::DailyBoostView {
            reset_epoch: 1,
            creature_key: durable.0,
            boss_key: durable.1,
        })
        .map_err(debug)?
    );
    Ok(())
}

#[test]
fn f_w13_home_respawn_halves_only_the_selected_creatures_delay() -> TestResult {
    scenario_thread::run(
        "f_w13_home_respawn_halves_only_the_selected_creatures_delay",
        || {
            const DELAY: u64 = 60_000_000;
            const DEATH_OBSERVED_AT: u64 = 1_000;
            const RAT: &str = "oteryn:creature.rat";
            const WOLF: &str = "oteryn:creature.wolf";
            const BOSS: &str = "oteryn:creature.boss";
            for (selected, expected) in [
                (false, [DELAY, DELAY, DELAY]),
                (true, [DELAY / 2, DELAY, DELAY]),
            ] {
                let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    world,
                    crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    8,
                    ChannelContentPin::test(world),
                )
                .map_err(debug)?;
                runtime
                    .realize_activation_spawns(vec![
                        (vec![(2, 0, 7)], 60_000, 5_000, RAT.into(), 20),
                        (vec![(3, 0, 7)], 60_000, 5_000, WOLF.into(), 20),
                        (vec![(4, 0, 7)], 60_000, 5_000, BOSS.into(), 20),
                    ])
                    .map_err(debug)?;
                if selected {
                    // https://tibia.fandom.com/wiki/Boosted_Creature?oldid=927512
                    // Double respawn rate halves the authored delay for the creature slot.
                    for _ in 0..2 {
                        runtime
                            .install_daily_boost(crate::content::daily_boost::DailyBoostSelection {
                                reset_epoch: 0,
                                creature: RAT.into(),
                                boss: BOSS.into(),
                            })
                            .map_err(debug)?;
                    }
                }
                let homes = runtime.spawn_point_creatures();
                assert_eq!(homes.len(), 3);
                for &(_, _, actor) in &homes {
                    assert!(runtime.kill_creature_for_test(actor.ok_or("live home spawn")?));
                }
                runtime
                    .drive_spawn_respawns(DEATH_OBSERVED_AT, |_, _| false)
                    .map_err(debug)?;
                for ((point, _, _), delay) in homes.into_iter().zip(expected) {
                    assert_eq!(
                        runtime
                            .pending_respawn(point)
                            .map(|pending| pending.due_micros),
                        Some(DEATH_OBSERVED_AT + delay),
                        "selection installed={selected}, point={point:?}",
                    );
                }
            }
            Ok(())
        },
    )
}
