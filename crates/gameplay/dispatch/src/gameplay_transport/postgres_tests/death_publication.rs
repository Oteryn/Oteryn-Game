//! P12c.client: the live connection sees the lethal vitals before its temple respawn.
use super::full_world_support::{TestResult, world_scenario};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::connection::{AdmittedSession, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::actor_spell::{
    CAPABILITY_DEATH_OCCURRENCE_V1, STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals_delta,
};
use oteryn_protocol_oteryn::death_protection::{
    COMMAND_TYPE_DEATH_PROTECTION_QUERY, COMMAND_TYPE_DEATH_REPORT_QUERY, DeathProtectionReply,
    DeathReportReply,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::time::Instant;

#[path = "client_e2e/c20a.rs"]
mod c20a;
#[path = "client_e2e/c20c.rs"]
mod c20c;
#[path = "client_e2e/c20d.rs"]
mod c20d;

#[derive(Clone, Copy)]
enum ClientDeathCase {
    Experience,
    Blessings,
    Temple,
}

type DeathClient = oteryn_session::Session<tokio::io::DuplexStream>;
const DEATH_OBSERVATION: Duration = Duration::from_secs(20);

async fn play_client_death<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    drive: impl AsyncFnOnce(DeathClient) -> TestResult<T>,
) -> TestResult<T> {
    tokio::select! {
        result = Box::pin(super::client_e2e_runtime::play_selected(owner, admitted, drive)) => result,
        result = super::item_craft_fixtures::maintain_ready(owner) => {
            result?;
            Err("death fixture readiness driver ended".into())
        }
    }
}

async fn wait_for_client_state(
    client: &mut DeathClient,
    deadline: Instant,
    state: &str,
    ready: impl Fn(&DeathClient) -> bool,
) -> TestResult {
    tokio::time::timeout_at(deadline, async {
        while !ready(client) {
            client.service_liveness(Duration::from_millis(20)).await?;
        }
        Ok(())
    })
    .await
    .map_err(|_| format!("timed out waiting for {state}"))?
}

fn client_case(case: ClientDeathCase, unbound: bool, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("client-death", move || {
        scenario_with_client(true, unbound, Some(case))?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

#[test]
fn lethal_vitals_reach_the_session_before_temple_respawn() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("death-publication", || {
        scenario(false, false)
    })
}

#[test]
fn committed_death_occurrence_reaches_the_client() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("death-occurrence", || {
        scenario(true, false)
    })
}

#[test]
fn negotiated_unbound_death_reaches_the_client_without_a_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("unbound-death", || scenario(true, true))
}

#[test]
fn tibiadrome_defeat_at_the_deadline_reaches_the_client() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::reaudit_arena_lifecycle_fixtures::{Physical, physical_context};
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "drome-deadline-death",
        256 << 20,
        || physical_context(0, true, false, Physical::DeathOccurrenceAtDeadline),
    )
}

#[test]
fn tibiadrome_defeat_occurrence_reaches_the_client() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::reaudit_arena_lifecycle_fixtures::{Physical, physical_context};
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "drome-death-occurrence",
        256 << 20,
        || physical_context(0, true, false, Physical::DeathOccurrence),
    )
}

// Captured from the staging transport's lethal ActorVitals delta.
const LEGACY_LETHAL_PAYLOAD: &[u8] = &[0x10, 0xb9, 0x01, 0x18, 0x5a, 0x20, 0x5a, 0x28, 0x64];

fn scenario(with_occurrence: bool, unbound: bool) -> TestResult {
    scenario_with_client(with_occurrence, unbound, None)
}

fn scenario_with_client(
    with_occurrence: bool,
    unbound: bool,
    case: Option<ClientDeathCase>,
) -> TestResult {
    world_scenario!(
        "death_publication",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let mut supported = if matches!(case, Some(ClientDeathCase::Temple)) {
                // The idle visibility refresh publishes the actor's move to the temple.
                vec![CAPABILITY_WORLD_SPATIAL_ENTITIES]
            } else {
                vec![199, 382, 503, 584]
            };
            if with_occurrence {
                supported.push(CAPABILITY_DEATH_OCCURRENCE_V1);
            }
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
                    .ok_or("capability selection")?;
            assert_eq!(
                admitted.continuity.selected_capabilities.as_slice(),
                supported
            );
            let pool = &h.pool;
            let death_cell = step_west(&mut owner, actor, session).await?;
            let temple = owner.home_temple(session).await.ok_or("home temple")?;
            assert_ne!(death_cell, temple);
            if let Some(case) = case {
                if matches!(
                    case,
                    ClientDeathCase::Experience | ClientDeathCase::Blessings
                ) {
                    seed_client_death_build(&h, &owner, session).await?;
                }
                let result = match case {
                    ClientDeathCase::Experience => c20a::exercise(pool, &owner, admitted).await,
                    ClientDeathCase::Blessings => {
                        c20c::seed_blessing(pool, fence.character_id.as_bytes()).await?;
                        c20c::exercise(pool, &owner, admitted).await
                    }
                    ClientDeathCase::Temple => {
                        c20d::exercise(pool, &owner, admitted, temple, unbound).await
                    }
                };
                drop(owner);
                drop(authority);
                drop(seal);
                drop(request);
                h.cleanup().await?;
                return result;
            }
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
            };
            let observing_owner = &owner;
            let observing = async move {
                loop {
                    let frame = read_frame(&mut client).await?;
                    if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                        == MessageType::SnapshotCommit
                    {
                        break;
                    }
                }
                if unbound {
                    // Exercise a live transport whose progression binding has been lost.
                    assert!(
                        observing_owner
                            .states
                            .progression_sessions
                            .lock()
                            .map_err(debug)?
                            .remove(&session)
                            .is_some()
                    );
                }
                {
                    let runtime = observing_owner.runtime.lock().await;
                    let mut states = observing_owner.states.spell_states.lock().await;
                    let hit = states
                        .apply_creature_damage_native(
                            &runtime,
                            actor,
                            session,
                            100_000,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                observing_owner.owner_now().get(),
                            ),
                        )
                        .ok_or("lethal hit")?;
                    assert_eq!(hit.damage.health_after, 0);
                    assert!(states.player_death(&runtime, actor, session).is_some());
                }
                let mut death_revision = None;
                let mut event_id: Option<[u8; 16]> = None;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() != MessageType::StateDelta {
                        continue;
                    }
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id != STATE_DOMAIN_ACTOR_VITALS {
                        continue;
                    }
                    assert_eq!(
                        envelope.connection_generation(),
                        admitted.continuity.connection_generation
                    );
                    let vitals =
                        decode_actor_vitals_delta(delta.payload, with_occurrence).map_err(debug)?;
                    assert!(vitals.max_health > 0);
                    if let Some(revision) = death_revision {
                        assert_eq!(delta.base_revision, revision);
                        assert_eq!(vitals.health, vitals.max_health);
                        assert_eq!(vitals.death_occurrence_id, None);
                        if let Some(occurrence) = event_id {
                            // The settlement committed the occurrence the delta announced.
                            let stored: Vec<u8> = sqlx::query_scalar(
                                "SELECT uuid_send(death_occurrence_id) FROM game_character_death_receipts WHERE character_id = encode($1, 'hex')::uuid",
                            )
                            .bind(fence.character_id.as_bytes().as_slice())
                            .fetch_one(pool)
                            .await?;
                            assert_eq!(occurrence.as_slice(), stored);
                            check_receipt_queries(&mut client, admitted, occurrence).await?;
                        }
                        assert_eq!(position(observing_owner, actor).await?, temple);
                        return Ok(());
                    }
                    assert_eq!(vitals.health, 0, "the first vitals delta must show death");
                    assert_eq!(position(observing_owner, actor).await?, death_cell);
                    if unbound {
                        assert_eq!(vitals.death_occurrence_id, None);
                        let count: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM game_character_death_receipts WHERE character_id = encode($1, 'hex')::uuid",
                        )
                        .bind(fence.character_id.as_bytes().as_slice())
                        .fetch_one(pool)
                        .await?;
                        assert_eq!(count, 0);
                        eprintln!("UNBOUND_LETHAL_VITALS_EXECUTED");
                        return Ok(());
                    }
                    if with_occurrence {
                        let occurrence = vitals
                            .death_occurrence_id
                            .ok_or("negotiated death occurrence")?;
                        event_id = Some(occurrence);
                    } else {
                        assert_eq!(vitals.death_occurrence_id, None);
                        assert_eq!(delta.payload, LEGACY_LETHAL_PAYLOAD);
                    }
                    eprintln!("DEATH_PUBLICATION_EXECUTED with_occurrence={with_occurrence}");
                    death_revision = Some(delta.new_revision);
                }
            };
            let budget = if unbound {
                Duration::from_secs(5)
            } else {
                Duration::from_secs(30)
            };
            let observed = match tokio::time::timeout(budget, async {
                tokio::join!(biased; observing, serving)
            })
            .await
            {
                Ok((observed, ())) => observed,
                Err(_) => Err("timed out waiting for lethal vitals".into()),
            };
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await?;
            observed
        }
    )
}

async fn check_receipt_queries(
    client: &mut tokio::io::DuplexStream,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    occurrence: [u8; 16],
) -> TestResult {
    use super::full_world_support::debug;

    let first_id = admitted.continuity.next_command_id;
    for (command_id, command_type) in [
        (first_id, COMMAND_TYPE_DEATH_PROTECTION_QUERY),
        (first_id + 1, COMMAND_TYPE_DEATH_REPORT_QUERY),
    ] {
        let request = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type,
                payload: &[],
            },
        )
        .map_err(debug)?;
        write_frame(client, &request).await?;
        loop {
            let wire = read_frame(client).await?;
            let envelope = decode_wire_envelope(&wire).map_err(debug)?;
            if envelope.message_type() != MessageType::CommandResult {
                continue;
            }
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command_id);
            assert_eq!(reply.status, CommandStatus::Accepted);
            let protection = if command_type == COMMAND_TYPE_DEATH_PROTECTION_QUERY {
                DeathProtectionReply::decode(reply.payload).and_then(|reply| reply.0)
            } else {
                DeathReportReply::decode(reply.payload)
                    .and_then(|reply| reply.0)
                    .map(|report| report.protection)
            }
            .ok_or("committed death receipt from routed query")?;
            assert_eq!(protection.occurrence, occurrence);
            break;
        }
    }
    eprintln!("DEATH_OCCURRENCE_RECEIPT_QUERIES_EXECUTED 664 6331");
    Ok(())
}

async fn seed_client_death_build(
    h: &super::fixture::Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    use super::death_ml_loss_composed_fixtures::current_fence;
    use super::fixture::{debug, id};
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceRewardOccurrence,
    };
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("death progression formula")?;
    let before = DurableBuildState::default();
    let after = convert_vocation(formula, &before, "druid").map_err(debug)?;
    h.root
        .commit_character_build(
            owner.character,
            owner.holder,
            current_fence(owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let progression = owner
        .progression_binding(session)
        .ok_or("death progression binding")?;
    let award = progression
        .policy
        .thresholds
        .iter()
        .find(|entry| entry.level == 30)
        .ok_or("level 30 experience")?
        .minimum_experience;
    h.root
        .commit_character_experience(
            owner.character,
            owner.holder,
            current_fence(owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: award,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.policy.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    Ok(())
}
