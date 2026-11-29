//! Post-admission Premium delivery through the real FriendInvite wire route.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, FirstEntryOutcome, with_selected_connection_trace},
    spell_premium_coordinator::{
        PremiumActivation, RegisteredPremiumClock, SpellPremiumCoordinator, clock_registration,
    },
};
use crate::premium::{
    PremiumClass, TrustedNow,
    client::{PremiumClientConfig, PremiumSnapshotClient},
    refresh::PremiumRefresher,
};
use oteryn_protocol_oteryn::{CommandStatus, vip};
use serde_json::Value::Null;
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use std::time::Duration;
use tokio::time::Instant;

use super::premium_test_producer::producer::{Reply, TestPki, TestProducer, snapshot};

const ISSUED: i64 = 1_790_769_600_000_000;
const TRACE: [u8; 16] = [0xab; 16];

struct Clock(AtomicI64);
impl clock_registration::Registered for Clock {}
impl RegisteredPremiumClock for Clock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        TrustedNow::new(self.0.load(Ordering::Relaxed), 0)
    }
}

#[test]
fn vip_postgres_invite_observes_post_admission_grant_and_fails_closed() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let mut outcome = Ok(());
            let logs = oteryn_error_codes::capture(|| outcome = scenario());
            outcome.map_err(|e| e.to_string())?;
            assert!(logs.iter().any(|line| {
                line.contains("event=vip_premium_gate_refused")
                    && line.contains("session=abababab-abab-abab-abab-abababababab")
                    && line.contains("command_id=1")
                    && line.contains("operation=FriendInvite")
                    && line.contains("premium_state=not_current")
                    && line.contains("snapshot_age_ms=60000")
                    && line.contains("pull_error=none")
            }));
            let refusal = logs
                .iter()
                .position(|line| {
                    line.contains("event=vip_premium_gate_refused")
                        && line.contains("command_id=3")
                        && line.contains("premium_state=pull_failed")
                        && line.contains("pull_error=http_503")
                })
                .ok_or("missing logged pull-failed refusal")?;
            assert_eq!(
                logs[..refusal]
                    .iter()
                    .filter(|line| line.contains("event=premium_snapshot_pull_failed")
                        && line.contains("pull_error=http_503"))
                    .count(),
                1
            );
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "VIP Premium refresh scenario panicked")??;
    Ok(())
}

#[test]
fn vip_invite_on_demand_refresh_fails_fast_in_backoff() -> TestResult {
    check_refusal(Scenario::Backoff, "backoff")
}

#[test]
fn vip_invite_on_demand_refresh_skipped_when_snapshot_fresh() -> TestResult {
    check_refusal(Scenario::Fresh, "fresh_floor")
}

#[test]
fn vip_invite_on_demand_refresh_uses_last_pull_not_snapshot_age() -> TestResult {
    check_refusal(Scenario::OldSnapshot, "fresh_floor")
}

#[test]
fn demand_during_inflight_pull_joins_result() -> TestResult {
    check_refusal(Scenario::InFlightGrant, "fresh_floor")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Grant,
    Backoff,
    Fresh,
    OldSnapshot,
    InFlightGrant,
}

fn check_refusal(case: Scenario, pull_error: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let mut outcome = Ok(());
            let logs = oteryn_error_codes::capture(|| outcome = scenario_with(case));
            outcome.map_err(|e| e.to_string())?;
            let field = format!("pull_error={pull_error}");
            assert!(logs.iter().any(|line| {
                line.contains("event=vip_premium_gate_refused")
                    && line.contains("command_id=1")
                    && line.ends_with(&field)
            }));
            if case == Scenario::Backoff {
                assert!(logs.iter().any(|line| {
                    line.contains("event=premium_snapshot_pull_failed")
                        && line.ends_with(
                            " pull_error=http_503 account=28020304 attempt=0 status=503 retry_ms=60000",
                        )
                }));
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "VIP Premium refusal scenario panicked")??;
    Ok(())
}

async fn invite(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
) -> TestResult<u8> {
    let (kind, payload) = vip::encode_request(&vip::Request {
        operation: vip::Operation::FriendInvite,
        number: 0,
        text: "Alice".into(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .map_err(debug)?;
    let (status, result) = with_selected_connection_trace(
        TRACE,
        super::cyclopedia_fixtures::support::exchange(owner, admitted, command, kind, &payload),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    Ok(vip::decode_result(&result).map_err(debug)?.code)
}

async fn approach_pull_floor() {
    tokio::time::pause();
    // Leave room for the command to ask before the regular timer fires.
    tokio::time::advance(Duration::from_secs(59)).await;
    tokio::time::resume();
}

async fn wait_until(mut ready: impl FnMut() -> bool) -> TestResult {
    // Keep paused time stationary while the real PostgreSQL and mTLS I/O runs.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !ready() {
        if std::time::Instant::now() >= deadline {
            return Err("timed out waiting for Premium test readiness".into());
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}

fn scenario() -> TestResult {
    scenario_with(Scenario::Grant)
}

fn scenario_with(case: Scenario) -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "vip_premium_refresh", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let now = ISSUED + if case == Scenario::Fresh { 10_000_000 } else { 60_000_000 };
        let clock = Arc::new(Clock(AtomicI64::new(now)));
        let activation = PremiumActivation {
            activation_id: "vip-premium-refresh".into(),
            switch_over_us: ISSUED,
        };
        h.root
            .latch_premium_activation(&activation.activation_id, ISSUED, now)
            .await?;
        let coordinator = SpellPremiumCoordinator::new(
            Default::default(),
            Some(clock.clone()),
            Some(activation),
            Some(h.root.clone()),
        );
        let pki = TestPki::new();
        let producer = TestProducer::start(&pki, move |request| {
            if case == Scenario::Backoff {
                return Reply::json(snapshot(request, 7, &[]));
            }
            let reply = Reply::json(snapshot(
                request,
                7,
                &[
                    ("entitlement_id", Null),
                    ("entitlement_state", "NONE".into()),
                    ("lifecycle_revision", 0.into()),
                    ("effective_from", Null),
                    ("effective_until", Null),
                ],
            ));
            if matches!(case, Scenario::OldSnapshot | Scenario::InFlightGrant) {
                reply.delayed(Duration::from_secs(1))
            } else {
                reply
            }
        })
        .await;
        let client = PremiumSnapshotClient::new(&PremiumClientConfig {
            origin: producer.origin.clone(),
            identity_pem: pki.client_identity_pem.into_bytes(),
            platform_ca_pem: pki.ca_pem.into_bytes(),
        })?;
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = Some(&coordinator);
        let pull_root = h.independent_root()?;
        assert!(pull_root.maintain_ready_once().await?);
        owner.premium = PremiumRefresher::new(coordinator.consumer(), pull_root, Some(client));
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[vip::CAPABILITY_VIP_V1])
                .ok_or("VIP capability")?;
        use crate::durability::guild_chat_fixture as characters;
        characters::historical_character(
            &h.pool,
            90,
            crate::domain::CharacterId::from_bytes(characters::sid(90, 1)).map_err(debug)?,
            characters::sid(90, 2),
            id(42),
            "Alice",
        )
        .await?;

        let account = id(40);
        let paused = matches!(case, Scenario::OldSnapshot | Scenario::InFlightGrant);
        if paused {
            tokio::time::pause();
        }
        let pull_start = Instant::now();
        owner.admit_premium(account, admitted.game_session_id);
        let consumer = coordinator.consumer();
        let wait_for_class = async |class| {
            wait_until(|| consumer.class(account, clock.read_current_window()) == class).await
        };
        if paused {
            wait_until(|| producer.requests().len() == 1).await?;
            // Offset the regular timer from the pull start.
            tokio::time::advance(Duration::from_secs(2)).await;
        }
        if case != Scenario::Grant {
            let code = if case == Scenario::Backoff {
                wait_for_class(PremiumClass::CurrentAuthority).await?;
                producer.script(|_| Reply::status(503).header("Retry-After", "60"));
                owner.admit_premium(account, admitted.game_session_id);
                wait_for_class(PremiumClass::AuthorityUnavailable).await?;
                tokio::time::timeout(Duration::from_secs(1), invite(&owner, &mut admitted, 1))
                    .await
                    .map_err(|_| "FriendInvite waited a full second in Premium backoff")??
            } else if case == Scenario::InFlightGrant {
                wait_for_class(PremiumClass::NoEntitlement).await?;
                tokio::time::advance(Duration::from_secs(28)).await;
                tokio::time::resume();
                let code = invite(&owner, &mut admitted, 1).await?;
                assert_eq!(producer.requests().len(), 1, "only the admission pull");
                producer.script(|request| {
                    Reply::json(snapshot(request, 8, &[])).delayed(Duration::from_secs(3))
                });

                tokio::time::pause();
                let pull_due = pull_start + Duration::from_millis(60_010);
                tokio::time::advance(pull_due.saturating_duration_since(Instant::now())).await;
                wait_until(|| producer.requests().len() == 2).await?;
                tokio::time::advance(Duration::from_millis(1490)).await;
                assert_eq!(Instant::now() - pull_start, Duration::from_millis(61_500));
                assert_eq!(
                    consumer.class(account, clock.read_current_window()),
                    PremiumClass::NoEntitlement
                );
                let (result, ()) = tokio::join!(
                    biased;
                    owner.premium.refresh_on_demand(account),
                    async {
                        tokio::time::advance(Duration::from_secs(2)).await;
                        tokio::time::resume();
                    }
                );
                assert_eq!(result, Ok(()), "the demand joins the pending grant");
                assert_eq!(invite(&owner, &mut admitted, 2).await?, 1);
                assert_eq!(producer.requests().len(), 2, "joining adds no pull");
                code
            } else {
                wait_for_class(PremiumClass::NoEntitlement).await?;
                if case == Scenario::OldSnapshot {
                    tokio::time::resume();
                }
                let code = invite(&owner, &mut admitted, 1).await?;
                assert_eq!(producer.requests().len(), 1, "only the admission pull");
                if case == Scenario::OldSnapshot {
                    tokio::time::pause();
                    let demand_at = pull_start + Duration::from_secs(30);
                    tokio::time::advance(demand_at.saturating_duration_since(Instant::now())).await;
                    tokio::time::resume();
                    assert_eq!(invite(&owner, &mut admitted, 2).await?, 10);
                    assert_eq!(producer.requests().len(), 1, "no pull at 30 seconds");
                    assert_eq!(invite(&owner, &mut admitted, 3).await?, 10);
                    tokio::time::pause();
                    let before_floor = pull_start + Duration::from_secs(59);
                    tokio::time::advance(before_floor.saturating_duration_since(Instant::now()))
                        .await;
                    assert_eq!(producer.requests().len(), 1, "no pull before 60 seconds");
                    tokio::time::advance(Duration::from_millis(1_010)).await;
                    wait_until(|| producer.requests().len() >= 2).await?;
                    assert_eq!(producer.requests().len(), 2, "one coalesced on-demand pull");
                    tokio::time::resume();
                    assert_eq!(invite(&owner, &mut admitted, 4).await?, 10);
                    assert_eq!(producer.requests().len(), 2, "no repeated pull");
                }
                code
            };
            assert_eq!(code, 10);
            owner.release_premium(account, admitted.game_session_id);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        wait_for_class(PremiumClass::NoEntitlement).await?;
        approach_pull_floor().await;
        assert_eq!(invite(&owner, &mut admitted, 1).await?, 10);

        // Platform grants Premium while the same session still has the admitted Free snapshot.
        producer.script(|request| {
            Reply::json(snapshot(
                request,
                8,
                &[
                    ("effective_from", "2026-09-30T12:01:00Z".into()),
                    ("authority_issued_at", "2026-09-30T12:01:00Z".into()),
                    ("authority_valid_until", "2026-09-30T13:01:00Z".into()),
                    ("refresh_after", "2026-09-30T12:41:00Z".into()),
                ],
            ))
        });
        assert_eq!(
            consumer.class(account, clock.read_current_window()),
            PremiumClass::NoEntitlement
        );
        approach_pull_floor().await;
        assert_eq!(invite(&owner, &mut admitted, 2).await?, 1, "post-admission grant");

        // Expire the cached proof so the next command must consult the unavailable producer.
        clock.0.store(now + 2_400_000_000, Ordering::Relaxed);
        producer.script(|_| Reply::status(503));
        approach_pull_floor().await;
        assert_eq!(invite(&owner, &mut admitted, 3).await?, 10);
        owner.release_premium(account, admitted.game_session_id);
        let rows: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_account_friends),
                    (SELECT count(*) FROM game_account_friend_receipts)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(rows, (1, 1));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
