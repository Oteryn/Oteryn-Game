use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::durability::platform_streams::{
    PageOutcome, SecurityRevocation, SecurityRevocationGap, StreamPage,
};
use crate::durability::{DurabilityError, with_stalled_commit_response};
use crate::foundation::GameSessionId;

#[test]
fn revocation_ack_commits_with_effect_and_exact_replay_conflict_or_stale_cursor_cannot_advance()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("gpo-4-ack".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let result = run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "gpo_4_ack", true, false).await?;
                let result = check_ack(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string());
            let _ = send.send(result);
        })?;
    receive
        .recv_timeout(std::time::Duration::from_secs(120))
        .map_err(|error| {
            format!("GPO-4 acknowledgement setup/apply/reconcile watchdog: {error}")
        })??;
    Ok(())
}

async fn check_ack(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let session = GameSessionId::decode(&id(50)).map_err(debug)?;
    let first = SecurityRevocation {
        revocation_id: id(210),
        account_id: id(40),
        native_security_generation: 1,
        cause: 1,
        effective_at_ms: 1_700_000_000_000,
    };
    // A ban covers only the grants issued up to its effective time.
    let banned_at_ms: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    let sanction = SecurityRevocation {
        revocation_id: id(211),
        cause: 3,
        effective_at_ms: banned_at_ms,
        ..first.clone()
    };
    let apply = |after: Option<&str>, items, next: Option<&str>| {
        let after = after.map(str::to_owned);
        let next = next.map(str::to_owned);
        async move {
            let outcome = h
                .root
                .apply_platform_stream_page(after, StreamPage::SecurityRevocations(items), next)
                .await?;
            // A page's durable acknowledgement can outlive its retired holder.
            h.root.await_ready().await?;
            Ok::<_, DurabilityError>(outcome)
        }
    };

    let PageOutcome::SecurityRevocationsCommitted(first_ack) =
        apply(None, vec![first.clone()], Some("v1:1")).await?
    else {
        return Err("missing first acknowledgement".into());
    };
    assert_eq!(first_ack.applied, 1);
    assert_eq!(
        first_ack.lag_ms(),
        Some(first_ack.read_at_ms - first.effective_at_ms)
    );
    assert!(!h.root.security_session_revoked(session).await?);

    let PageOutcome::SecurityRevocationsCommitted(replay) =
        apply(Some("v1:1"), vec![first.clone()], Some("v1:2")).await?
    else {
        return Err("missing replay acknowledgement".into());
    };
    assert_eq!(
        (replay.applied, replay.replayed, replay.lag_ms()),
        (0, 1, None)
    );
    assert_eq!(replay.page, first_ack.page + 1);

    let conflicting = SecurityRevocation { cause: 4, ..first };
    assert_eq!(
        apply(
            Some("v1:2"),
            vec![sanction.clone(), conflicting],
            Some("v1:4")
        )
        .await?,
        PageOutcome::SecurityRevocationConflict
    );
    assert!(!h.root.security_session_revoked(session).await?);
    assert_eq!(
        apply(Some("v1:1"), vec![sanction.clone()], Some("v1:2")).await?,
        PageOutcome::Superseded
    );
    for next in [None, Some("v1:0")] {
        assert_eq!(
            apply(Some("v1:2"), vec![sanction.clone()], next).await?,
            PageOutcome::InvalidSecurityRevocationPage
        );
    }
    for (next, received) in [("v1:4", 4), ("v1:2", 2), ("v1:1", 1)] {
        assert_eq!(
            apply(Some("v1:2"), vec![sanction.clone()], Some(next)).await?,
            PageOutcome::SecurityRevocationGap(SecurityRevocationGap {
                after: 2,
                expected: 3,
                received,
            })
        );
    }
    assert!(h.root.security_revocation_receipted(first.clone()).await?);
    assert!(
        !h.root
            .security_revocation_receipted(sanction.clone())
            .await?,
        "a refused page leaves no receipt"
    );
    let checkpoint: (Option<String>, i64, Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT stream_cursor,pages,revocation_applied,revocation_replayed
         FROM game_platform_stream_cursors WHERE stream=3",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(checkpoint, (replay.cursor, replay.page, Some(0), Some(1)));
    assert_eq!(
        h.root.security_revocation_last_read_ms().await?,
        Some(replay.read_at_ms)
    );

    let PageOutcome::SecurityRevocationsCommitted(committed) =
        apply(Some("v1:2"), vec![sanction], Some("v1:3")).await?
    else {
        return Err("missing sanction acknowledgement".into());
    };
    assert_eq!(committed.applied, 1, "the aborted page retained no receipt");
    assert!(h.root.security_session_revoked(session).await?);
    let PageOutcome::SecurityRevocationsCommitted(empty) =
        apply(Some("v1:3"), Vec::new(), None).await?
    else {
        return Err("missing empty acknowledgement".into());
    };
    assert!(empty.caught_up());
    assert_eq!(empty.cursor, committed.cursor);
    assert_eq!(empty.lag_ms(), None);

    let event = SecurityRevocation {
        revocation_id: id(212),
        account_id: id(213),
        native_security_generation: 1,
        cause: 3,
        effective_at_ms: 1_700_000_000_001,
    };
    let (unknown, committed_before_loss) =
        with_stalled_commit_response(apply(Some("v1:3"), vec![event.clone()], Some("v1:4"))).await;
    assert!(committed_before_loss);
    assert!(matches!(
        unknown,
        Err(DurabilityError::CommitOutcomeUnknown)
    ));
    h.root.await_ready().await?;

    let cursor = h
        .root
        .platform_stream_cursor(
            crate::durability::platform_streams::PlatformStream::SecurityRevocations,
        )
        .await?;
    assert_eq!(cursor.as_deref(), Some("v1:4"));
    let PageOutcome::SecurityRevocationsCommitted(recovered) =
        apply(cursor.as_deref(), vec![event], Some("v1:5")).await?
    else {
        return Err("missing replay acknowledgement after lost commit response".into());
    };
    assert_eq!((recovered.applied, recovered.replayed), (0, 1));
    Ok(())
}
