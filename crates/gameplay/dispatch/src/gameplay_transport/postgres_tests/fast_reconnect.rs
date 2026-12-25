#[path = "fast_reconnect/transport_loss.rs"]
mod transport_loss;

use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread::{self, pin_future};
use super::{Dependencies, TestResult};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, GameSessionId, GameSessionState, WorldId,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
    FreshAdmissionAuthority, admit_frame,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_protocol_oteryn::recovery::{
    ClientResumeValue, decode_resume_prepared, encode_client_resume,
};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, MessageType, decode_wire_envelope, encode_client_bootstrap,
};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const FRESH_TRANSPORT: u8 = 91;

/// Admission whose optional proof is not cut off after 200 ms on a slow host.
async fn patient_proof<F: Future>(admission: F) -> F::Output {
    crate::gameplay_transport::connection::PATIENT_RECONNECT_PROOF
        .scope((), admission)
        .await
}

struct Identifiers(u8);

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Issue,
    Unauthenticated,
    Healthy,
    GraceExpired,
    PreparedStale,
    Reconnect,
    OfflineExecutorBoundary,
    Replay,
    Expiry,
    ExpiryDuringRefresh,
    ProofLookupUnavailable,
    OtherWorld,
    OtherChannel,
    RecoveryDenied,
    KeyRotated,
    KeyRotatedWhileDeciding,
    CatalogRotated,
    RotationWaitsForCommit,
    PreparedShutdown,
    PreparedExpiry,
    OptionalIssuance,
    CommitRetry,
    Competing,
    ActiveCompeting,
    Capability,
    Rotate,
    Logout,
    Kick,
    Death,
    Shutdown,
    TransportLoss(transport_loss::Failure),
    PrepareOverlap(transport_loss::Overlap),
}

#[test]
fn fresh_acceptance_issues_fast_reconnect_material_postgres() -> TestResult {
    scenario(Case::Issue)
}

#[test]
fn fast_reconnect_invalid_signature_is_independent_of_session_state_postgres() -> TestResult {
    scenario(Case::Unauthenticated)
}

#[test]
fn fast_reconnect_authenticated_healthy_incumbent_reports_conflict_postgres() -> TestResult {
    scenario(Case::Healthy)
}

#[test]
fn fast_reconnect_authenticated_elapsed_grace_reports_expiry_postgres() -> TestResult {
    scenario(Case::GraceExpired)
}

#[test]
fn fast_reconnect_authenticated_superseded_prepare_reports_stale_postgres() -> TestResult {
    scenario(Case::PreparedStale)
}

#[test]
fn fast_reconnect_commits_prepared_successor_postgres() -> TestResult {
    scenario(Case::Reconnect)
}

#[test]
fn fast_reconnect_refuses_predecessor_replay_without_changing_fence_postgres() -> TestResult {
    scenario(Case::Replay)
}

#[test]
fn fast_reconnect_refuses_expired_proof_without_changing_fence_postgres() -> TestResult {
    scenario(Case::Expiry)
}

#[test]
fn fast_reconnect_reports_proof_expired_during_evidence_refresh_postgres() -> TestResult {
    scenario(Case::ExpiryDuringRefresh)
}

#[test]
fn fast_reconnect_reports_unavailable_proof_lookup_on_wire_postgres() -> TestResult {
    scenario(Case::ProofLookupUnavailable)
}

#[test]
fn fast_reconnect_refuses_other_world_without_changing_fence_postgres() -> TestResult {
    scenario(Case::OtherWorld)
}

#[test]
fn fast_reconnect_checks_recovery_scope_denial_postgres() -> TestResult {
    scenario(Case::RecoveryDenied)
}

#[test]
fn fast_reconnect_refuses_same_world_other_channel_postgres() -> TestResult {
    scenario(Case::OtherChannel)
}

#[test]
fn fast_reconnect_key_rotation_between_prepare_and_commit_postgres() -> TestResult {
    scenario(Case::KeyRotated)
}

#[test]
fn fast_reconnect_key_rotation_inside_commit_fences_controller_postgres() -> TestResult {
    scenario(Case::KeyRotatedWhileDeciding)
}

#[test]
fn fast_reconnect_catalog_rotation_before_commit_refuses_old_key_postgres() -> TestResult {
    scenario(Case::CatalogRotated)
}

#[test]
fn fast_reconnect_catalog_rotation_waits_for_commit_postgres() -> TestResult {
    scenario(Case::RotationWaitsForCommit)
}

#[test]
fn fast_reconnect_shutdown_drains_while_candidate_waits_postgres() -> TestResult {
    scenario(Case::PreparedShutdown)
}

#[test]
fn fast_reconnect_reports_prepared_expiry_on_wire_postgres() -> TestResult {
    scenario(Case::PreparedExpiry)
}

#[test]
fn fresh_admission_omits_unavailable_reconnect_proof_postgres() -> TestResult {
    scenario(Case::OptionalIssuance)
}

#[test]
fn fast_reconnect_replays_exact_commit_echo_then_serves_input_postgres() -> TestResult {
    scenario(Case::CommitRetry)
}

#[test]
fn fast_reconnect_rejects_inactive_successor_on_competing_stream_postgres() -> TestResult {
    scenario(Case::Competing)
}

#[test]
fn fast_and_platform_resume_report_distinct_capability_refusals_postgres() -> TestResult {
    scenario(Case::Capability)
}

#[test]
fn fast_reconnect_active_proof_contender_preserves_winning_fence_postgres() -> TestResult {
    scenario(Case::ActiveCompeting)
}

#[test]
fn fast_reconnect_rotates_again_after_a_second_loss_postgres() -> TestResult {
    scenario(Case::Rotate)
}

#[test]
fn fast_reconnect_logout_keeps_expiry_and_fences_terminal_session_postgres() -> TestResult {
    scenario(Case::Logout)
}

#[test]
fn fast_reconnect_kick_keeps_expiry_and_fences_terminal_session_postgres() -> TestResult {
    scenario(Case::Kick)
}

#[test]
fn fast_reconnect_death_keeps_current_proof_expiry_postgres() -> TestResult {
    scenario(Case::Death)
}

#[test]
fn fast_reconnect_shutdown_keeps_expiry_and_refuses_input_postgres() -> TestResult {
    scenario(Case::Shutdown)
}

struct SigningFixture(std::path::PathBuf);

impl Drop for SigningFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        if let Some(directory) = self.0.parent() {
            let _ = std::fs::remove_dir(directory);
        }
    }
}

impl SigningFixture {
    fn new() -> TestResult<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "oteryn-reconnect-test-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir(&directory)?;
        let fixture = Self(directory.join("signing-key"));
        std::fs::write(&fixture.0, [79; 32])?;
        Ok(fixture)
    }
}

fn rotate_fixture_key(path: &std::path::Path) -> std::io::Result<()> {
    let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let lock = std::fs::File::open(directory)?;
    lock.lock()?;
    std::fs::write(path, [80; 32])
}

#[test]
fn offline_boundary_preserves_fresh_admission_and_reconnect() -> TestResult {
    scenario(Case::OfflineExecutorBoundary)
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let stack_bytes = if matches!(case, Case::Death | Case::CommitRetry) {
        scenario_thread::LARGE_STACK_BYTES
    } else {
        scenario_thread::DEFAULT_STACK_BYTES
    };
    let attempt = async move |admin, missing_initial_proof: &Cell<bool>| {
        let harness = Harness::create_with_admission_seed(
            admin,
            "spine_reconnect_issue",
            case != Case::Death,
            false,
        )
        .await?;
        let result: TestResult = async {
            let mut operator = if case == Case::OfflineExecutorBoundary {
                let mut tx = harness.pool.begin().await?;
                sqlx::query("SET LOCAL ROLE oteryn_game_offline_admin")
                    .execute(&mut *tx)
                    .await?;
                let can_execute: bool = sqlx::query_scalar(
                    "SELECT has_function_privilege(current_user, 'game_admin_offline_status(bytea)', 'EXECUTE')",
                )
                .fetch_one(&mut *tx)
                .await?;
                assert!(!can_execute, "offline operator can execute the World status writer");
                Some(tx)
            } else {
                None
            };
            let refresh_pause = (case == Case::ExpiryDuringRefresh).then(|| {
                std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()))
            });
            let evidence = RecoverySource::start_with_recovery_account_pause(
                &harness, None, refresh_pause.clone(),
            ).await?;
            let now = crate::gameplay_transport::unix_seconds().ok_or("admission clock")?;
            let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
            runtime.rows.retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
            harness.root.publish_runtime_readiness(&harness.node, &publication).await.map_err(debug)?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
            let hotkey = case == Case::PrepareOverlap(transport_loss::Overlap::Hotkey);
            let bundle = hotkey || matches!(case, Case::PrepareOverlap(
                transport_loss::Overlap::Preframed | transport_loss::Overlap::PreframedTimeout
            ));
            let (content, dependencies) = if bundle {
                use crate::map::boot::tests::{floor_bundle, floor_items, floor_pins};
                let world = WorldId::decode(&id(42)).map_err(debug)?;
                let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
                let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
                let (bytes, pins) = floor_bundle();
                let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items).map_err(debug)?;
                let cells = map.movement_cells(pin.qualified_room().movement_cells()).map_err(debug)?;
                let room = super::rust_lottery_fixtures::bundle_action_room(pin.qualified_room(), &map, world, &cells)?;
                let start = room.entry_start();
                let channel_pin = crate::foundation::ChannelContentPin::from_activation(
                    world, pin.activation_sequence(), pin.identity().server_artifact_digest(),
                    pin.identity().client_artifact_digest(), map.frame_binding_digest(world),
                    map.map_revision_digest(), (start.x, start.y, start.floor),
                );
                super::boss_activity_fixtures::issue_content_and_reset(&harness, &channel_pin).await?;
                let mut dependencies = Dependencies::with_content(
                    channel_pin, room, crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                dependencies.combat_room = Some(dependencies.room.clone());
                if hotkey {
                    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                        .bind(id(41).as_slice()).execute(&harness.pool).await?;
                    super::item_look_fixtures::seed_main_backpack(&harness, &[("oteryn:item.tibia.i3264", 1)]).await?;
                }
                (Some(controller), dependencies)
            } else {
                (None, Dependencies::new()?)
            };
            // Use the real death policy for this case. The shared synthetic progression
            // seed has a different policy revision.
            let death_content = (case == Case::Death).then(|| {
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    dependencies.admitted.world_id, "content-1",
                )
            }).transpose()?;
            let mut owner = dependencies.owner(&harness, &authority);
            owner.evidence = &evidence.evidence;
            owner.active_generation = content.as_ref().and_then(|controller| controller.active());
            let signing_file = SigningFixture::new()?;
            let key = crate::gameplay_transport::game_reconnect_key::GameReconnectKey::from_file(signing_file.0.clone())?;
            publish_signing_fingerprint(&harness.pool, key.key_id()).await?;
            std::sync::Arc::get_mut(&mut owner.states).ok_or("unique test Channel state")?
                .game_reconnect_key = Some(std::sync::Arc::new(key));
            if case == Case::OptionalIssuance {
                std::fs::remove_file(&signing_file.0)?;
            }
            let logout = oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1;
            let supported = match case {
                Case::Death | Case::CommitRetry => &[logout][..],
                Case::PrepareOverlap(transport_loss::Overlap::Hotkey) => &[4, 6, 12, 14, oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1],
                Case::PrepareOverlap(transport_loss::Overlap::Preframed | transport_loss::Overlap::PreframedTimeout) => &[6, oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1],
                _ => &[],
            };
            let grant = RecoverySource::fresh_token(FRESH_TRANSPORT)?;
            let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
                schema_revision: 1,
                character_id: CharacterId::decode(&id(41)).map_err(debug)?,
                admission_material: grant.as_bytes(),
                client_build_id: "fast-reconnect-pg",
                supported_capabilities: supported,
            }).map_err(debug)?;
            if let Case::TransportLoss(failure) = case {
                return transport_loss::reconnect_after_drop(&owner, &bootstrap, failure).await;
            }
            if let Case::PrepareOverlap(overlap) = case {
                return transport_loss::reconnect_overlap(&harness, &owner, &bootstrap, overlap).await;
            }
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let identifiers = Identifiers(FRESH_TRANSPORT);
            let admission = Box::pin(admit_frame(&mut server, &bootstrap, &owner, &identifiers));
            let mut admitted = if case == Case::Death {
                // Exercise the real proof writer without a cancelled title
                // refresh competing for the single holder at acceptance.
                crate::gameplay_transport::connection::OMIT_OPTIONAL_JOIN_ENRICHMENT
                    .scope((), patient_proof(admission))
                    .await
            } else if case == Case::OptionalIssuance {
                admission.await
            } else {
                patient_proof(admission).await
            }
            .map_err(debug)?;
            let bytes = read_frame(&mut client).await?;
            let acceptance = decode_wire_envelope(&bytes).map_err(debug)?;
            assert_eq!(acceptance.message_type(), MessageType::ServerAccepted);
            if case == Case::OptionalIssuance {
                assert!(acceptance.reconnect_material().map_err(debug)?.is_none());
                let current = super::FreshAdmissionStore::from_root(harness.root.clone())
                    .current_session(admitted.game_session_id).await?;
                assert_eq!(current.session_state(), GameSessionState::Active);
                assert_eq!(current.current_transport(), admitted.controller.map(|binding| binding.transport));
                return Ok(());
            }
            eprintln!("PG_EXECUTED spine_reconnect_issue");
            let material = acceptance.reconnect_material().map_err(debug)?.ok_or("ServerAccepted has no proof")?;
            let expiry = assert_stored_hash(&harness, admitted, material).await?;
            if case == Case::Issue {
                return Ok(());
            }
            if !matches!(case, Case::Logout | Case::Kick | Case::Death | Case::Unauthenticated | Case::Healthy) {
                record_loss(&owner, admitted).await;
            }
            match case {
                Case::Unauthenticated => {
                    let mut invalid = material.to_vec();
                    let last = invalid.last_mut().ok_or("fixture proof")?;
                    *last = if *last == b'A' { b'B' } else { b'A' };
                    expect_refusal_code(&owner, admitted, &invalid, 92, 1119).await?;
                    expect_refusal_code(&owner, AdmittedSession {
                        game_session_id: GameSessionId::decode(&id(97)).map_err(debug)?,
                        ..admitted
                    }, &invalid, 93, 1119).await?;
                    record_loss(&owner, admitted).await;
                    expect_refusal_code(&owner, admitted, &invalid, 94, 1119).await?;
                }
                Case::Healthy => {
                    expect_refusal_code(&owner, admitted, material, 92, 1121).await?;
                    assert!(owner.reconnect_controller_current(admitted).await);
                }
                Case::GraceExpired => {
                    sqlx::query("UPDATE game_durability_reconnect_sessions
                        SET original_grace_deadline = floor(extract(epoch FROM clock_timestamp()))::bigint - 1
                        WHERE game_session_id = encode($1,'hex')::uuid")
                        .bind(admitted.game_session_id.as_bytes().as_slice())
                        .execute(&harness.pool).await?;
                    expect_refusal_code(&owner, admitted, material, 92, 1125).await?;
                }
                Case::Logout => {
                    let _ = owner.logout(admitted).await;
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    refused_in_state(&harness, &owner, admitted, material, 92, GameSessionState::Terminal).await?;
                    expect_refusal_code(&owner, admitted, material, 93, 1122).await?;
                }
                Case::Kick => {
                    let signing = super::staff_fixtures::Signing::new()?;
                    harness.seed_pvp_target().await?;
                    let now = crate::gameplay_transport::unix_seconds().ok_or("admission clock")?;
                    let mut trust = super::fresh_fixture::fresh::Source::new(now)?;
                    trust.rows.retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::SigningTrust { .. }));
                    let publication = AdmissionAuthorityPublicationV1::prepare(&trust, now).map_err(debug)?;
                    let guards = crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(harness.root.clone());
                    assert_eq!(guards.publish(&publication).await.map_err(debug)?,
                        crate::durability::admission_authority_guards::GuardPublicationDisposition::Applied);
                    super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&harness).await?;
                    signing.bootstrap(&harness).await?;
                    let issuer = super::FreshAdmissionStore::from_root(harness.root.clone())
                        .current_session(GameSessionId::decode(&id(110)).map_err(debug)?)
                        .await?;
                    super::staff_fixtures::authorized_kick(
                        &signing,
                        &harness,
                        &authority,
                        crate::gameplay_transport::item_fence_of(issuer).ok_or("staff issuer fence")?,
                        98,
                    ).await?;
                    assert_eq!(owner.release_staff_session(admitted).await,
                        crate::gameplay_transport::connection::GraceExpiryResult::Released);
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    refused_in_state(&harness, &owner, admitted, material, 92, GameSessionState::Terminal).await?;
                    expect_refusal_code(&owner, admitted, material, 93, 1122).await?;
                    eprintln!("PG_EXECUTED spine_reconnect_kick_terminal");
                }
                Case::Death => {
                    // This entry uses the synthetic equipment fixture. Install the
                    // production progression policy after its fresh positioning.
                    let (controller, _) = death_content.as_ref().ok_or("death fixture content")?;
                    owner.active_generation = Some(controller.active().ok_or("death fixture active generation")?);
                    owner.admit_progression_session(&mut admitted).await;
                    assert!(owner.progression_binding(admitted.game_session_id).is_some());
                    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
                    let session = admitted.game_session_id;
                    let death = {
                        let mut runtime = owner.runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        states.apply_creature_damage(
                            &mut runtime, actor, session, 100_000,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(owner.owner_now().get()),
                        ).ok_or("lethal damage")?;
                        states.player_death(&runtime, actor, session).ok_or("death occurrence")?
                    };
                    assert!(matches!(owner.settle_death(actor, session, death, false).await.0,
                        crate::gameplay_transport::SessionDeath::Durable));
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    let durable_death = async {
                        sqlx::query_scalar::<_, String>(
                            "SELECT committed_character_revision::text FROM game_character_death_receipts
                             WHERE character_id=encode($1,'hex')::uuid AND death_occurrence_id=encode($2,'hex')::uuid"
                        ).bind(id(41).as_slice()).bind(death.occurrence.as_bytes().as_slice()).fetch_one(&harness.pool).await
                    };
                    let revision = durable_death.await?;
                    assert!(owner.respawn_after_death(actor, session, death).await.is_some());
                    record_loss(&owner, admitted).await;
                    reconnect_and_logout(&owner, admitted, material, false).await?;
                    let after: String = sqlx::query_scalar(
                        "SELECT committed_character_revision::text FROM game_character_death_receipts
                         WHERE character_id=encode($1,'hex')::uuid AND death_occurrence_id=encode($2,'hex')::uuid"
                    ).bind(id(41).as_slice()).bind(death.occurrence.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(after, revision);
                    eprintln!("PG_EXECUTED spine_reconnect_death_reconnected");
                }
                Case::Shutdown => {
                    let flush = crate::gameplay_transport::last_position::LastPositionFlush::default();
                    flush.request();
                    tokio::time::timeout(Duration::from_secs(10), flush.serve(&owner)).await?;
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    refused(&harness, &owner, admitted, material, 92).await?;
                }
                Case::Expiry | Case::ExpiryDuringRefresh => {
                    use crate::gameplay_transport::game_reconnect_key::{ProofSession, VALIDITY_SECONDS};
                    let (current, database_now) = super::FreshAdmissionStore::from_root(harness.root.clone())
                        .current_session_at(admitted.game_session_id).await?;
                    let key = owner.states.game_reconnect_key.as_ref().ok_or("reconnect signer")?;
                    let expires_at = if refresh_pause.is_some() { database_now + 2 } else { database_now };
                    let issued = key.issue(ProofSession {
                        session: admitted.game_session_id,
                        character: current.commit().character_id(),
                        world: current.commit().world_id(),
                        generation: current.current_connection_generation(),
                    }, expires_at - VALIDITY_SECONDS).ok_or("expiry proof fixture")?;
                    let digest: [u8; 32] = Sha256::digest(&issued.bytes).into();
                    sqlx::query("UPDATE game_durability_reconnect_sessions SET reconnect_proof_hash=$2, reconnect_proof_expires_at=$3 WHERE game_session_id=encode($1,'hex')::uuid")
                        .bind(admitted.game_session_id.as_bytes().as_slice())
                        .bind(digest.as_slice())
                        .bind(issued.expires_at)
                        .execute(&harness.pool).await?;
                    let resume = expect_refusal_code(&owner, admitted, &issued.bytes, 92, 1119);
                    if let Some(pause) = refresh_pause {
                        let refresh = async {
                            tokio::time::timeout(Duration::from_secs(3), pause.0.notified()).await?;
                            let observed: f64 = sqlx::query_scalar(
                                "SELECT extract(epoch FROM clock_timestamp())::double precision",
                            ).fetch_one(&harness.pool).await?;
                            let remaining = expires_at as f64 - observed;
                            assert!(remaining > 0.0, "proof must still be valid when refresh is waiting");
                            sqlx::query("SELECT pg_sleep(GREATEST(0, $1 - extract(epoch FROM clock_timestamp())::double precision))")
                                .bind(expires_at as f64).execute(&harness.pool).await?;
                            pause.1.notify_one();
                            Ok::<(), Box<dyn std::error::Error>>(())
                        };
                        tokio::try_join!(resume, refresh)?;
                    } else {
                        resume.await?;
                    }
                    assert_eq!(super::FreshAdmissionStore::from_root(harness.root.clone())
                        .current_session(admitted.game_session_id).await?, current);
                }
                Case::ProofLookupUnavailable => {
                    sqlx::query("ALTER TABLE game_durability_reconnect_sessions RENAME COLUMN reconnect_proof_hash TO unavailable_reconnect_proof_hash")
                        .execute(&harness.pool).await?;
                    let refusal = expect_refusal_code(&owner, admitted, material, 92, 1124).await;
                    sqlx::query("ALTER TABLE game_durability_reconnect_sessions RENAME COLUMN unavailable_reconnect_proof_hash TO reconnect_proof_hash")
                        .execute(&harness.pool).await?;
                    refusal?;
                }
                Case::KeyRotated | Case::KeyRotatedWhileDeciding | Case::CatalogRotated | Case::RotationWaitsForCommit | Case::PreparedShutdown | Case::PreparedExpiry | Case::Competing | Case::PreparedStale => {
                    prepared_case(&harness, &owner, admitted, material, &signing_file, case).await?;
                }
                Case::ActiveCompeting => {
                    let (resumed, active_successor) = reconnect(&owner, admitted, material, 90).await?;
                    record_loss(&owner, resumed).await;
                    prepared_case(&harness, &owner, resumed, &active_successor, &signing_file, case).await?;
                }
                Case::CommitRetry => {
                    reconnect_and_logout(&owner, admitted, material, true).await?;
                }
                Case::Capability => {
                    use crate::gameplay_transport::world_required_capabilities::{BoundRequiredCapabilities, offered_for_scope};
                    let scope = crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id);
                    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
                        &[logout], scope, 1, "policy-1", offered_for_scope(false, None)
                    ).map_err(debug)?;
                    let platform = RecoverySource::token(93)?;
                    expect_refusal_code(&owner, admitted, material, 92, 1117).await?;
                    expect_refusal_code(&owner, admitted, platform.as_bytes(), 93, 1118).await?;
                }
                Case::RecoveryDenied => {
                    let store = super::FreshAdmissionStore::from_root(harness.root.clone());
                    let before = store.current_session(admitted.game_session_id).await?;
                    assert_eq!(before.session_state(), GameSessionState::Reconnectable);
                    evidence.deny_recovery.store(true, std::sync::atomic::Ordering::SeqCst);
                    expect_refusal_code(&owner, admitted, material, 92, 1122).await?;
                    assert_eq!(store.current_session(admitted.game_session_id).await?, before);
                    evidence.deny_recovery.store(false, std::sync::atomic::Ordering::SeqCst);
                    reconnect(&owner, admitted, material, 93).await?;
                }
                Case::OtherChannel => {
                    let mut wrong = owner.clone();
                    wrong.channel_id = crate::foundation::ChannelId::decode(&id(99)).map_err(debug)?;
                    refused(&harness, &wrong, admitted, material, 92).await?;
                    reconnect(&owner, admitted, material, 93).await?;
                }
                Case::OtherWorld => {
                    let mut wrong = owner.clone();
                    wrong.world_id = WorldId::decode(&id(99)).map_err(debug)?;
                    refused(&harness, &wrong, admitted, material, 92).await?;
                    reconnect(&owner, admitted, material, 93).await?;
                }
                Case::Reconnect | Case::OfflineExecutorBoundary | Case::Replay | Case::Rotate => {
                    let (resumed, successor) = reconnect(&owner, admitted, material, 92).await?;
                    assert_stored_hash(&harness, resumed, &successor).await?;
                    if case == Case::Replay || case == Case::Rotate {
                        record_loss(&owner, resumed).await;
                        if case == Case::Replay {
                            refused(&harness, &owner, resumed, material, 93).await?;
                        }
                        let (again, newest) = reconnect(&owner, resumed, &successor, 94).await?;
                        assert_stored_hash(&harness, again, &newest).await?;
                    }
                }
                Case::Issue | Case::OptionalIssuance | Case::TransportLoss(_) | Case::PrepareOverlap(_) => {}
            }
            if let Some(tx) = operator.take() {
                tx.rollback().await?;
            }
            eprintln!("PG_EXECUTED spine_reconnect_assertions");
            Ok(())
        }.await;
        let retryable = result
            .as_ref()
            .is_err_and(|error| error.is::<transport_loss::MissingInitialProof>());
        if retryable {
            missing_initial_proof.set(true);
        }
        let cleanup = harness.cleanup().await;
        if retryable {
            // Discard the committed session and consumed grant before another bootstrap.
            cleanup?;
            return result;
        }
        result.and(cleanup)
    };
    scenario_thread::run_async_with_stack(stack_bytes, async move |admin: String| {
        let missing_initial_proof = Cell::new(false);
        if case
            != Case::PrepareOverlap(transport_loss::Overlap::BeforeEnd(
                transport_loss::Failure::Write,
            ))
        {
            return pin_future(|| attempt(admin, &missing_initial_proof)).await;
        }

        // Start before building the first database. Every retry and cleanup uses this budget.
        let deadline = Instant::now() + transport_loss::OVERLAP_BOUND;
        let result = timeout_at(deadline, async {
            loop {
                let result = pin_future(|| attempt(admin.clone(), &missing_initial_proof)).await;
                let retryable = result
                    .as_ref()
                    .is_err_and(|error| error.is::<transport_loss::MissingInitialProof>());
                if !retryable || Instant::now() >= deadline {
                    return result;
                }
            }
        })
        .await;
        if Instant::now() >= deadline {
            // Preserve the setup failure even if the deadline cancelled a later attempt or its cleanup.
            return if missing_initial_proof.get() {
                Err(transport_loss::MissingInitialProof.into())
            } else {
                Err("framed-write overlap scenario deadline elapsed".into())
            };
        }
        result?
    })
}

fn resume_frame(admitted: AdmittedSession, proof: &[u8]) -> TestResult<Vec<u8>> {
    encode_client_resume(&ClientResumeValue {
        game_session_id: admitted.game_session_id,
        reconnect_material: proof,
        last_applied_server_sequence: admitted.continuity.server_sequence,
        schema_revision: 1,
        client_build_id: "fast-reconnect-pg",
        supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)
}

async fn record_loss(owner: &impl FreshAdmissionAuthority, admitted: AdmittedSession) {
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
}

async fn assert_stored_hash(
    harness: &Harness,
    admitted: AdmittedSession,
    proof: &[u8],
) -> TestResult<i64> {
    let (hash, expiry): (Vec<u8>, i64) = sqlx::query_as(
        "SELECT reconnect_proof_hash, reconnect_proof_expires_at FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid AND reconnect_proof_generation=$2::text::numeric AND reconnect_proof_channel_id=encode($3,'hex')::uuid",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(admitted.continuity.connection_generation.to_string())
    .bind(admitted.channel_id.as_bytes().as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(hash, Sha256::digest(proof).to_vec());
    Ok(expiry)
}

async fn refused(
    harness: &Harness,
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    transport: u8,
) -> TestResult {
    refused_in_state(
        harness,
        owner,
        admitted,
        proof,
        transport,
        GameSessionState::Reconnectable,
    )
    .await
}

async fn refused_in_state(
    harness: &Harness,
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    transport: u8,
    state: GameSessionState,
) -> TestResult {
    let store = super::FreshAdmissionStore::from_root(harness.root.clone());
    let before = store.current_session(admitted.game_session_id).await?;
    assert_eq!(before.session_state(), state);
    let frame = resume_frame(admitted, proof)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let result = admit_frame(&mut server, &frame, owner, &Identifiers(transport)).await;
    assert!(matches!(
        result,
        Err(ConnectionEnd::ResumeUnavailable)
            | Err(ConnectionEnd::AdmissionRefused(
                crate::gameplay_transport::connection::AdmissionRefusal::Classified(_)
            ))
    ));
    assert_eq!(
        store.current_session(admitted.game_session_id).await?,
        before
    );
    Ok(())
}

async fn reconnect(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    transport: u8,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let first = resume_frame(admitted, proof)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let server = async move {
        admit_frame(&mut server, &first, owner, &Identifiers(transport))
            .await
            .map_err(debug)
    };
    let client = async {
        let bytes = read_frame(&mut client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.message_type(), MessageType::ServerResumePrepared);
        let prepared = decode_resume_prepared(frame.payload()).map_err(debug)?;
        assert_eq!(prepared.game_session_id, admitted.game_session_id);
        assert_eq!(
            prepared.candidate_generation,
            admitted.continuity.connection_generation + 1
        );
        assert!(prepared.reconnect_material != proof);
        write_frame(&mut client, &resume_frame(admitted, proof)?).await?;
        let repeated = read_frame(&mut client).await?;
        assert!(
            bytes == repeated,
            "same transport must receive the same prepared candidate"
        );
        let commit = resume_frame(admitted, prepared.reconnect_material)?;
        write_frame(&mut client, &commit).await?;
        let bytes = read_frame(&mut client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.message_type(), MessageType::ServerResumeAccepted);
        let rotated = frame
            .reconnect_material()
            .map_err(debug)?
            .ok_or("rotated proof")?;
        assert!(rotated == prepared.reconnect_material);
        Ok::<_, Box<dyn std::error::Error>>(rotated.to_vec())
    };
    let (resumed, rotated) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(server, client)
    })
    .await?;
    let resumed = resumed?;
    assert_eq!(resumed.game_session_id, admitted.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    Ok((resumed, rotated?))
}

async fn read_refusal(client: &mut tokio::io::DuplexStream) -> TestResult<u32> {
    let bytes = read_frame(client).await?;
    let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
    assert_eq!(envelope.message_type(), MessageType::ProtocolError);
    Ok(
        oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
            .map_err(debug)?
            .error_code,
    )
}

async fn expect_refusal_code(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    material: &[u8],
    transport: u8,
    expected: u32,
) -> TestResult {
    let frame = resume_frame(admitted, material)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    assert!(
        admit_frame(&mut server, &frame, owner, &Identifiers(transport))
            .await
            .is_err()
    );
    drop(server);
    assert_eq!(read_refusal(&mut client).await?, expected);
    Ok(())
}

async fn publish_signing_fingerprint(pool: &sqlx::PgPool, fingerprint: &str) -> TestResult {
    let changed = sqlx::query(
        "UPDATE game_reconnect_signing_key SET active_fingerprint = $1 WHERE singleton",
    )
    .bind(fingerprint)
    .execute(pool)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    Ok(())
}

const COMMIT_GATE: i64 = 3652;

async fn install_commit_gate(pool: &sqlx::PgPool) -> TestResult {
    sqlx::raw_sql(
        "CREATE FUNCTION test_reconnect_commit_gate() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 PERFORM pg_advisory_xact_lock(3652);
                 RETURN NULL;
             END;
         $$;
         CREATE CONSTRAINT TRIGGER test_reconnect_commit_gate
             AFTER UPDATE ON game_durability_reconnect_sessions
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
             WHEN (OLD.session_state = 1 AND NEW.session_state = 2)
             EXECUTE FUNCTION test_reconnect_commit_gate();",
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn assert_rotation_waits_at_commit(
    pool: &sqlx::PgPool,
    gate: sqlx::Transaction<'_, sqlx::Postgres>,
    replacement: &str,
) -> TestResult {
    // Wait until the real COMMIT is in the deferred trigger, then try to take the
    // same exclusive row lock the rotation procedure uses.
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT FROM pg_locks
                    WHERE locktype = 'advisory' AND classid = 0 AND objid = $1::oid
                      AND objsubid = 1 AND NOT granted AND database =
                        (SELECT oid FROM pg_database WHERE datname = current_database())
                 )",
            )
            .bind(i32::try_from(COMMIT_GATE)?)
            .fetch_one(pool)
            .await?;
            if waiting {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await??;
    let lock = sqlx::query(
        "SELECT 1 FROM game_reconnect_signing_key WHERE singleton FOR UPDATE NOWAIT",
    )
    .execute(pool)
    .await;
    assert_eq!(
        lock.err()
            .and_then(|err| err.as_database_error()?.code().map(|code| code.into_owned()))
            .as_deref(),
        Some("55P03"),
    );
    gate.rollback().await?;
    publish_signing_fingerprint(pool, replacement).await
}

async fn prepared_case(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    proof: &[u8],
    signing_file: &SigningFixture,
    case: Case,
) -> TestResult {
    let first = resume_frame(admitted, proof)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let rotated = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let serve = async {
        let serve = async move {
            admit_frame(&mut server, &first, owner, &Identifiers(92)).await
        };
        if case == Case::KeyRotatedWhileDeciding {
            let path = signing_file.0.clone();
            let rotated = rotated.clone();
            let rotate = std::sync::Arc::new(move || {
                let result = rotate_fixture_key(&path).is_ok();
                rotated.store(result, std::sync::atomic::Ordering::Relaxed);
                result
            });
            crate::gameplay_transport::resume::COMMIT_CAPABILITY_TEST_HOOK.scope(rotate, serve).await
        } else {
            serve.await
        }
    };
    let exchange = async {
        let bytes = read_frame(&mut client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.message_type(), MessageType::ServerResumePrepared);
        let prepared = decode_resume_prepared(frame.payload()).map_err(debug)?;
        let replacement = crate::gameplay_transport::game_reconnect_key::GameReconnectKey::from_seed([80; 32]);
        let gate = if case == Case::RotationWaitsForCommit {
            install_commit_gate(&harness.pool).await?;
            let mut gate = harness.pool.begin().await?;
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(COMMIT_GATE)
                .execute(&mut *gate)
                .await?;
            Some(gate)
        } else {
            None
        };
        match case {
            Case::CatalogRotated => publish_signing_fingerprint(&harness.pool, replacement.key_id()).await?,
            Case::RotationWaitsForCommit => {}
            Case::KeyRotated => rotate_fixture_key(&signing_file.0)?,
            Case::KeyRotatedWhileDeciding => {}
            Case::PreparedShutdown => {
                tokio::time::timeout(Duration::from_secs(1), owner.states.input_gate.quiesce())
                    .await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            Case::PreparedExpiry => {
                assert_eq!(read_refusal(&mut client).await?, 1120);
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            Case::Competing => {
                refused(harness, owner, admitted, prepared.reconnect_material, 93).await?;
            }
            Case::ActiveCompeting => {
                // The predecessor is still the active proof until COMMIT.
                refused(harness, owner, admitted, proof, 93).await?;
            }
            Case::PreparedStale => {
                sqlx::query("UPDATE game_durability_reconnect_sessions SET prepared_attempt_ref = NULL
                    WHERE game_session_id = encode($1,'hex')::uuid")
                    .bind(admitted.game_session_id.as_bytes().as_slice())
                    .execute(&harness.pool).await?;
            }
            _ => return Err("unexpected prepared test mode".into()),
        }
        write_frame(
            &mut client,
            &resume_frame(admitted, prepared.reconnect_material)?,
        )
        .await?;
        if let Some(gate) = gate {
            assert_rotation_waits_at_commit(&harness.pool, gate, replacement.key_id()).await?;
        }
        if matches!(case, Case::KeyRotated | Case::KeyRotatedWhileDeciding | Case::CatalogRotated) {
            assert_eq!(read_refusal(&mut client).await?, 1119);
        } else if case == Case::PreparedStale {
            assert_eq!(read_refusal(&mut client).await?, 1123);
        }
        Ok(())
    };
    let (outcome, exchange) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(serve, exchange)
    })
    .await?;
    exchange?;
    if case == Case::KeyRotatedWhileDeciding {
        assert!(rotated.load(std::sync::atomic::Ordering::Relaxed), "rotation reached inside COMMIT");
    }
    if matches!(case, Case::Competing | Case::ActiveCompeting | Case::RotationWaitsForCommit) {
        let resumed = outcome.map_err(debug)?;
        assert_eq!(
            resumed.continuity.connection_generation,
            admitted.continuity.connection_generation + 1
        );
        assert_eq!(
            resumed.controller.map(|binding| binding.transport),
            Identifiers(92).transport_ref()
        );
    } else {
        assert!(outcome.is_err());
        let current = super::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session(admitted.game_session_id)
            .await?;
        assert_eq!(current.session_state(), GameSessionState::Reconnectable);
        assert_eq!(
            current.current_connection_generation().get(),
            admitted.continuity.connection_generation
        );
        let released: bool = sqlx::query_scalar(
            "SELECT prepared_attempt_ref IS NULL FROM game_durability_reconnect_sessions
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert!(released);
    }
    Ok(())
}

async fn reconnect_and_logout(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    repeat_commit: bool,
) -> TestResult {
    use crate::gameplay_transport::connection::join_recovery::{JOIN_RECOVERY, JoinRecovery};
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    let first = resume_frame(admitted, proof)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = JOIN_RECOVERY.scope(JoinRecovery::default(), async move {
        let identifiers = Identifiers(92);
        let resumed = pin_future(|| admit_frame(&mut server, &first, owner, &identifiers))
            .await
            .map_err(debug)?;
        let end = pin_future(|| serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS)).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    });
    let peer = async {
        let bytes = read_frame(&mut client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        let prepared = decode_resume_prepared(frame.payload()).map_err(debug)?;
        let commit = resume_frame(admitted, prepared.reconnect_material)?;
        write_frame(&mut client, &commit).await?;
        if repeat_commit {
            write_frame(&mut client, &commit).await?;
        }
        let acceptance = read_frame(&mut client).await?;
        let envelope = decode_wire_envelope(&acceptance).map_err(debug)?;
        assert_eq!(envelope.message_type(), MessageType::ServerResumeAccepted);
        let fields =
            oteryn_protocol_oteryn::recovery::decode_server_resume_accepted(envelope.payload())
                .map_err(debug)?;
        assert_eq!(fields.next_command_id, admitted.continuity.next_command_id);
        assert!(fields.current_server_sequence >= admitted.continuity.server_sequence);
        if repeat_commit {
            read_repeated_acceptance(&mut client, &acceptance).await?;
            let other_session = oteryn_protocol_oteryn::encode_client_command_for_session(
                fields.connection_generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: fields.next_command_id,
                    command_type: oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
                    payload: &[],
                },
                &id(97),
            )
            .map_err(debug)?;
            write_frame(&mut client, &other_session).await?;
            write_frame(&mut client, &commit).await?;
            read_repeated_acceptance(&mut client, &acceptance).await?;
        }
        let logout = oteryn_protocol_oteryn::encode_client_command_for_session(
            fields.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: fields.next_command_id,
                command_type: oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
                payload: &[],
            },
            fields.game_session_id.as_bytes(),
        )
        .map_err(debug)?;
        write_frame(&mut client, &logout).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            assert_ne!(envelope.message_type(), MessageType::ProtocolError);
            if envelope.message_type() == MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(result.command_id, fields.next_command_id);
                assert_eq!(
                    result.status,
                    oteryn_protocol_oteryn::CommandStatus::Accepted
                );
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
        }
    };
    let (server, peer) =
        tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serve, peer) }).await?;
    server?;
    peer
}

async fn read_repeated_acceptance(
    client: &mut tokio::io::DuplexStream,
    acceptance: &[u8],
) -> TestResult {
    loop {
        let next = read_frame(client).await?;
        let envelope = decode_wire_envelope(&next).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::ServerResumeAccepted {
            assert!(next == acceptance);
            return Ok(());
        }
    }
}
