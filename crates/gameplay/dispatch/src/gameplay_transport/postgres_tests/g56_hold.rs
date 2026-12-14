use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::preadmission_fixtures::FrozenAdmissionClock;
use crate::native_admission_source::character_commands::{Decision, Input, PendingDeletionCancel};
use crate::native_admission_source::character_services_v2::CharacterCommandIntentV2;
use serde_json::{Value, json};

const SOURCE: &str = "oteryn:character-authority:primary";
const SCHEDULE: &[u8] =
    include_bytes!("../../../../../../docs/contracts/fixtures/character-services-v2/schedule.json");
const CANCEL: &[u8] =
    include_bytes!("../../../../../../docs/contracts/fixtures/character-services-v2/cancel.json");

#[test]
fn g56_hold_restore_cancel_lost_does_not_finalize() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!(
            "POSTGRES_CASE_SKIPPED {}: OTERYN_TEST_POSTGRES_ADMIN_URL is absent",
            module_path!()
        );
        return Ok(());
    }
    super::journal_watchdog::run("g56-hold", |stage| {
        run(async move |admin| {
            let h = Harness::create_appearance(admin, "g56_hold").await?;
            let result = exercise_hold(&h, &stage).await;
            stage.set("cleanup");
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

async fn exercise_hold(h: &Harness, stage: &super::journal_watchdog::Stage) -> TestResult {
    stage.set("schedule deletion in generation 1");
    let now: i64 = sqlx::query_scalar("SELECT game_character_service_now()")
        .fetch_one(&h.pool)
        .await?;
    let _clock = FrozenAdmissionClock::install(h, now).await?;
    sqlx::query(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public
         AS 'SELECT value FROM preadm_clock.instant WHERE singleton'",
    )
    .execute(&h.pool)
    .await?;
    let source = RecoverySource::start_at(h, Some(now.try_into()?)).await?;
    let (account, character, revision): (String, String, String) = sqlx::query_as(
        "SELECT account_id::text,character_id::text,character_revision::text
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    source
        .evidence
        .refresh_account(&h.root, &h.node, &account)
        .await
        .map_err(debug)?;
    let issued_at = {
        let seal = h.recovery.seal_current().map_err(debug)?;
        assert_eq!(seal.record().recovery_generation, 1);
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        super::journal_inventory::runtime_role(&h.root).await?;
        let (operation, source_revision, raw) =
            intent(SCHEDULE, &account, &character, &revision, now)?;
        let decision = h
            .root
            .decide_character_service(
                &authority,
                &h.node,
                SOURCE,
                ("ScheduleCharacterDeletion", &operation, source_revision),
                Input::Intent(&raw),
            )
            .await;
        assert!(
            matches!(decision, Decision::Publish { ref result_code, .. } if result_code == "CHAR_CMD_OK"),
            "{decision:?}"
        );
        seal.record().issued_at + 1
    };

    stage.set("restore generation 2 with a due deletion");
    let (deadline, deletion_operation, pending_revision): (i64, String, String) = sqlx::query_as(
        "SELECT d.effective_at,d.operation_id::text,r.character_revision::text
         FROM game_character_service_deletions d
         JOIN game_character_roots r USING (character_id) WHERE d.character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&h.pool)
    .await?;
    let transition = h
        .recovery
        .begin_recovery(1, id(181), issued_at)
        .map_err(debug)?;
    let recovery_writer = h.independent_root()?;
    assert!(recovery_writer.maintain_ready_once().await?);
    recovery_writer
        .reconcile_character_recovery(&transition)
        .await
        .map_err(debug)?;
    drop(recovery_writer);
    drop(transition);
    sqlx::query("UPDATE preadm_clock.instant SET value=$1")
        .bind(deadline + 1)
        .execute(&h.pool)
        .await?;
    super::HOST_NOW.set(Some(deadline + 1));
    source.clock.store(
        (deadline + 1).try_into()?,
        std::sync::atomic::Ordering::SeqCst,
    );
    source
        .evidence
        .refresh_account(&h.root, &h.node, &account)
        .await
        .map_err(debug)?;

    let seal = h.recovery.seal_current().map_err(debug)?;
    assert_eq!(seal.record().recovery_generation, 2);
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (operation, source_revision, raw) = intent(
        CANCEL,
        &account,
        &character,
        &pending_revision,
        deadline - 1,
    )?;

    // The worker's sweep still lists this cancel as undecided at the deadline.
    stage.set("pending cancel holds finalization after restore");
    let scanned_at = h
        .root
        .character_service_scan_time()
        .await
        .map_err(debug)?
        .ok_or("the due deletion must give the sweep a cutoff")?;
    assert!(scanned_at >= deadline, "{scanned_at} < {deadline}");
    let pending = PendingDeletionCancel {
        account_id: account.clone(),
        character_id: character.clone(),
        deletion_operation_id: deletion_operation.clone(),
        expected_character_revision: pending_revision.clone(),
        issued_at: (deadline - 1).try_into()?,
        expires_at: (deadline - 1 + 300).try_into()?,
    };
    let finalized = h
        .root
        .finalize_character_service_deletion(&authority, &h.node, scanned_at, &[pending])
        .await
        .map_err(debug)?;
    let (lifecycle, finalized_at, finalize_exists): (i16, Option<i64>, bool) = sqlx::query_as(
        "SELECT r.lifecycle,d.finalized_at,EXISTS (
             SELECT 1 FROM game_character_service_changes c
             WHERE c.character_id=r.character_id AND c.purpose='FINALIZE'
         ) FROM game_character_roots r JOIN game_character_service_deletions d USING (character_id)
         WHERE r.character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        (finalized, lifecycle, finalized_at, finalize_exists),
        (false, 3, None, false)
    );

    // After restore the cancel stays decidable; its issue time is before the deadline.
    stage.set("cancel decided after restore");
    let decision = h
        .root
        .decide_character_service(
            &authority,
            &h.node,
            SOURCE,
            ("CancelCharacterDeletion", &operation, source_revision),
            Input::Intent(&raw),
        )
        .await;
    assert!(
        matches!(decision, Decision::Publish { ref result_code, .. } if result_code == "CHAR_CMD_OK"),
        "{decision:?}"
    );

    stage.set("finalization after the honoured cancel");
    assert_eq!(
        h.root.character_service_scan_time().await.map_err(debug)?,
        None
    );
    let finalized = h
        .root
        .finalize_character_service_deletion(&authority, &h.node, scanned_at, &[])
        .await
        .map_err(debug)?;
    let (lifecycle, schedule_exists, finalize_exists, cancel_exists): (i16, bool, bool, bool) =
        sqlx::query_as(
            "SELECT r.lifecycle,
                    EXISTS (SELECT 1 FROM game_character_service_deletions d
                            WHERE d.character_id=r.character_id),
                    EXISTS (SELECT 1 FROM game_character_service_changes c
                            WHERE c.character_id=r.character_id AND c.purpose='FINALIZE'),
                    EXISTS (SELECT 1 FROM game_character_service_changes c
                            WHERE c.character_id=r.character_id AND c.purpose='CANCEL')
             FROM game_character_roots r WHERE r.character_id=$1::uuid",
        )
        .bind(&character)
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        (
            finalized,
            lifecycle,
            schedule_exists,
            finalize_exists,
            cancel_exists
        ),
        (false, 1, false, false, true)
    );
    eprintln!("PG_ASSERT g56_hold_restore_cancel_lost_does_not_finalize ok");
    Ok(())
}

fn intent(
    fixture: &[u8],
    account: &str,
    character: &str,
    revision: &str,
    now: i64,
) -> TestResult<(String, u64, Vec<u8>)> {
    let mut fields: serde_json::Map<String, Value> = serde_json::from_slice(fixture)?;
    let operation = fields["operation_id"]
        .as_str()
        .ok_or("fixture operation ID")?
        .to_owned();
    let source_revision = fields["source_revision"]
        .as_str()
        .ok_or("fixture source revision")?
        .parse()?;
    fields.insert("account_id".into(), json!(account));
    fields.insert("character_id".into(), json!(character));
    fields.insert("expected_character_revision".into(), json!(revision));
    fields.insert("issued_at_source".into(), json!(now.to_string()));
    fields.insert("expires_at_source".into(), json!((now + 300).to_string()));
    // The contract requires this field order in the encoded intent.
    let ordered_fields = [
        "contract_version",
        "command",
        "variant",
        "issuer_authority",
        "issuer_decision_id",
        "source_revision",
        "operation_id",
        "character_id",
        "account_id",
        "expected_character_revision",
        "deletion_operation_id",
        "issued_at_source",
        "expires_at_source",
        "audience",
    ]
    .into_iter()
    .filter_map(|key| fields.remove(key).map(|value| (key.to_owned(), value)))
    .collect();
    let raw = CharacterCommandIntentV2::from_fields(ordered_fields)
        .and_then(|value| value.encode())
        .map_err(debug)?;
    Ok((operation, source_revision, raw))
}
