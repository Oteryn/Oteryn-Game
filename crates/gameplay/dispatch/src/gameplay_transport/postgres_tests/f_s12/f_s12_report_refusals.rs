use super::super::fixture::{Harness, debug, run};
use super::super::store_fixtures::serve;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_fence_of,
};
use oteryn_protocol_oteryn::player_report as wire;

#[test]
fn absent_report_conversation_refuses_without_recording_a_report() -> TestResult {
    run_case(
        "absent_report_conversation_refuses_without_recording_a_report",
        false,
    )
}

#[test]
fn report_authority_failure_leaves_queue_receipts_and_rate_bucket_empty() -> TestResult {
    run_case(
        "report_authority_failure_leaves_queue_receipts_and_rate_bucket_empty",
        true,
    )
}

fn run_case(name: &'static str, fail_authority: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(fail_authority).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "report refusal scenario panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(fail_authority: bool) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_s12_report_refusals", true, false)
                .await?;
        prepare_current_session(&harness).await?;
        let deps = Dependencies::new()?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = deps.owner(&harness, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;

        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                wire::CAPABILITY_PLAYER_REPORT_V1,
                wire::CAPABILITY_RULE_VIOLATION_V1,
            ],
        )
        .ok_or("report capabilities unavailable")?;

        if fail_authority {
            sqlx::raw_sql(
                "CREATE SEQUENCE report_insert_attempts;
                 GRANT USAGE ON SEQUENCE report_insert_attempts TO oteryn_game_runtime;
                 CREATE FUNCTION reject_report_insert() RETURNS trigger LANGUAGE plpgsql AS
                 $$ BEGIN
                    PERFORM nextval('report_insert_attempts');
                    RAISE EXCEPTION 'fixture report authority failure';
                 END; $$;
                 CREATE TRIGGER reject_report_insert BEFORE INSERT ON game_player_reports
                 FOR EACH ROW EXECUTE FUNCTION reject_report_insert();",
            )
            .execute(&harness.pool)
            .await?;
            let request = wire::encode_player_report_request(&wire::PlayerReportRequest {
                kind: wire::KIND_BUG,
                category: wire::BUG_CATEGORY_MAP,
                reason: 0,
                action: 0,
                target: String::new(),
                comment: "The stairs are missing.".into(),
                map_x: 32_000,
                map_y: 31_000,
                map_floor: 7,
            })
            .map_err(debug)?;
            let replies = serve(
                &owner,
                &mut admitted,
                &[(wire::COMMAND_TYPE_PLAYER_REPORT, request)],
            )
            .await?;
            assert!(replies.is_empty(), "authority failure returned {replies:?}");
            let attempt: (i64, bool) =
                sqlx::query_as("SELECT last_value, is_called FROM report_insert_attempts")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(attempt, (1, true));
        } else {
            let command = wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION;
            let replies = serve(
                &owner,
                &mut admitted,
                &[(command, b"\x01Follow-up".to_vec()), (command, vec![2])],
            )
            .await?;
            assert_eq!(
                replies,
                vec![(CommandStatus::Rejected, b"Sorry, not possible.".to_vec()); 2],
            );
        }

        let writes: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_player_reports),
                    (SELECT count(*) FROM game_player_report_receipts),
                    (SELECT count(*) FROM game_player_report_rate_buckets)",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(writes, (0, 0, 0));
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
