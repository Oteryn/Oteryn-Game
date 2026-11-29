//! LOGOUT-WIRE-1 (ARCH-KILL-REWARD-LOGOUT-1 §1.6, §2.2): the in-fight retry and the terminal
//! release of a logout.

use super::logout::{in_fight_logout_retry, in_fight_retry_after_ms};

#[test]
fn one_logout_holder_wait_emits_one_recovered_line() -> Result<(), Box<dyn std::error::Error>> {
    use super::{AdmissionRetryBudget, COMMAND_HOLDER_WINDOW, RECONCILE_BACKOFF};
    use crate::durability::DurabilityError;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()?;
    let session = crate::foundation::GameSessionId::decode(&[
        1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 19,
    ])?;
    let mut recovered_wait_ms = 0;
    let mut exhausted_wait_ms = 0;
    let lines = oteryn_error_codes::capture(|| {
        runtime.block_on(super::connection::with_connection_trace(
            [0x11; 16],
            super::logout::with_logout_command(session, 7, 19, async {
                let started = tokio::time::Instant::now();
                let budget = AdmissionRetryBudget {
                    deadline: started + COMMAND_HOLDER_WINDOW,
                    backoff: RECONCILE_BACKOFF,
                    stale_rounds: super::FRESH_ADMISSION_ROUNDS,
                    root: None,
                    _foreground: None,
                    waiter: std::sync::OnceLock::new(),
                };
                let mut attempts = 0;
                let recovered = budget
                    .retry_durability("release_commit", || {
                        attempts += 1;
                        std::future::ready(if attempts == 1 {
                            Err(DurabilityError::RootUnavailable)
                        } else {
                            Ok(())
                        })
                    })
                    .await;
                assert!(recovered.is_ok());
                assert_eq!(attempts, 2);
                recovered_wait_ms = started.elapsed().as_millis();
                let started = tokio::time::Instant::now();
                let exhausted = budget
                    .retry_durability("logout_settle", || {
                        std::future::ready(Err::<(), _>(DurabilityError::RootUnavailable))
                    })
                    .await;
                assert!(matches!(exhausted, Err(DurabilityError::RootUnavailable)));
                exhausted_wait_ms = started.elapsed().as_millis();
            }),
        ));
    });
    let retries: Vec<_> = lines
        .iter()
        .filter(|line| line.contains("event=holder_checkout_retry "))
        .collect();
    assert_eq!(retries.len(), 4, "{lines:?}");
    assert!(lines[0].contains(
        "event=holder_checkout_retry trace=11111111-1111-1111-1111-111111111111 command_id=19 stage=logout.rs-retry_durability attempt=1 waited_ms=0 bound_ms=1000 owner=unknown"
    ));

    for (event, stage, waited_ms, attempts, bound_ms) in [
        (
            "logout_fence_recovered",
            "release_commit",
            recovered_wait_ms,
            2,
            1000,
        ),
        (
            "logout_fence_exhausted",
            "logout_settle",
            exhausted_wait_ms,
            4,
            1000 - recovered_wait_ms,
        ),
    ] {
        let matching: Vec<_> = lines
            .iter()
            .filter(|line| line.contains(&format!("event={event} ")))
            .collect();
        assert_eq!(matching.len(), 1, "{event}: {lines:?}");
        for field in [
            "trace=11111111-1111-1111-1111-111111111111".to_owned(),
            "session_gen=7".to_owned(),
            "session=01000000-0000-7000-8000-000000000013".to_owned(),
            "command_id=19".to_owned(),
            format!("stage={stage}"),
            format!("waited_ms={waited_ms}"),
            format!("attempts={attempts}"),
            format!("bound_ms={bound_ms}"),
            "dominant_owner=unknown".to_owned(),
        ] {
            assert!(matching[0].split_whitespace().any(|token| token == field));
        }
    }
    Ok(())
}

#[test]
fn nbeof_logout_storage_and_unknown_commit_fail_without_retry()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::{DurabilityError, SqlxFailureClass};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()?;
    runtime.block_on(async {
        for error in [
            DurabilityError::Database(SqlxFailureClass::RetryableStatement),
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::InvalidStoredState,
            DurabilityError::CommitRejected,
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::Unavailable,
        ] {
            let budget = super::AdmissionRetryBudget {
                deadline: tokio::time::Instant::now() + super::COMMAND_HOLDER_WINDOW,
                backoff: super::RECONCILE_BACKOFF,
                stale_rounds: super::FRESH_ADMISSION_ROUNDS,
                root: None,
                _foreground: None,
                waiter: std::sync::OnceLock::new(),
            };
            let mut failure = Some(error);
            let mut attempts = 0;
            let started = tokio::time::Instant::now();
            let result = budget
                .retry_durability("release_commit", || {
                    attempts += 1;
                    std::future::ready(failure.take().map_or(Ok(()), Err))
                })
                .await;
            assert!(
                result.is_err(),
                "a storage/unknown failure must remain a failure"
            );
            assert_eq!(attempts, 1, "storage errors must never replay the release");
            assert_eq!(started.elapsed(), std::time::Duration::ZERO);
        }
    });
    Ok(())
}

#[test]
fn nbeof_holder_reads_share_one_absolute_retry_deadline() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::durability::DurabilityError;
    use std::time::Duration;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()?;
    runtime.block_on(async {
        let started = tokio::time::Instant::now();
        let budget = super::AdmissionRetryBudget {
            deadline: started + super::COMMAND_HOLDER_WINDOW,
            backoff: super::RECONCILE_BACKOFF,
            stale_rounds: super::FRESH_ADMISSION_ROUNDS,
            root: None,
            _foreground: None,
            waiter: std::sync::OnceLock::new(),
        };
        let mut attempts = 0;
        let first = budget
            .retry_durability("first_read", || {
                attempts += 1;
                std::future::ready(if attempts < 3 {
                    Err(DurabilityError::RootUnavailable)
                } else {
                    Ok(7)
                })
            })
            .await;
        assert_eq!(first.ok(), Some(7));
        assert_eq!(attempts, 3);
        tokio::time::sleep(Duration::from_millis(350)).await;
        attempts = 0;
        let second = budget
            .retry_durability("later_read", || {
                attempts += 1;
                std::future::ready(Err::<(), _>(DurabilityError::RootUnavailable))
            })
            .await;
        assert!(matches!(second, Err(DurabilityError::RootUnavailable)));
        assert_eq!(attempts, 2, "later reads keep the original deadline");
        assert_eq!(started.elapsed(), Duration::from_millis(950));
    });
    Ok(())
}

#[test]
fn the_in_fight_retry_rounds_up_to_whole_milliseconds_within_1_to_60000() {
    assert_eq!(in_fight_retry_after_ms(1_000_001, 1_000_000), 1);
    assert_eq!(in_fight_retry_after_ms(1_001_000, 1_000_000), 1);
    assert_eq!(in_fight_retry_after_ms(1_001_001, 1_000_000), 2);
    assert_eq!(in_fight_retry_after_ms(61_000_000, 1_000_000), 60_000);
    assert_eq!(in_fight_retry_after_ms(u64::MAX, 0), 60_000);
    // A deadline that already ran out between the read and the reply still says 1.
    assert_eq!(in_fight_retry_after_ms(1_000_000, 1_000_000), 1);
}

/// Canary `protocolgame.cpp:1158`: the in-fight refusal, pz lock included, applies only outside
/// a protection zone; elsewhere and on an unknown cell a PvP block still refuses.
#[test]
fn a_protection_zone_lifts_the_in_fight_and_pvp_refusals() {
    let (until, now) = (31_000_000, 1_000_000);
    assert_eq!(
        in_fight_logout_retry(false, Some(until), now, Some(false)),
        Some(30_000)
    );
    assert_eq!(
        in_fight_logout_retry(false, Some(until), now, None),
        Some(30_000)
    );
    assert_eq!(
        in_fight_logout_retry(false, Some(until), now, Some(true)),
        None
    );
    assert_eq!(
        in_fight_logout_retry(true, Some(until), now, Some(true)),
        None
    );
    assert_eq!(in_fight_logout_retry(true, None, now, Some(true)), None);
    assert_eq!(
        in_fight_logout_retry(true, Some(until), now, None),
        Some(1000)
    );
    assert_eq!(in_fight_logout_retry(true, None, now, None), Some(1000));
    assert_eq!(
        in_fight_logout_retry(true, None, now, Some(false)),
        Some(1000)
    );
    assert_eq!(in_fight_logout_retry(false, None, now, Some(false)), None);
}

/// #2127 Codex P1 4278730847: a logout's familiar save is proven only by an ACTIVE row on
/// the exact current transport; a grace-expiry save keeps its exact-epoch proof.
#[test]
fn a_familiar_actor_end_save_is_proven_only_for_its_own_end() -> Result<(), String> {
    use super::actor_spell::{FamiliarActorEnd, familiar_end_proven};
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionState};

    let ours = AuthenticatedTransportRefV1::decode(&[1; 16]).map_err(|e| format!("{e:?}"))?;
    let other = AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(|e| format!("{e:?}"))?;
    let logout = FamiliarActorEnd::Logout(ours, 1);
    let active = GameSessionState::Active;
    assert!(familiar_end_proven(logout, active, None, Some(ours)));
    assert!(!familiar_end_proven(logout, active, None, Some(other)));
    assert!(!familiar_end_proven(logout, active, None, None));
    // A resumed ACTIVE row keeps its last control-loss epoch.
    assert!(familiar_end_proven(logout, active, Some(1), Some(ours)));
    assert!(!familiar_end_proven(logout, active, Some(1), Some(other)));
    assert!(!familiar_end_proven(
        logout,
        GameSessionState::Reconnectable,
        None,
        Some(ours)
    ));
    assert!(!familiar_end_proven(
        logout,
        GameSessionState::Terminal,
        None,
        Some(ours)
    ));

    let grace = FamiliarActorEnd::GraceExpiry(3);
    let lost = GameSessionState::Reconnectable;
    assert!(familiar_end_proven(grace, lost, Some(3), None));
    assert!(!familiar_end_proven(grace, lost, Some(4), None));
    assert!(!familiar_end_proven(
        grace,
        GameSessionState::Terminal,
        Some(3),
        None
    ));
    Ok(())
}

/// #2127 Codex P2 4279467193: each logout attempt saves the familiar under its own occurrence,
/// so a retry after a `BUSY` whose save committed is no conflicting replay.
#[test]
fn each_logout_attempt_has_its_own_familiar_occurrence() -> Result<(), String> {
    use super::actor_spell::FamiliarActorEnd;
    use crate::foundation::{
        AuthenticatedTransportRefV1, ChannelId, ExactActorRef, GameSessionId, WorldId,
    };

    let uuid_v7 = |tag: u8| {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70 | (tag & 0x0f);
        bytes[8] = 0x80 | (tag & 0x3f);
        bytes
    };
    let actor = ExactActorRef::transport_fixture(
        WorldId::decode(&uuid_v7(0x33)).map_err(|e| format!("{e:?}"))?,
        ChannelId::decode(&uuid_v7(0x44)).map_err(|e| format!("{e:?}"))?,
    );
    let session = GameSessionId::decode(&uuid_v7(0x55)).map_err(|e| format!("{e:?}"))?;
    let ours = AuthenticatedTransportRefV1::decode(&[1; 16]).map_err(|e| format!("{e:?}"))?;
    let first = FamiliarActorEnd::Logout(ours, 1).occurrence(actor, session);
    assert_eq!(
        first,
        FamiliarActorEnd::Logout(ours, 1).occurrence(actor, session)
    );
    assert_ne!(
        first,
        FamiliarActorEnd::Logout(ours, 2).occurrence(actor, session)
    );
    Ok(())
}

/// #2127 Codex P1 4280143976: a familiar save whose durable session read failed proves
/// nothing, so it is `Unknown` (the logout release retries and never commits TERMINAL over an
/// unsaved familiar); only a row that disproves the actor end is `FencedOut`.
#[test]
fn an_unreadable_familiar_fence_is_unknown_and_only_a_mismatch_is_fenced_out() -> Result<(), String>
{
    use super::actor_spell::{
        FamiliarActorEnd, FamiliarFenceRead, FamiliarLogoutSave, familiar_end_read,
    };
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionState};

    let ours = AuthenticatedTransportRefV1::decode(&[1; 16]).map_err(|e| format!("{e:?}"))?;
    let other = AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(|e| format!("{e:?}"))?;
    let active = GameSessionState::Active;
    for end in [
        FamiliarActorEnd::Logout(ours, 1),
        FamiliarActorEnd::GraceExpiry(3),
    ] {
        assert_eq!(familiar_end_read(end, None), FamiliarFenceRead::Unavailable);
        assert_eq!(
            familiar_end_read(end, None).into_save(),
            Err(FamiliarLogoutSave::Unknown)
        );
    }
    let logout = FamiliarActorEnd::Logout(ours, 1);
    assert_eq!(
        familiar_end_read(logout, Some((active, None, Some(ours)))).into_save(),
        Ok(())
    );
    assert_eq!(
        familiar_end_read(logout, Some((active, None, Some(other)))).into_save(),
        Err(FamiliarLogoutSave::FencedOut)
    );
    assert_eq!(
        familiar_end_read(logout, Some((GameSessionState::Terminal, None, Some(ours)))),
        FamiliarFenceRead::Mismatch
    );
    Ok(())
}
