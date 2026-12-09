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
fn report_reason_and_utf8_byte_limits_are_enforced_at_the_admitted_route() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "report boundary scenario panicked")??;
    println!(
        "POSTGRES_CASE_COMPLETED report_reason_and_utf8_byte_limits_are_enforced_at_the_admitted_route"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_s12_report_limits", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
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
            &[wire::CAPABILITY_PLAYER_REPORT_V1],
        )
        .ok_or("report capability")?;

        // Crystal 201189f8 data/events/scripts/player.lua:417-420 preserves
        // the selected type and reason in the filed report. Oteryn's protocol
        // contract player_report_v1.proto:7,14 pins the accepted ordinals and byte limit.
        let mut report = wire::PlayerReportRequest {
            kind: wire::KIND_RULE_VIOLATION,
            category: 0,
            reason: 20,
            action: 2,
            target: "Reported Player".into(),
            comment: "ó".repeat(512),
            map_x: 0,
            map_y: 0,
            map_floor: 0,
        };
        let accepted = wire::encode_player_report_request(&report).map_err(debug)?;
        let comment_start = accepted
            .windows(3)
            .position(|bytes| bytes == [0x32, 0x80, 0x08])
            .ok_or("1024-byte comment field")?
            + 3;
        let mut overlong = accepted.clone();
        overlong[comment_start - 2] = 0x81;
        overlong.insert(comment_start, b'x');
        report.reason = 21;
        let bad_reason = wire::encode_player_report_request(&report).map_err(debug)?;
        let kind = wire::COMMAND_TYPE_PLAYER_REPORT;
        let replies = serve(
            &owner,
            &mut admitted,
            &[(kind, accepted), (kind, bad_reason), (kind, overlong)],
        )
        .await?;
        let [(first, receipt), (second, refusal), (third, empty)] = replies.as_slice() else {
            return Err(format!("expected three report replies, got {replies:?}").into());
        };
        assert_eq!(
            (*first, *second, *third),
            (
                CommandStatus::Accepted,
                CommandStatus::Accepted,
                CommandStatus::Rejected
            )
        );
        let receipt = wire::decode_player_report_reply(receipt).map_err(debug)?;
        assert_eq!(
            (receipt.code, receipt.wait_seconds),
            (wire::PlayerReportCode::Accepted, 0)
        );
        assert_eq!(
            wire::decode_player_report_reply(refusal).map_err(debug)?,
            wire::PlayerReportReply {
                code: wire::PlayerReportCode::Invalid,
                report: 0,
                wait_seconds: 0
            }
        );
        assert!(empty.is_empty());
        let queue: Vec<(i64, i16, i16, String)> = sqlx::query_as(
            "SELECT report_no, reason, action, comment FROM game_player_reports ORDER BY report_no LIMIT 2",
        ).fetch_all(&harness.pool).await?;
        assert_eq!(
            queue,
            [(i64::try_from(receipt.report)?, 20, 2, report.comment)]
        );
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_report_receipts")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(receipts, 2);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
