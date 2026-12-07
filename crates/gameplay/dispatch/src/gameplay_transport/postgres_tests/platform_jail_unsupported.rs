//! The A1 owner refuses confinement until the JAIL runtime lane is integrated.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use crate::durability::platform_streams::enforcement_wire::{
    Code, Command, EnforcementResult, Profile, RuntimeEffect, State, StreamState,
};

#[test]
fn platform_jail_refuses_fresh_stream_and_replays_receipt_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "unsupported JAIL test thread failed")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "platform_jail_unsupported", true, false)
                .await?;
        let checked: TestResult = async {
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut command = Command::parse(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../docs/contracts/fixtures/game-enforcement-wire-v1/command-apply.json"
            )))
            .ok_or("enforcement apply fixture")?;
            (command.account_id, command.character_id) = sqlx::query_as(
                "SELECT account_id::text,character_id::text FROM game_character_roots LIMIT 1",
            )
            .fetch_one(&harness.pool)
            .await?;
            command.profile = Profile::Jail;

            sqlx::query(
                "UPDATE game_platform_enforcement_configuration
                 SET enabled=true,supported_policy_revision=$1 WHERE singleton",
            )
            .bind(command.policy_revision)
            .execute(&harness.pool)
            .await?;
            let raw = command.encode().ok_or("encode JAIL command")?;
            super::maintain_ready(&harness.root).await?;
            let first = harness.root.decide_platform_enforcement(&authority, &harness.node, &raw).await?;
            let result = EnforcementResult::parse(&first).ok_or("JAIL result")?;
            assert_eq!(result.state, State::Rejected);
            assert_eq!(result.result_code, Code::Unsupported);
            assert_eq!(result.stream_state, StreamState::None);
            assert_eq!(result.runtime_effect, RuntimeEffect::None);
            assert_eq!(result.accepted_decision_revision, 0);
            super::maintain_ready(&harness.root).await?;
            let replay = harness.root.decide_platform_enforcement(&authority, &harness.node, &raw).await?;
            assert_eq!(replay, first);

            let (streams, receipts): (i64, i64) = sqlx::query_as(
                "SELECT
                    (SELECT count(*) FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid),
                    (SELECT count(*) FROM game_platform_enforcement_result_outbox WHERE operation_id=$2::uuid)",
            )
            .bind(&command.sanction_stream_id)
            .bind(&command.operation_id)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!((streams, receipts), (0, 1));
            Ok(())
        }
        .await;
        harness.cleanup().await?;
        checked
    })
}
