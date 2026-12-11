use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::premium_test_producer::producer::{Reply, TestPki, TestProducer, snapshot};
use super::{Dependencies, TestResult};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, FreshAdmissionAttempt, FreshAdmissionAuthority,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    PremiumActivation, RegisteredPremiumClock, SpellPremiumCoordinator, clock_registration,
};
use crate::premium::{
    TrustedNow,
    client::{PremiumClientConfig, PremiumSnapshotClient},
    refresh::PremiumRefresher,
};
use oteryn_protocol_oteryn::admission_queue::AdmissionQueue;

const ISSUED: i64 = 1_790_769_600_000_000;

struct Clock;
impl clock_registration::Registered for Clock {}
impl RegisteredPremiumClock for Clock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        TrustedNow::new(ISSUED + 60_000_000, 0)
    }
}

#[test]
fn fresh_admission_loads_premium_before_queueing_and_admits_it_first_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "premium_admission_queue", true, false)
            .await?;
        let result: TestResult = async {
            let source = RecoverySource::start(&h).await?;
            let premium_account = id(62);
            let premium_character = id(63);
            crate::durability::guild_chat_fixture::historical_character(
                &h.pool,
                501,
                crate::domain::CharacterId::from_bytes(premium_character).map_err(debug)?,
                premium_account,
                id(42),
                "Aurelia",
            )
            .await?;
            let now = i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs(),
            )?;
            let mut runtime_source = super::fresh_fixture::fresh::Source::new(now)?;
            runtime_source
                .rows
                .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication =
                AdmissionAuthorityPublicationV1::prepare(&runtime_source, now).map_err(debug)?;
            h.root
                .publish_runtime_readiness(&h.node, &publication)
                .await
                .map_err(debug)?;

            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &source.evidence;

            let activation = PremiumActivation {
                activation_id: "premium-admission-queue".into(),
                switch_over_us: ISSUED,
            };
            h.root
                .latch_premium_activation(&activation.activation_id, ISSUED, ISSUED + 60_000_000)
                .await?;
            let coordinator = SpellPremiumCoordinator::new(
                Default::default(),
                Some(std::sync::Arc::new(Clock)),
                Some(activation),
                Some(h.root.clone()),
            );
            let premium_uuid = crate::gameplay_transport::canonical_uuid(&premium_account);
            let expected_premium_uuid = premium_uuid.clone();
            let pki = TestPki::new();
            let producer = TestProducer::start(&pki, move |request| {
                let free = [
                    ("entitlement_id", serde_json::Value::Null),
                    ("entitlement_state", "NONE".into()),
                    ("lifecycle_revision", 0.into()),
                    ("effective_from", serde_json::Value::Null),
                    ("effective_until", serde_json::Value::Null),
                ];
                let fields: &[_] = if request.account_id == premium_uuid {
                    &[]
                } else {
                    &free
                };
                Reply::json(snapshot(request, 7, fields))
            })
            .await;
            let client = PremiumSnapshotClient::new(&PremiumClientConfig {
                origin: producer.origin.clone(),
                identity_pem: pki.client_identity_pem.into_bytes(),
                platform_ca_pem: pki.ca_pem.into_bytes(),
            })?;
            let pull_root = h.independent_root()?;
            assert!(pull_root.maintain_ready_once().await?);
            owner.premium_coordinator = Some(&coordinator);
            owner.premium = PremiumRefresher::new(coordinator.consumer(), pull_root, Some(client));

            let held = owner
                .runtime
                .lock()
                .await
                .reserve_fresh_session(GameSessionId::decode(&id(90)).map_err(debug)?)
                .map_err(debug)?;
            let free_token = RecoverySource::fresh_token(91)?;
            let premium_token =
                RecoverySource::fresh_token_for(92, premium_account, premium_character)?;
            let mut free = attempt(id(41), 91, &free_token)?;
            let mut premium = attempt(premium_character, 92, &premium_token)?;
            expect_position(Box::pin(owner.admit(free)).await, 1)?;
            expect_position(Box::pin(owner.admit(premium)).await, 1)?;
            assert!(
                producer
                    .requests()
                    .iter()
                    .any(|request| request.account_id == expected_premium_uuid)
            );
            assert_eq!(
                owner
                    .states
                    .premium_sessions
                    .lock()
                    .map_err(debug)?
                    .account_of(premium.game_session_id),
                None,
            );

            owner
                .runtime
                .lock()
                .await
                .rollback_definitely_uncommitted(held)
                .map_err(debug)?;
            // A fresh admission retry uses a new transport and session,
            // but the same signed grant still identifies the wait lease.
            free.game_session_id = GameSessionId::decode(&id(93)).map_err(debug)?;
            free.transport = AuthenticatedTransportRefV1::decode(&[93; 16]).map_err(debug)?;
            expect_position(Box::pin(owner.admit(free)).await, 2)?;
            premium.game_session_id = GameSessionId::decode(&id(94)).map_err(debug)?;
            premium.transport = AuthenticatedTransportRefV1::decode(&[94; 16]).map_err(debug)?;
            let admitted = Box::pin(owner.admit(premium)).await.map_err(debug)?;
            assert_eq!(admitted.game_session_id, premium.game_session_id);
            Ok(())
        }
        .await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}

fn attempt(character: [u8; 16], nonce: u8, token: &str) -> TestResult<FreshAdmissionAttempt<'_>> {
    Ok(FreshAdmissionAttempt {
        character_id: CharacterId::decode(&character).map_err(debug)?,
        game_session_id: GameSessionId::decode(&id(nonce)).map_err(debug)?,
        transport: AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
        admission_material: token.as_bytes(),
        supported_capabilities: &[],
    })
}

fn expect_position(
    verdict: Result<crate::gameplay_transport::connection::AdmittedSession, AdmissionRefusal>,
    position: u32,
) -> TestResult {
    match verdict {
        Err(AdmissionRefusal::Queued(queue)) => assert_eq!(
            queue,
            AdmissionQueue {
                position,
                retry_after_ms: 2_000,
            }
        ),
        other => return Err(format!("expected queue position {position}, got {other:?}").into()),
    }
    Ok(())
}
