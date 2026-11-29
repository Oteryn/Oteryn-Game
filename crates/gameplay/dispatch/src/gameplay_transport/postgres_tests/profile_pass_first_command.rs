//! The first command uses the real serving loop while the native profile owner holds SQL.
use super::{item_look_fixtures::read_frame, *};
use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, MessageType, attack, logout};
use tokio::io::AsyncWriteExt;
use tokio::time::Instant;

#[test]
fn fight_mode_intent_survives_long_profile_pass() -> TestResult {
    first_command(false, false)
}

#[test]
fn fight_mode_intent_refused_after_budget() -> TestResult {
    first_command(false, true)
}

#[test]
fn first_logout_not_exhausted_by_profile_pass() -> TestResult {
    first_command(true, false)
}

#[test]
fn first_logout_refused_after_budget_is_busy() -> TestResult {
    first_command(true, true)
}

fn first_command(logout: bool, exhaust: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        first_command_pg(admin, logout, exhaust).await
    })
}

async fn first_command_pg(admin: String, logout: bool, exhaust: bool) -> TestResult {
    let h =
        Harness::create_with_admission_seed(admin, "profile_first_command", true, false).await?;
    let world = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller
        .active()
        .ok_or("active native profile generation")?;
    let native = active.native_gameplay().ok_or("native profile content")?;
    let room = pin.qualified_room().clone();
    let (channel_pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?,
    );
    let fence = admitted.item_fence.ok_or("admitted item fence")?;
    let current = admitted.game_session_id;
    let actor = deps.actor;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                current,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    track(&owner, &deps)?;
    let capabilities = [
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        attack::CAPABILITY_ATTACK_V1,
        logout::CAPABILITY_LOGOUT_V1,
        oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("first-command capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    let modes = attack::FightModes {
        secure: false,
        ..attack::FightModes::DEFAULT
    };
    let (kind, payload) = if logout {
        (
            logout::COMMAND_TYPE_LOGOUT_INTENT,
            logout::encode_logout_intent(),
        )
    } else {
        (
            attack::COMMAND_TYPE_FIGHT_MODES_INTENT,
            attack::encode_fight_modes_intent(&modes),
        )
    };
    let (server, client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let mut server = server;
        serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await
    };
    let driving = async {
        let mut client = client;
        loop {
            let frame = read_frame(&mut client).await?;
            if oteryn_protocol_oteryn::decode_wire_envelope(&frame)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let exchange = async {
            let encoded = oteryn_protocol_oteryn::encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: kind,
                    payload: &payload,
                },
            )?;
            let started = Instant::now();
            client.write_u32(u32::try_from(encoded.len())?).await?;
            client.write_all(&encoded).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let env = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
                if env.message_type() == MessageType::CommandResult {
                    let result = oteryn_protocol_oteryn::decode_command_result(env.payload())?;
                    assert_eq!(result.command_id, 1);
                    return Ok::<_, Box<dyn std::error::Error>>((
                        started.elapsed(),
                        result.status,
                        result.payload.to_vec(),
                    ));
                }
            }
        };
        let (elapsed, status, body) = if exhaust {
            let held = h.root.try_issue_semantic_pass()?;
            let result = exchange.await?;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            result
        } else {
            // The real pass waits for its channel Ground lock. The blocker
            // outlives the foreground budget and does not lock session rows.
            let mut blocker = h.pool.begin().await?;
            let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || encode($2,'hex'), 33))")
                .bind(world.as_bytes().as_slice())
                .bind(admitted.channel_id.as_bytes().as_slice())
                .execute(&mut *blocker)
                .await?;
            let profile = async {
                let permit = owner.try_spell_lane_permit().await?;
                let names = owner
                    .read_native_health_names(&permit)
                    .await
                    .map_err(debug)?;
                let mut runtime = owner.runtime.lock().await;
                let names = owner
                    .seal_native_health_names(&runtime, names)
                    .map_err(debug)?;
                let mut states = owner.states.spell_states.lock().await;
                let mut attack = owner.states.attack.lock().await;
                let revisions = crate::ability::RevisionSet::new(
                    "rules-1",
                    "content-1",
                    "world-1",
                    "formula-1",
                    "sim-1",
                )
                .map_err(debug)?;
                let _ = owner
                    .drive_monster_profiles(
                        &mut runtime,
                        &mut states,
                        &mut attack,
                        &deps.room,
                        native,
                        &permit,
                        &revisions,
                        &[],
                        owner.owner_now().get(),
                        &names,
                    )
                    .await;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let foreground = async {
                while !sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype='advisory' AND NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
                )
                .bind(blocker_pid)
                .fetch_one(&h.pool)
                .await?
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let (result, released) = tokio::join!(exchange, async {
                    tokio::time::sleep(Duration::from_millis(1_300)).await;
                    blocker.rollback().await
                });
                released?;
                result
            };
            let (profile, result) = tokio::join!(profile, foreground);
            profile?;
            result?
        };
        eprintln!(
            "profile first command={kind} elapsed={elapsed:?} status={status:?} payload={body:?}"
        );
        assert_eq!(
            status,
            if exhaust {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            }
        );
        assert!(elapsed < COMMAND_HOLDER_WINDOW, "command took {elapsed:?}");
        if logout {
            assert_eq!(
                logout::decode_logout_result(&body).map_err(debug)?,
                if exhaust {
                    logout::LogoutResult::Busy
                } else {
                    logout::LogoutResult::Accepted
                }
            );
        } else {
            assert_eq!(
                attack::decode_attack_intent_result(&body).map_err(debug)?,
                if exhaust {
                    attack::AttackIntentDisposition::Rejected
                } else {
                    attack::AttackIntentDisposition::Ok
                }
            );
            assert_eq!(
                owner
                    .states
                    .attack
                    .lock()
                    .await
                    .expert_modes(actor, current)
                    .modes,
                if exhaust {
                    attack::FightModes::DEFAULT
                } else {
                    modes
                }
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(10), fixture::join_two(serving, driving)).await?;
    result?;
    if logout && !exhaust {
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
