//! Name locks from Platform's stream (migration 5305): its rules, the refused login (1128), the
//! ended live session, the rename and the read from the beginning.
use super::character_namelock_fixtures::{assert_refused, login, paid_rename, require_entry};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::preadmission_fixtures::{FrozenAdmissionClock, race_grant};
use super::{Dependencies, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::platform_streams::{
    NameLock, PageCounts, PageOutcome, PlatformStream, StreamPage,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::canonical_uuid;
use crate::native_admission_source::store::service::ServiceCode;

#[derive(Clone, Copy)]
enum Case {
    Live,
    Rules,
    Rename,
}

#[test]
fn a_platform_name_lock_ends_the_live_session() -> TestResult {
    scenario("platform_name_lock_live", Case::Live)
}

#[test]
fn a_platform_name_lock_refuses_login_until_the_highest_revision_lifts_it() -> TestResult {
    scenario("platform_name_lock_rules", Case::Rules)
}

#[test]
fn a_rename_ends_a_platform_name_lock_and_a_full_resend_does_not_restore_it() -> TestResult {
    scenario("platform_name_lock_rename", Case::Rename)
}

fn scenario(tag: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::journal_watchdog::run(tag, move |stage| {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result: TestResult = async {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs();
                let seconds = i64::try_from(now)?;
                let _clock = FrozenAdmissionClock::install(&h, seconds).await?;
                let source = RecoverySource::start_at(&h, Some(now)).await?;
                let mut runtime = super::fresh_fixture::fresh::Source::new(seconds)?;
                runtime
                    .rows
                    .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
                let publication =
                    AdmissionAuthorityPublicationV1::prepare(&runtime, seconds).map_err(debug)?;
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
                source
                    .evidence
                    .refresh_account(&h.root, &h.node, &canonical_uuid(&id(40)))
                    .await
                    .map_err(debug)?;
                super::journal_inventory::runtime_role(&h.root).await?;
                let deps = Dependencies::new()?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &source.evidence;
                let token = race_grant(now)?;
                stage.set("scenario");
                match case {
                    Case::Live => live(&h, &owner, &token).await,
                    Case::Rules => rules(&h, &owner, &token, seconds * 1000).await,
                    Case::Rename => rename(&h, &owner, &token, &authority).await,
                }
            }
            .await;
            stage.set("cleanup");
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

const LOCK: NameLock = NameLock {
    sanction_stream_id: [
        0x01, 0x90, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0xc1,
    ],
    character_id: [0; 16],
    decision_revision: 3,
    active: true,
    reason_code: 9,
    expires_at_ms: None,
};

fn lock() -> NameLock {
    NameLock {
        character_id: id(41),
        ..LOCK
    }
}

/// Project one page after the stored cursor and move it to `next`.
async fn page(h: &Harness, items: Vec<NameLock>, next: &str) -> TestResult<([u32; 3], u32)> {
    let after = cursor(h).await?;
    match h
        .root
        .apply_platform_stream_page(after, StreamPage::NameLocks(items), Some(next.into()))
        .await
        .map_err(debug)?
    {
        PageOutcome::NameLocksCommitted {
            counts:
                PageCounts {
                    applied,
                    replayed,
                    stale,
                    skipped: 0,
                },
            conflicts,
        } => Ok(([applied, replayed, stale], conflicts)),
        other => Err(format!("{other:?}").into()),
    }
}

async fn cursor(h: &Harness) -> TestResult<Option<String>> {
    Ok(h.root
        .platform_stream_cursor(PlatformStream::NameLocks)
        .await
        .map_err(debug)?)
}

async fn name_locked(h: &Harness) -> TestResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT game_enforcement_namelocked(encode($1,'hex')::uuid)")
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn live(h: &Harness, owner: &ComposedFreshAdmission<'_, '_, '_>, token: &str) -> TestResult {
    let session = require_entry(login(owner, token, 91).await?.0)?;
    let revoked = async || -> TestResult<bool> {
        Ok(
            sqlx::query_scalar("SELECT game_security_session_revoked(encode($1,'hex')::uuid)")
                .bind(session.game_session_id.as_bytes().as_slice())
                .fetch_one(&h.pool)
                .await?,
        )
    };
    // A lock that has already ended leaves the session alone.
    let ended = NameLock {
        expires_at_ms: Some(1_000),
        ..lock()
    };
    assert_eq!(page(h, vec![ended], "n:1").await?, ([1, 0, 0], 0));
    assert!(!revoked().await?);
    let locked = NameLock {
        decision_revision: 4,
        ..lock()
    };
    assert_eq!(page(h, vec![locked], "n:2").await?, ([1, 0, 0], 0));
    assert!(revoked().await?);
    Ok(())
}

async fn rules(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    token: &str,
    now_ms: i64,
) -> TestResult {
    assert_eq!(cursor(h).await?, None);
    assert_eq!(page(h, vec![lock()], "n:1").await?, ([1, 0, 0], 0));
    assert_eq!(cursor(h).await?.as_deref(), Some("n:1"));
    assert_refused(login(owner, token, 91).await?)?;

    // The identical event again, and older ones, change nothing.
    let older = NameLock {
        decision_revision: 2,
        active: false,
        ..lock()
    };
    assert_eq!(page(h, vec![lock(), older], "n:2").await?, ([0, 1, 1], 0));
    assert_refused(login(owner, token, 91).await?)?;

    // Same revision with other content, and a stream that moves to another Character, conflict.
    // The conflict is kept once and the rest of the page counts.
    let changed = NameLock {
        active: false,
        ..lock()
    };
    let moved = NameLock {
        character_id: id(43),
        decision_revision: 9,
        active: false,
        ..lock()
    };
    let mut other = lock();
    other.sanction_stream_id[15] = 0xc2;
    let page_items = vec![changed, moved, other];
    assert_eq!(page(h, page_items.clone(), "n:3").await?, ([1, 0, 0], 2));
    assert_eq!(page(h, page_items, "n:4").await?, ([0, 1, 0], 2));
    let conflicts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_platform_name_lock_conflicts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(conflicts, 2);
    let stored: (i64, bool) = sqlx::query_as(
        "SELECT decision_revision,active FROM game_platform_name_locks \
         WHERE sanction_stream_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
    )
    .bind(LOCK.sanction_stream_id.as_slice())
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stored, (3, true));
    assert_refused(login(owner, token, 91).await?)?;

    // One stream lifted: the other one still locks. A page read after an old cursor is refused.
    let lifted = NameLock {
        decision_revision: 5,
        active: false,
        ..lock()
    };
    assert_eq!(
        h.root
            .apply_platform_stream_page(
                Some("n:1".into()),
                StreamPage::NameLocks(vec![lifted]),
                Some("n:x".into()),
            )
            .await
            .map_err(debug)?,
        PageOutcome::Superseded
    );
    assert_eq!(page(h, vec![lifted], "n:5").await?, ([1, 0, 0], 0));
    assert_refused(login(owner, token, 91).await?)?;

    // A timed lock holds until its end and not after it.
    let timed = |decision_revision, end| NameLock {
        decision_revision,
        expires_at_ms: Some(end),
        ..other
    };
    let later = timed(4, now_ms + 86_400_000);
    assert_eq!(page(h, vec![later], "n:6").await?, ([1, 0, 0], 0));
    assert!(name_locked(h).await?);
    let past = timed(5, now_ms - 1_000);
    assert_eq!(page(h, vec![past], "n:7").await?, ([1, 0, 0], 0));
    assert!(!name_locked(h).await?);
    require_entry(login(owner, token, 91).await?.0)?;
    Ok(())
}

async fn rename(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    token: &str,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    assert_eq!(page(h, vec![lock()], "n:1").await?, ([1, 0, 0], 0));
    assert_refused(login(owner, token, 91).await?)?;
    let operation = paid_rename(h, authority, 90, "Aldric Vale", ServiceCode::Ok).await?;
    let ended_by: Option<String> = sqlx::query_scalar(
        "SELECT store_operation_id::text FROM game_platform_name_locks \
         WHERE sanction_stream_id=encode($1,'hex')::uuid",
    )
    .bind(LOCK.sanction_stream_id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(ended_by, Some(operation));

    // Platform forgot the cursor: the stream starts again. A stale request restarts nothing.
    h.root
        .restart_name_lock_stream("n:0".into())
        .await
        .map_err(debug)?;
    assert_eq!(cursor(h).await?.as_deref(), Some("n:1"));
    h.root
        .restart_name_lock_stream("n:1".into())
        .await
        .map_err(debug)?;
    assert_eq!(cursor(h).await?, None);
    assert_eq!(page(h, vec![lock()], "m:1").await?, ([0, 1, 0], 0));
    assert_eq!(cursor(h).await?.as_deref(), Some("m:1"));
    require_entry(login(owner, token, 91).await?.0)?;

    // A new decision on the new name locks it.
    let again = NameLock {
        decision_revision: 4,
        ..lock()
    };
    assert_eq!(page(h, vec![again], "m:2").await?, ([1, 0, 0], 0));
    assert!(name_locked(h).await?);
    Ok(())
}
