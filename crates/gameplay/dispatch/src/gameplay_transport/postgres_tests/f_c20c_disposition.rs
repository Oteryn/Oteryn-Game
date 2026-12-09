use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, fence, id, pvp_source_death_fixture, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::CharacterId;
use crate::durability::character_death::PublicDeathCause;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::death_protection::{
    COMMAND_TYPE_DEATH_REPORT_QUERY, DeathReportReply, DeathType,
};

const REPORT_CAPABILITIES: &[u32] = &[199, 382, 503, 584];
const EMBRACE: &str = "oteryn:blessing.the_embrace_of_tibia";
const SHIELDING: &str = "oteryn:blessing.the_spiritual_shielding";
const TWIST: &str = "oteryn:blessing.twist_of_fate";
const REGULAR: &[&str] = &[EMBRACE, SHIELDING];
const ALL: &[&str] = &[EMBRACE, SHIELDING, TWIST];

// TibiaWiki, https://tibia.fandom.com/wiki/Twist_of_Fate
// Red-skull override: https://www.tibia.com/gameguides/?section=products&subtopic=manual
#[test]
fn pve_death_reports_regular_blessings_consumed_and_retains_twist() -> TestResult {
    verify("pve_twist", DeathType::Pve, false, ALL, &[TWIST], REGULAR)
}

#[test]
fn pvp_death_reports_twist_consumed_and_retains_regular_blessings() -> TestResult {
    verify("pvp_twist", DeathType::Pvp, false, ALL, REGULAR, &[TWIST])
}

#[test]
fn pvp_death_without_twist_reports_all_regular_blessings_consumed() -> TestResult {
    verify("pvp_no_twist", DeathType::Pvp, false, REGULAR, &[], REGULAR)
}

#[test]
fn red_skull_overrides_twist_and_consumes_regular_blessings() -> TestResult {
    verify("red_skull", DeathType::Pvp, true, ALL, &[TWIST], REGULAR)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attempt {
    Settle,
    StaleFence,
    InvalidBlessings,
    MismatchedBlessings,
    UnavailableWriter,
    Reconnect,
}

#[test]
fn stale_death_fence_leaves_blessings_and_report_unchanged() -> TestResult {
    refusal("stale_death_fence", Attempt::StaleFence)
}

#[test]
fn noncanonical_blessing_input_leaves_blessings_and_report_unchanged() -> TestResult {
    refusal("invalid_blessing_input", Attempt::InvalidBlessings)
}

#[test]
fn incorrect_held_blessings_leave_blessings_and_report_unchanged() -> TestResult {
    refusal("mismatched_blessings", Attempt::MismatchedBlessings)
}

#[test]
fn unavailable_blessing_writer_rolls_back_death_and_report() -> TestResult {
    refusal("unavailable_blessing_writer", Attempt::UnavailableWriter)
}

#[test]
fn reconnect_before_report_retains_one_twist_consumption_and_fences_old_generation() -> TestResult {
    verify_attempt(
        "reconnect_twist",
        DeathType::Pvp,
        false,
        ALL,
        REGULAR,
        &[TWIST],
        Attempt::Reconnect,
    )
}

fn refusal(name: &'static str, attempt: Attempt) -> TestResult {
    verify_attempt(name, DeathType::Pve, false, ALL, ALL, &[], attempt)
}

fn verify(
    name: &'static str,
    cause: DeathType,
    red_skull: bool,
    held: &'static [&'static str],
    retained: &'static [&'static str],
    consumed: &'static [&'static str],
) -> TestResult {
    verify_attempt(
        name,
        cause,
        red_skull,
        held,
        retained,
        consumed,
        Attempt::Settle,
    )
}

fn verify_attempt(
    name: &'static str,
    cause: DeathType,
    red_skull: bool,
    held: &'static [&'static str],
    retained: &'static [&'static str],
    consumed: &'static [&'static str],
    attempt: Attempt,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
            let result = check(&h, cause, red_skull, held, retained, consumed, attempt).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn check(
    h: &Harness,
    cause: DeathType,
    red_skull: bool,
    held: &[&str],
    retained: &[&str],
    consumed: &[&str],
    attempt: Attempt,
) -> TestResult {
    let recovery = if attempt == Attempt::Reconnect {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(recovery)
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
    let dependencies = Dependencies::new()?;
    dependencies
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(dependencies.actor)
        .map_err(debug)?;
    let mut owner = dependencies.owner(h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
        owner.required_capabilities =
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                fence(1)?.runtime_scope,
                1,
                "policy-1",
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
            )
            .map_err(debug)?;
    }
    dependencies.initialize(&owner).await;
    let mut request = death_request(90)?;
    if cause == DeathType::Pvp {
        pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
        request.public_cause = Some(PublicDeathCause::Player {
            character_id: id(60),
        });
        request.pvp_contributors = vec![PvpDeathContributor {
            character_id: CharacterId::from_bytes(id(60)).map_err(debug)?,
            kind: PvpContributorKind::Damage,
            unjustified: true,
        }];
    } else {
        request.public_cause = PublicDeathCause::creature("rat", "Rat");
        assert!(request.public_cause.is_some());
    }

    seed_blessings(h, held).await?;
    sqlx::query("INSERT INTO game_character_pvp_state(character_id, world_id, adventurer_forfeited, skull, skull_until)
                 VALUES(encode($1,'hex')::uuid, encode($2,'hex')::uuid, true, $3,
                 CASE WHEN $3 = 0 THEN NULL ELSE clock_timestamp() + interval '1 day' END)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(i16::from(red_skull))
        .execute(&h.pool).await?;
    if cause == DeathType::Pvp {
        pvp_source_death_fixture::seed_ledger(&h.pool, 41, 60, true, Some(1), "0 seconds").await?;
    }
    request.held_blessings = held.iter().map(ToString::to_string).collect();
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    let mut admitted = dependencies.admitted;
    admitted.item_fence = Some(current.item_fence());
    admitted.continuity.connection_generation = current.connection_generation.get();
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, REPORT_CAPABILITIES)
            .ok_or("death report capability")?;

    let before = death_state(h).await?;
    let mut supplied = current;
    match attempt {
        Attempt::StaleFence => supplied.character_lease_generation = 1,
        Attempt::InvalidBlessings => request.held_blessings.push(TWIST.into()),
        Attempt::MismatchedBlessings => {
            request.held_blessings.pop();
        }
        Attempt::UnavailableWriter => {
            // Remove the writer grant in this case's database after setting up read authority.
            sqlx::query("REVOKE DELETE ON game_character_blessings FROM oteryn_game_runtime")
                .execute(&h.pool)
                .await?;
        }
        Attempt::Settle | Attempt::Reconnect => {}
    }
    let replay = (attempt == Attempt::Reconnect).then(|| request.clone());
    let settled = owner
        .settle_source_player_death(supplied, request, None, None)
        .await;
    if attempt == Attempt::UnavailableWriter {
        sqlx::query("GRANT DELETE ON game_character_blessings TO oteryn_game_runtime")
            .execute(&h.pool)
            .await?;
        super::maintain_ready(&h.root).await?;
    }
    if !matches!(attempt, Attempt::Settle | Attempt::Reconnect) {
        assert!(
            matches!(
                (attempt, &settled),
                (
                    Attempt::StaleFence,
                    Err(CharacterProgressionError::AuthorityRejected)
                ) | (
                    Attempt::InvalidBlessings,
                    Err(CharacterProgressionError::InvalidInput)
                ) | (
                    Attempt::MismatchedBlessings,
                    Err(CharacterProgressionError::HeldBlessingsMismatch)
                ) | (
                    Attempt::UnavailableWriter,
                    Err(CharacterProgressionError::Unavailable(_))
                )
            ),
            "unexpected death settlement: {settled:?}"
        );
        assert_eq!(blessings(h).await?, held);
        assert_eq!(death_state(h).await?, before);
        assert_eq!(before.2, 0, "fixture starts without a prior death receipt");
        let (status, bytes) = exchange(
            &owner,
            &mut admitted,
            1,
            COMMAND_TYPE_DEATH_REPORT_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            DeathReportReply::decode(&bytes),
            Some(DeathReportReply(None))
        );
        return Ok(());
    }

    let death = settled?;
    let keys = blessings(h).await?;
    assert_eq!(keys, retained);
    assert_eq!(death.blessings_before, held);
    assert_eq!(death.blessings_after, keys);

    current.expected_character_revision = death.committed_character_revision;
    assert!(
        owner
            .root
            .consume_pending_respawn(
                owner.character,
                owner.holder,
                current,
                Some(death.occurrence)
            )
            .await
            .map_err(debug)?
            .is_some()
    );
    if let Some(replay) = replay {
        let committed = death_state(h).await?;
        assert_eq!(committed.2, 1);
        assert_eq!(committed.3, 0, "respawn settled before reconnect");
        let repeated = owner
            .settle_source_player_death(supplied, replay, None, None)
            .await?;
        assert_eq!(repeated.occurrence, death.occurrence);
        assert_eq!(
            repeated.committed_character_revision,
            death.committed_character_revision
        );
        assert_eq!(repeated.blessings_after, retained);

        // The first transport disconnects after settlement, before requesting the report.
        owner.states.command_ingress.admit(admitted.game_session_id);
        let (mut server, client) = tokio::io::duplex(1 << 20);
        drop(client);
        let disconnected = match serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await
        {
            ConnectionEnd::AdmittedThenDisconnected(session)
            | ConnectionEnd::AdmittedThenClosed(session, _) => session,
            end => return Err(format!("unexpected first transport end: {end:?}").into()),
        };
        assert_eq!(
            owner
                .lose_control_for_cause(disconnected, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(7)?;
        admitted = resume_same_session(
            &owner,
            disconnected.game_session_id,
            &token,
            10,
            REPORT_CAPABILITIES,
        )
        .await?;
        assert_eq!(admitted.game_session_id, disconnected.game_session_id);
        assert_eq!(
            admitted.continuity.connection_generation,
            disconnected.continuity.connection_generation + 1
        );
        assert!(
            owner
                .death_protection_page(disconnected, true)
                .await
                .is_none()
        );

        let mut second_death = death_request(91)?;
        second_death.held_blessings = retained.iter().map(ToString::to_string).collect();
        assert!(matches!(
            owner
                .settle_source_player_death(current, second_death, None, None)
                .await,
            Err(CharacterProgressionError::AuthorityRejected)
        ));
        assert_eq!(blessings(h).await?, retained);
        assert_eq!(death_state(h).await?, committed);
    }
    let command = admitted.continuity.next_command_id;
    let (status, bytes) = exchange(
        &owner,
        &mut admitted,
        command,
        COMMAND_TYPE_DEATH_REPORT_QUERY,
        &[],
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let report = DeathReportReply::decode(&bytes)
        .and_then(|reply| reply.0)
        .ok_or("death report")?;
    if attempt == Attempt::Reconnect {
        assert_eq!(
            exchange(
                &owner,
                &mut admitted,
                command,
                COMMAND_TYPE_DEATH_REPORT_QUERY,
                &[]
            )
            .await?,
            (CommandStatus::DuplicateReplay, bytes)
        );
        assert_eq!(receipt_count(h).await?, 1);
        assert_eq!(blessings(h).await?, retained);
    }
    assert_eq!(report.death_type, cause);
    assert_eq!(report.protection.occurrence, *death.occurrence.as_bytes());
    assert_eq!(report.protection.consumed, consumed);
    assert_eq!(
        report.protection.consumed,
        held.iter()
            .filter(|key| !keys.iter().any(|retained| retained == **key))
            .copied()
            .collect::<Vec<_>>()
    );
    Ok(())
}

async fn seed_blessings(h: &Harness, keys: &[&str]) -> TestResult {
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_blessings(character_id, blessing_key, provenance)
         SELECT encode($1,'hex')::uuid, key, 'fixture' FROM unnest($2::text[]) AS key",
    )
    .bind(id(41).as_slice())
    .bind(keys)
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;
    Ok(())
}

async fn blessings(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT blessing_key FROM game_character_blessings
         WHERE character_id = encode($1,'hex')::uuid ORDER BY blessing_key COLLATE \"C\"",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

async fn death_state(h: &Harness) -> TestResult<(String, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT p.character_revision::text, p.total_experience,
           (SELECT count(*) FROM game_character_death_receipts d WHERE d.character_id = p.character_id),
           (SELECT count(*) FROM game_character_pending_respawns r WHERE r.character_id = p.character_id)
         FROM game_character_progression_state p WHERE p.character_id = encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_death_receipts WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn connected_pve_death_reports_consumption_after_lethal_vitals_and_respawn() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("connected_pve_blessings", connected_pve)
}

fn connected_pve() -> TestResult {
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::actor_spell::{
        CAPABILITY_DEATH_OCCURRENCE_V1, STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals_delta,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };

    super::full_world_support::world_scenario!(
        "connected_pve_blessings",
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
            seed_blessings(&h, ALL).await?;
            step_west(&mut owner, actor, session).await?;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[199, 382, 503, 584, CAPABILITY_DEATH_OCCURRENCE_V1],
            )
            .ok_or("connected death capabilities")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_DEATH_OCCURRENCE_V1)
            );

            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
            };
            let observing = async {
                loop {
                    let wire = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&wire).map_err(debug)?;
                    if envelope.message_type() == MessageType::SnapshotCommit {
                        break;
                    }
                }
                {
                    let runtime = owner.runtime.lock().await;
                    let hit = owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .apply_resolved_creature_bite(
                            &runtime,
                            actor,
                            session,
                            100_000,
                            crate::player_lethal::PlayerHitKind::Physical,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                owner.owner_now().get(),
                            ),
                            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
                            PublicDeathCause::creature("rat", "Rat"),
                        )
                        .ok_or("resolved lethal creature hit")?;
                    assert_eq!(hit.damage.health_after, 0);
                }
                let mut occurrence = None;
                let occurrence = loop {
                    let wire = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&wire).map_err(debug)?;
                    if envelope.message_type() != MessageType::StateDelta {
                        continue;
                    }
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id != STATE_DOMAIN_ACTOR_VITALS {
                        continue;
                    }
                    let vitals = decode_actor_vitals_delta(delta.payload, true).map_err(debug)?;
                    if let Some(death) = occurrence {
                        assert_eq!(vitals.health, vitals.max_health);
                        assert!(vitals.health > 0);
                        assert_eq!(vitals.death_occurrence_id, None);
                        break death;
                    }
                    assert_eq!(vitals.health, 0);
                    occurrence = Some(vitals.death_occurrence_id.ok_or("lethal occurrence")?);
                };

                let command_id = admitted.continuity.next_command_id;
                let wire = encode_client_command(
                    admitted.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type: COMMAND_TYPE_DEATH_REPORT_QUERY,
                        payload: &[],
                    },
                )
                .map_err(debug)?;
                write_frame(&mut client, &wire).await?;
                loop {
                    let wire = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&wire).map_err(debug)?;
                    if envelope.message_type() != MessageType::CommandResult {
                        continue;
                    }
                    let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(reply.command_id, command_id);
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    let report = DeathReportReply::decode(reply.payload)
                        .and_then(|reply| reply.0)
                        .ok_or("connected PvE report")?;
                    assert_eq!(report.death_type, DeathType::Pve);
                    assert_eq!(report.protection.occurrence, occurrence);
                    assert_eq!(report.protection.consumed, REGULAR);
                    break;
                }
                assert_eq!(blessings(&h).await?, [TWIST]);
                assert_eq!(receipt_count(&h).await?, 1);
                drop(client);
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let ((), observed) = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(serving, observing)
            })
            .await?;
            observed?;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED connected_pve_death_reports_consumption_after_lethal_vitals_and_respawn"
            );
            Ok(())
        }
    )
}
