//! A durable fresh winner remains discoverable while another pass owns the root.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::ReconciliationDisposition;
use std::time::Duration;

#[test]
fn seam_fresh_commit_busy_spell_read_still_sends_accepted_postgres() -> TestResult {
    exercise_busy_spell_login("seam_fresh_spell_busy", false, false)
}

#[test]
fn promoted_premium_soul_cadence_recovers_after_busy_login_postgres() -> TestResult {
    exercise_busy_spell_login("seam_busy_promotion_soul", true, false)
}

#[test]
fn fresh_admission_requires_a_charm_snapshot_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    exercise_busy_spell_login("seam_fresh_charm_unavailable", false, true)
}

fn exercise_busy_spell_login(
    tag: &'static str,
    promoted: bool,
    charm_unavailable: bool,
) -> TestResult {
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId, MessageType};
    use crate::gameplay_transport::connection::{
        ConnectionIdentifiers, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
        ResumeAttempt, admit_frame,
    };
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;

    struct Identifiers;
    impl ConnectionIdentifiers for Identifiers {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&super::fixture::id(91)).ok()
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
        }
    }

    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, tag, true, false)
            .await?;
        let result: TestResult = async {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
            let mut runtime = super::fresh_fixture::fresh::Source::new(i64::try_from(now)?)?;
            runtime.rows.retain(|row| matches!(row.key,
                crate::foundation::admission_authority_publication::AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication = crate::foundation::admission_authority_publication::AdmissionAuthorityPublicationV1::prepare(&runtime, i64::try_from(now)?).map_err(debug)?;
            h.root.publish_runtime_readiness(&h.node, &publication).await.map_err(debug)?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            if promoted {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_character_promotions (character_id,purchase_occurrence_id) VALUES (encode($1,'hex')::uuid,game_character_uuid_v7())")
                    .bind(super::fixture::id(41).as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &source.evidence;
            let token = super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
            let frame = oteryn_protocol_oteryn::encode_client_bootstrap(&oteryn_protocol_oteryn::ClientBootstrapValue {
                schema_revision: 1,
                character_id: crate::foundation::CharacterId::decode(&super::fixture::id(41)).map_err(debug)?,
                admission_material: token.as_bytes(),
                client_build_id: "nbgrant-busy-root",
                supported_capabilities: &[],
            }).map_err(debug)?;
            let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            if charm_unavailable {
                let (mut server, _client) = tokio::io::duplex(1 << 20);
                sqlx::query("ALTER TABLE game_character_charm_assignments RENAME TO unavailable_charm_assignments")
                    .execute(&h.pool).await?;
                let admitted = admit_frame(&mut server, &frame, &owner, &Identifiers).await;
                sqlx::query("ALTER TABLE unavailable_charm_assignments RENAME TO game_character_charm_assignments")
                    .execute(&h.pool).await?;
                let admitted = admitted.map_err(debug)?;
                assert_eq!(admitted.first_entry, FirstEntryOutcome::RefusedUnavailable);
                return Ok(());
            }
            let finished = tokio::sync::Notify::new();
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let admitting = async {
                let admitted = crate::gameplay_transport::composed_admission::FRESH_SPELL_ADMISSION_BARRIER
                    .scope(barrier.clone(), admit_frame(&mut server, &frame, &owner, &Identifiers)).await;
                finished.notify_one();
                admitted
            };
            let holding = async {
                barrier.0.notified().await;
                let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready()).map_err(debug)?;
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
                    .fetch_one(&h.pool).await?;
                assert_eq!(count, 1, "the real fresh COMMIT precedes the held-root read");
                barrier.1.notify_one();
                // Keep the real holder until admission finishes, including budget exhaustion.
                finished.notified().await;
                held.return_to_pool_observed_until(std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE).await;
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (admitted, returned) = tokio::time::timeout(Duration::from_secs(20), async {
                tokio::join!(admitting, holding)
            }).await?;
            returned?;
            drop(server);
            let mut output = Vec::new();
            client.read_to_end(&mut output).await?;
            let admitted = admitted.map_err(|error| format!("committed winner closed: {error:?}; reply_bytes={}", output.len()))?;
            assert_eq!(admitted.first_entry, FirstEntryOutcome::AwaitingSpellRepair,
                "unavailable initialization must keep commands fenced");
            let length = u32::from_be_bytes(output.get(..4).ok_or("ServerAccepted frame")?.try_into()?) as usize;
            let reply = crate::foundation::decode_wire_envelope(output.get(4..4 + length).ok_or("complete ServerAccepted frame")?).map_err(debug)?;
            assert_eq!(reply.message_type(), MessageType::ServerAccepted);
            assert_eq!(output.len(), length + 4, "exactly one acceptance");
            h.root.await_ready().await?;
            assert_eq!(owner.lose_control(admitted, Duration::ZERO, None).await,
                ControlLossResult::Recorded, "the acknowledged identity enters the loss lifecycle");
            let recovery = super::house_transfer_fixtures::RecoverySource::token(92)?;
            let resumed = owner.resume(ResumeAttempt {
                game_session_id: admitted.game_session_id,
                recovery_material: recovery.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[92; 16]).map_err(debug)?,
                last_applied_server_sequence: 0,
                supported_capabilities: &[],
            }).await.map_err(debug)?;
            assert_eq!(resumed.game_session_id, admitted.game_session_id);
            assert!(matches!(resumed.first_entry,
                FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled),
                "the committed session must become playable after holder return: {:?}", resumed.first_entry);
            if promoted {
                assert_promoted_soul_cadence(&owner, resumed).await?;
            }
            eprintln!("PG_EXECUTED seam_fresh_spell_busy committed=1 server_accepted=1 input_eligible=false resume=recovered");
            Ok(())
        }.await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}

async fn assert_promoted_soul_cadence(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::AdmittedSession,
) -> TestResult {
    use crate::spell::actor_conditions::stage_source_owner_cycle;
    use crate::spell::soul_window::PROMOTED_SOUL_GAIN_SECONDS;
    use oteryn_gameplay_characters::soul::{AppliedKillSoulFacts, soul_kill_participant};
    use oteryn_simulation_determinism::SemanticTimeMicros;

    let actor = admitted.runtime_actor.ok_or("resumed actor")?;
    let character = admitted.item_fence.ok_or("resumed Character").map(|fence| fence.character_id)?;
    let session = admitted.game_session_id;
    let hook = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("live spell state")?;
        // Install current Premium on the real actor; the promotion snapshot must
        // still be resolved by dispatch from the persisted Character.
        state.apply_owner_promotion_transition(true, true, Some(u64::MAX)).map_err(debug)?;
        assert!(state.vitals().soul < state.character_facts().max_soul);
        let level = state.character_facts().level;
        soul_kill_participant(AppliedKillSoulFacts::new(level, i64::from(level)).map_err(debug)?).hook()
    };
    let _clock = owner.freeze_owner_clock_for_test();
    let now = owner.owner_now().get();
    owner.states.soul_kills.mark([(character, hook)]);
    let stale_session = crate::foundation::GameSessionId::decode(&super::fixture::id(93))
        .map_err(debug)?;
    owner.apply_soul_kills(actor, stale_session).await;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert!(
            states
                .get(&runtime, actor, session)
                .ok_or("live spell state after stale fence")?
                .soul_window()
                .is_none(),
            "a stale session fence must not install the recorded soul window"
        );
    }
    owner.apply_soul_kills(actor, session).await;
    let state = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states.get(&runtime, actor, session).ok_or("scheduled spell state")?.clone()
    };
    let soul = state.vitals().soul;
    let due = now + u64::from(PROMOTED_SOUL_GAIN_SECONDS) * 1_000_000;
    for (at, expected) in [(due - 1, soul), (due, soul + 1)] {
        let cycle = stage_source_owner_cycle(&state, SemanticTimeMicros::from_micros(at), None, None)
            .map_err(debug)?;
        assert_eq!(cycle.map_or(soul, |cycle| cycle.next.vitals().soul), expected,
            "busy login must preserve the promoted Premium soul cadence at {} us", at - now);
    }
    eprintln!("PG_EXECUTED promoted_premium_busy_login soul_gain_seconds={PROMOTED_SOUL_GAIN_SECONDS}");
    Ok(())
}

#[test]
fn seam_fresh_commit_reconciliation_waits_for_busy_root_postgres() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "seam_fresh_commit_busy", false, false)
            .await?;
        let result: TestResult = async {
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let session = deps.admitted.game_session_id;
            let controller = deps.admitted.controller.ok_or("fixture controller")?;
            let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            let mut reconcile = std::pin::pin!(owner.reconcile_fresh(
                session, controller.transport,
                async || store.reconcile(request.operation()).await,
            ));
            // Keep the actual holder occupied past the old five-read/800 ms window.
            // Await the attempted read, rather than sleeping before starting it.
            let premature = tokio::time::timeout(Duration::from_millis(1100), &mut reconcile).await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            assert!(premature.is_err(), "a committed winner cannot become Unknown on a busy holder");
            assert!(matches!(reconcile.await, ReconciliationDisposition::Committed));
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
                .fetch_one(&h.pool).await?;
            assert_eq!(count, 1, "reconciliation must not repeat the admission commit");
            eprintln!("PG_EXECUTED seam_fresh_commit_busy committed=1 reconciled=committed held_ms=1100");
            Ok(())
        }.await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}
