//! PREMCHAN: existing Premium owner, refusal cleanup and the production admitted dispatcher.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionDecision;
use crate::durability::premium_fence::{EntitlementState, PremiumEvidence};
use crate::foundation::{GameSessionId, MessageType};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    PremiumActivation, RegisteredPremiumClock, SpellPremiumCoordinator, clock_registration,
};
use crate::premium::{PremiumConsumer, TrustedNow};
use oteryn_protocol_oteryn::premium_refusal::PremiumTriggerKind;
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_wire_envelope};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Clock(Mutex<Option<TrustedNow>>);
impl clock_registration::Registered for Clock {}
impl RegisteredPremiumClock for Clock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        *self.0.lock().expect("clock")
    }
}

fn evidence(now: i64, state: EntitlementState) -> PremiumEvidence {
    PremiumEvidence {
        account_id: id(40),
        producer_revision: "1".repeat(40),
        producer_profile: crate::premium::PRODUCER_PROFILE.to_owned(),
        product_id: crate::premium::PRODUCT_ID.to_owned(),
        product_version: crate::premium::PRODUCT_VERSION,
        entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".to_owned()),
        state,
        lifecycle_revision: 1,
        authority_revision: 7,
        effective_from_us: now - 60_000_000,
        effective_until_us: now + 3_600_000_000,
        authority_issued_at_us: now,
        authority_valid_until_us: now + 3_600_000_000,
        refresh_after_us: now + 1_800_000_000,
    }
}

async fn counts(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_durability_fresh_admission_receipts), (SELECT count(*) FROM game_durability_reconnect_sessions), (SELECT count(*) FROM game_durability_transport_ref_reservations), (SELECT count(*) FROM game_durability_recovery_grant_consumptions)")
        .fetch_one(&h.pool).await?)
}

async fn channel_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    selected: bool,
) -> TestResult<Option<Vec<u8>>> {
    let mut admitted = deps.admitted;
    // A positioned entry is served its join snapshot; `NotApplicable` is held refused.
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        PRODUCTION_OFFERED_CAPABILITIES,
        if selected { &[83] } else { &[] },
    )
    .ok_or("capability selection")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    drop(server);
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    let mut payload = None;
    let mut snapshot = false;
    let mut at = 0;
    while at < bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into()?) as usize;
        at += 4;
        let envelope = decode_wire_envelope(&bytes[at..at + len])?;
        at += len;
        if envelope.message_type() == MessageType::SnapshotChunk {
            snapshot = true;
            for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                if domain.domain_id == 48 {
                    assert!(payload.is_none());
                    assert_eq!((domain.revision, domain.snapshot_type), (1, 1));
                    payload = Some(domain.payload.to_vec());
                }
            }
        }
    }
    // Absence of domain 48 counts only in a snapshot that was actually served.
    if !snapshot {
        return Err("join snapshot".into());
    }
    Ok(payload)
}

#[test]
fn premchan_entry_uses_premium_owner_and_releases_failed_attempts() -> TestResult {
    // The composed admission future overflows the default test-thread stack.
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| premchan_scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "premchan PostgreSQL scenario panicked")??;
    Ok(())
}

fn premchan_scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "premchan", true, false).await?;
        eprintln!("POSTGRES_STARTED PREMCHAN");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let character = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &character);
        let now = 1_790_812_800_000_000;
        let clock = Arc::new(Clock(Mutex::new(TrustedNow::new(now, 1_000_000))));
        let consumer = Arc::new(PremiumConsumer::default());
        let coordinator = SpellPremiumCoordinator::new(
            consumer.clone(),
            Some(clock.clone()),
            Some(PremiumActivation {
                activation_id: "premchan-test".to_owned(),
                switch_over_us: now - 60_000_000,
            }),
            Some(h.root.clone()),
        );
        owner.premium_coordinator = Some(&coordinator);
        owner.premium =
            crate::premium::refresh::PremiumRefresher::new(consumer.clone(), h.root.clone(), None);
        let account = id(40);
        let pending = GameSessionId::decode(&id(51)).map_err(debug)?;
        let before = counts(&h).await?;
        // An ordinary Channel never requires Premium or creates a temporary registration.
        assert!(
            owner
                .begin_premium_channel_entry(account, pending)
                .await
                .map_err(debug)?
                .is_none()
        );
        owner.premium_only = true;
        assert!(matches!(
            owner.begin_premium_channel_entry(account, pending).await,
            Err(AdmissionRefusal::PremiumRequired(
                PremiumTriggerKind::PremiumOnlyChannel
            ))
        ));
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .account_of(pending),
            None
        );
        assert_eq!(counts(&h).await?, before);
        // A pending entry cancelled by the outer connection deadline releases its pull too.
        assert!(
            tokio::time::timeout(
                Duration::from_millis(5),
                owner.begin_premium_channel_entry(account, pending)
            )
            .await
            .is_err()
        );
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .account_of(pending),
            None
        );
        consumer.prove_for_test(evidence(now, EntitlementState::Active));
        let admitted_entry = owner
            .begin_premium_channel_entry(account, pending)
            .await
            .map_err(debug)?
            .ok_or("entry")?;
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .account_of(pending),
            Some(account)
        );
        // The current session holds its own registration; dropping a second entry cannot
        // cancel the account's pulls or erase its proven evidence.
        owner.admit_premium(account, deps.admitted.game_session_id);
        drop(admitted_entry);
        assert!(owner.premium_gate(account).await.premium_current());
        let current_check = owner.channel_entry_check(account, Arc::new(|_, _, _| true));
        let scope = crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id);
        assert_eq!(current_check.decide(scope, 1, "policy-1"), FreshAdmissionDecision::Allowed);
        assert_eq!(
            owner.channel_entry_check(account, Arc::new(|_, _, _| false)).decide(scope, 1, "policy-1"),
            FreshAdmissionDecision::StaleAuthority,
        );
        let premium_required = FreshAdmissionDecision::PremiumRequired(PremiumTriggerKind::PremiumOnlyChannel);
        let mut expired = evidence(now, EntitlementState::Active);
        expired.effective_until_us = now - 2_000_000;
        consumer.prove_for_test(expired);
        assert_eq!(current_check.decide(scope, 1, "policy-1"), premium_required);
        assert!(matches!(
            owner.begin_premium_channel_entry(account, pending).await,
            Err(AdmissionRefusal::PremiumRequired(
                PremiumTriggerKind::PremiumOnlyChannel
            ))
        ));
        consumer.prove_for_test(evidence(now, EntitlementState::Revoked));
        assert_eq!(current_check.decide(scope, 1, "policy-1"), premium_required);
        assert!(matches!(
            owner.begin_premium_channel_entry(account, pending).await,
            Err(AdmissionRefusal::PremiumRequired(
                PremiumTriggerKind::PremiumOnlyChannel
            ))
        ));
        consumer.prove_for_test(evidence(now, EntitlementState::Active));
        *clock.0.lock().map_err(debug)? = None;
        assert_eq!(current_check.decide(scope, 1, "policy-1"), premium_required);
        assert!(matches!(
            owner.begin_premium_channel_entry(account, pending).await,
            Err(AdmissionRefusal::PremiumRequired(
                PremiumTriggerKind::PremiumOnlyChannel
            ))
        ));
        assert_eq!(counts(&h).await?, before);
        // Expiry/revocation does not evict an incumbent: real serve_admitted still emits its
        // snapshot, including the premium flag when selected, with no fresh entry check.
        for premium_only in [false, true] {
            owner.premium_only = premium_only;
            let payload = channel_snapshot(&owner, &deps, true)
                .await?
                .ok_or("channel domain")?;
            let mut expected = vec![0x0a, 38, 0x0a, 16];
            expected.extend_from_slice(deps.admitted.world_id.as_bytes());
            expected.extend_from_slice(&[0x12, 16]);
            expected.extend_from_slice(deps.admitted.channel_id.as_bytes());
            expected.extend_from_slice(&[0x18, u8::from(premium_only)]);
            assert_eq!(payload, expected);
            assert!(channel_snapshot(&owner, &deps, false).await?.is_none());
        }
        assert_eq!(counts(&h).await?, before);
        owner.release_premium(account, deps.admitted.game_session_id);
        drop(owner);
        drop(character);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn premchan_locked_commit_refusal_survives_premium_renewal() -> TestResult {
    premchan_replay_scenario(ReplayPath::Commit)
}

#[test]
fn premchan_locked_reconciliation_refusal_survives_premium_renewal() -> TestResult {
    premchan_replay_scenario(ReplayPath::Reconcile)
}

#[test]
fn premchan_locked_refusal_survives_reconciliation_commit_transport_loss() -> TestResult {
    premchan_replay_scenario(ReplayPath::ReconcileWithCommitLoss)
}

#[derive(Copy, Clone)]
enum ReplayPath {
    Commit,
    Reconcile,
    ReconcileWithCommitLoss,
}

fn premchan_replay_scenario(path: ReplayPath) -> TestResult {
    let name = match path {
        ReplayPath::Commit => "premchan_commit",
        ReplayPath::Reconcile => "premchan_reconcile",
        ReplayPath::ReconcileWithCommitLoss => "premchan_reconcile_commit_loss",
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                let result = premchan_wire_replay(&h, path).await;
                let cleanup = h.cleanup().await;
                result.and(cleanup)
            })
        },
    )
}

async fn premchan_wire_replay(h: &Harness, path: ReplayPath) -> TestResult {
    use super::house_transfer_fixtures::RecoverySource;
    use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, FoundationProtocolError};
    use crate::durability::fresh_admission::FreshReconciliation;
    use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
    use crate::gameplay_transport::composed_admission::{
        FRESH_COMMIT_START_BARRIER, FreshCommitStartBarrier,
    };
    use crate::gameplay_transport::connection::{
        ConnectionIdentifiers, LogoutReply, admit_frame, serve_connection,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use oteryn_protocol_oteryn::premium_refusal::{
        CAPABILITY_PREMIUM_REFUSAL_V1, decode_premium_refusal,
    };
    use oteryn_protocol_oteryn::{
        ClientBootstrapValue, decode_protocol_error, encode_client_bootstrap,
    };
    struct Identifiers(u8);

    impl ConnectionIdentifiers for Identifiers {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&id(self.0)).ok()
        }

        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
        }
    }

    async fn assert_premium_wire_reply(mut client: tokio::io::DuplexStream) -> TestResult {
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let prefix = bytes.get(..4).ok_or("missing refusal frame")?;
        let length = usize::try_from(u32::from_be_bytes(prefix.try_into()?))?;
        assert_eq!(bytes.len(), 4 + length, "exactly one refusal frame");
        let envelope = decode_wire_envelope(&bytes[4..])?;
        assert_eq!(envelope.message_type(), MessageType::ProtocolError);
        let error = decode_protocol_error(envelope.payload())?;
        assert_eq!(
            error.error_code,
            FoundationProtocolError::AdmissionPremiumRequired.code()
        );
        assert_eq!(
            decode_premium_refusal(envelope.payload())?,
            Some(PremiumTriggerKind::PremiumOnlyChannel)
        );
        Ok(())
    }

    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let _admission_clock = super::preadmission_fixtures::FrozenAdmissionClock::install(
        h, i64::try_from(now.as_secs())?,
    ).await?;
    let source = RecoverySource::start_at(h, Some(now.as_secs())).await?;
    let mut runtime = super::fresh_fixture::fresh::Source::new(i64::try_from(now.as_secs())?)?;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication =
        AdmissionAuthorityPublicationV1::prepare(&runtime, i64::try_from(now.as_secs())?)
            .map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let character = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = super::fixture::fence(1)?.runtime_scope.world_id();
    let deps = Dependencies::with_content_and_capacity(
        super::ChannelContentPin::test(world),
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let mut owner = deps.owner(h, &character);
    owner.evidence = &source.evidence;
    owner.premium_only = true;
    let now_us = i64::try_from(now.as_micros())?;
    let clock = Arc::new(Clock(Mutex::new(TrustedNow::new(now_us, 1_000_000))));
    let consumer = Arc::new(PremiumConsumer::default());
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(),
        Some(clock.clone()),
        Some(PremiumActivation {
            activation_id: "premchan-replay".to_owned(),
            switch_over_us: now_us - 60_000_000,
        }),
        Some(h.root.clone()),
    );
    owner.premium_coordinator = Some(&coordinator);
    owner.premium =
        crate::premium::refresh::PremiumRefresher::new(consumer.clone(), h.root.clone(), None);

    let character_id = CharacterId::decode(&id(41))?;
    let bootstrap = |grant: &str| {
        encode_client_bootstrap(&ClientBootstrapValue {
            schema_revision: 1,
            character_id,
            admission_material: grant.as_bytes(),
            client_build_id: "premchan-replay",
            supported_capabilities: &[CAPABILITY_PREMIUM_REFUSAL_V1],
        })
    };

    // Missing Premium on the real composed owner must reach the client even on the first use.
    let before = counts(h).await?;
    let grant = super::preadmission_fixtures::race_grant(now.as_secs())?;
    let frame = bootstrap(&grant)?;
    let (mut server, client) = tokio::io::duplex(1 << 16);
    let denied = admit_frame(&mut server, &frame, &owner, &Identifiers(90)).await;
    drop(server);
    assert_premium_wire_reply(client).await?;
    assert!(matches!(
        denied,
        Err(ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::PremiumRequired(PremiumTriggerKind::PremiumOnlyChannel)
        ))
    ));
    assert_eq!(counts(h).await?, before);

    let mut active = evidence(now_us, EntitlementState::Active);
    active.effective_until_us = now_us + 5_000_000;
    consumer.prove_for_test(active.clone());
    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    let first_scope = Arc::new(FreshCommitStartBarrier::default());
    first_scope.proceed.notify_one();
    let admitted = FRESH_COMMIT_START_BARRIER
        .scope(first_scope.clone(), admit_frame(&mut server, &frame, &owner, &Identifiers(91)))
        .await
        .map_err(debug)?;
    let accepted = oteryn_session::read_frame(&mut client).await?;
    assert_eq!(
        decode_wire_envelope(&accepted)?.message_type(),
        MessageType::ServerAccepted
    );
    // An exact retry still returns the historical receipt when current checks would fail.
    let check = owner.channel_entry_check(id(40), Arc::new(|_, _, _| false));
    let (composition, request) = first_scope
        .prepared
        .lock()
        .map_err(|_| "committed operation lock")?
        .clone()
        .ok_or("committed operation")?;
    h.root.await_ready().await?;
    let replay = h.root
        .commit_composed_fresh_admission_checked(&character, &h.node, &composition, &request, check.clone())
        .await?;
    let FreshAdmissionDurableOutcomeV1::ExistingCommitted(receipt) = replay else {
        return Err(format!("exact commit retry returned {replay:?}").into());
    };
    assert_eq!(receipt.operation(), request.operation());
    h.root.await_ready().await?;
    let reconciled = h.root
        .reconcile_composed_fresh_admission(&character, &h.node, &composition, &request, check)
        .await?;
    let FreshReconciliation::Committed(snapshot) = reconciled else {
        return Err(format!("exact reconciliation returned {reconciled:?}").into());
    };
    assert_eq!(snapshot.receipt, receipt);

    // Logout before composing the replay so its guards are current and the locked Premium
    // predicate runs. The grant clock stays fixed while the independent Premium clock expires.
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
    );
    let committed = counts(h).await?;
    assert_eq!(committed.0, before.0 + 1);
    consumer.prove_for_test(active);
    let expired_at = now_us + 10_000_000;
    let mut renewed = evidence(expired_at, EntitlementState::Active);
    renewed.authority_revision += 1;
    let locked_refusals = Arc::new(AtomicUsize::new(0));
    let fail_cleanup_commit = matches!(path, ReplayPath::ReconcileWithCommitLoss);
    let commit_loss = Arc::new(AtomicBool::new(false));
    let barrier = Arc::new(FreshCommitStartBarrier {
        unavailable_once: AtomicBool::new(!matches!(path, ReplayPath::Commit)),
        after_premium_refusal: Some(Arc::new({
            let consumer = consumer.clone();
            let locked_refusals = locked_refusals.clone();
            let commit_loss = commit_loss.clone();
            move || {
                locked_refusals.fetch_add(1, Ordering::Relaxed);
                consumer.prove_for_test(renewed.clone());
                assert_eq!(
                    consumer.class(id(40), TrustedNow::new(expired_at, 1_000_000)),
                    crate::premium::PremiumClass::CurrentAuthority,
                    "the refreshed entitlement is current before dispatch handles the refusal",
                );
                // Fail only a COMMIT attempted after the locked decision, never a setup read.
                commit_loss.store(fail_cleanup_commit, Ordering::Release);
            }
        })),
        ..FreshCommitStartBarrier::default()
    });
    let (mut second_server, mut second_client) = tokio::io::duplex(1 << 16);
    oteryn_session::write_frame(&mut second_client, &frame).await?;
    let second_ids = Identifiers(92);
    let second = FRESH_COMMIT_START_BARRIER.scope(
        barrier.clone(),
        crate::durability::with_commit_transport_loss(
            commit_loss.clone(),
            serve_connection(&mut second_server, &owner, &second_ids),
        ),
    );
    let denied = tokio::time::timeout(Duration::from_secs(15), async {
        let mut second = std::pin::pin!(second);
        tokio::select! {
            result = &mut second => Err(format!("replay closed before its locked check: {result:?}")),
            () = barrier.ready.notified() => {
                *clock.0.lock().map_err(|_| "premium clock lock")? =
                    TrustedNow::new(expired_at, 1_000_000);
                barrier.proceed.notify_one();
                Ok(second.await)
            }
        }
    }).await??;
    assert_eq!(locked_refusals.load(Ordering::Relaxed), 1, "the locked Premium predicate decided once");
    assert!(!barrier.unavailable_once.load(Ordering::Relaxed));
    drop(second_server);
    assert_premium_wire_reply(second_client).await?;
    assert!(matches!(
        denied,
        ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::PremiumRequired(PremiumTriggerKind::PremiumOnlyChannel)
        )
    ));
    assert_eq!(
        commit_loss.load(Ordering::Acquire),
        fail_cleanup_commit,
        "a decided refusal requires no COMMIT",
    );
    assert_eq!(counts(h).await?, committed);
    Ok(())
}
