use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::task_board::TaskBoardReply;
use oteryn_protocol_oteryn::task_board as wire;

#[test]
fn task_board_rejects_invalid_ingress_without_creating_board_or_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p04-ingress", || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "p04_ingress", true, false).await?;
            let result = async {
                prepare_current_session(&harness).await?;
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let mut owner = deps.owner(&harness, &authority);
                let mut admitted = deps.admitted;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[1, wire::CAPABILITY_TASK_BOARD_V1],
                )
                .ok_or("Task Board capabilities")?;
                let current = FreshAdmissionStore::from_root(harness.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                assert!(admitted.item_fence.is_some());
                assert!(owner.shared_task_board_catalogue().is_none());

                let reroll = wire::full::encode_request(&wire::full::Request {
                    action: 11,
                    selection: 0,
                    race: String::new(),
                })
                .map_err(debug)?;
                let query =
                    wire::full::encode_request(&wire::full::Request::query()).map_err(debug)?;
                let claim = wire::full::encode_request(&wire::full::Request {
                    action: wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN,
                    selection: 0,
                    race: String::new(),
                })
                .map_err(debug)?;
                let no_fence = crate::gameplay_transport::connection::AdmittedSession {
                    item_fence: None,
                    ..admitted
                };
                let durable_counts = || {
                    sqlx::query_as::<_, (i64, i64)>(
                        "SELECT (SELECT count(*) FROM game_character_task_boards), \
                            (SELECT count(*) FROM game_task_board_receipts)",
                    )
                };
                assert_eq!(durable_counts().fetch_one(&harness.pool).await?, (0, 0));
                assert!(
                    matches!(
                        owner
                            .task_board_wire(admitted, 1, wire::COMMAND_TYPE_TASK_BOARD, &reroll)
                            .await,
                        TaskBoardReply::Rejected,
                    ),
                    "missing catalogue"
                );
                assert_eq!(durable_counts().fetch_one(&harness.pool).await?, (0, 0));

                let lowered =
                    oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                        .map_err(debug)?;
                owner.quest_catalogue = Some(std::sync::Arc::new(
                    oteryn_gameplay_quests::quest::task_board::extend(lowered.catalogue()).map_err(debug)?,
                ));
                assert!(
                    owner.shared_task_board_catalogue().is_some(),
                    "guard rows require a valid catalogue"
                );
                let with_capability = |capability| -> TestResult<_> {
                    let mut session = admitted;
                    session.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[1, wire::CAPABILITY_TASK_BOARD_V1, capability],
                    )
                    .ok_or("Task Board capability control")?;
                    Ok(session)
                };
                for (index, (label, session, kind, payload)) in [
                    (
                        "unknown action",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &[8, 127, 16, 0, 26, 0][..],
                    ),
                    (
                        "fourth bounty offer",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &[8, 8, 16, 3, 26, 0],
                    ),
                    (
                        "sixth preferred list slot",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &[8, 13, 16, 5, 26, 0],
                    ),
                    (
                        "unrelated command kind",
                        admitted,
                        u32::MAX,
                        reroll.as_slice(),
                    ),
                    (
                        "daily claim on board command",
                        with_capability(wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1)?,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        claim.as_slice(),
                    ),
                    (
                        "missing daily capability",
                        admitted,
                        wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                        claim.as_slice(),
                    ),
                    (
                        "reroll on weekly results command",
                        with_capability(wire::full::CAPABILITY_WEEKLY_RESULTS_V1)?,
                        wire::full::COMMAND_WEEKLY_RESULTS,
                        reroll.as_slice(),
                    ),
                    (
                        "missing weekly results capability",
                        admitted,
                        wire::full::COMMAND_WEEKLY_RESULTS,
                        query.as_slice(),
                    ),
                    (
                        "missing item fence",
                        no_fence,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        reroll.as_slice(),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let reply = owner
                        .task_board_wire(session, u64::try_from(index)? + 2, kind, payload)
                        .await;
                    assert!(
                        matches!(reply, TaskBoardReply::Rejected),
                        "{label}: {reply:?}"
                    );
                    assert_eq!(
                        durable_counts().fetch_one(&harness.pool).await?,
                        (0, 0),
                        "{label}"
                    );
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            }
            .await;
            harness.cleanup().await?;
            result?;
            println!(
                "POSTGRES_CASE_COMPLETED task_board_rejects_invalid_ingress_without_creating_board_or_receipt"
            );
            Ok(())
        })
    })
}
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::task_board::TaskBoardReply;
use oteryn_protocol_oteryn::task_board as wire;

#[test]
fn task_board_rejects_invalid_ingress_without_creating_board_or_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p04-ingress", || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "p04_ingress", true, false).await?;
            let result = async {
                prepare_current_session(&harness).await?;
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let owner = deps.owner(&harness, &authority);
                let mut admitted = deps.admitted;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[1, wire::CAPABILITY_TASK_BOARD_V1],
                )
                .ok_or("Task Board capabilities")?;
                let current = FreshAdmissionStore::from_root(harness.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                assert!(admitted.item_fence.is_some());
                assert!(owner.shared_task_board_catalogue().is_none());

                let reroll = wire::full::encode_request(&wire::full::Request {
                    action: 11,
                    selection: 0,
                    race: String::new(),
                })
                .map_err(debug)?;
                let query =
                    wire::full::encode_request(&wire::full::Request::query()).map_err(debug)?;
                let claim = wire::full::encode_request(&wire::full::Request {
                    action: wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN,
                    selection: 0,
                    race: String::new(),
                })
                .map_err(debug)?;
                let no_fence = crate::gameplay_transport::connection::AdmittedSession {
                    item_fence: None,
                    ..admitted
                };
                let durable_counts = || {
                    sqlx::query_as::<_, (i64, i64)>(
                        "SELECT (SELECT count(*) FROM game_character_task_boards), \
                            (SELECT count(*) FROM game_task_board_receipts)",
                    )
                };
                assert_eq!(durable_counts().fetch_one(&harness.pool).await?, (0, 0));
                for (index, (label, session, kind, payload)) in [
                    (
                        "unknown action",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &[8, 127, 16, 0, 26, 0][..],
                    ),
                    (
                        "fourth bounty offer",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &[8, 8, 16, 3, 26, 0],
                    ),
                    (
                        "sixth preferred list slot",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &[8, 13, 16, 5, 26, 0],
                    ),
                    (
                        "unrelated command kind",
                        admitted,
                        u32::MAX,
                        reroll.as_slice(),
                    ),
                    (
                        "daily claim on board command",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        claim.as_slice(),
                    ),
                    (
                        "missing daily capability",
                        admitted,
                        wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                        claim.as_slice(),
                    ),
                    (
                        "reroll on weekly results command",
                        admitted,
                        wire::full::COMMAND_WEEKLY_RESULTS,
                        reroll.as_slice(),
                    ),
                    (
                        "missing weekly results capability",
                        admitted,
                        wire::full::COMMAND_WEEKLY_RESULTS,
                        query.as_slice(),
                    ),
                    (
                        "missing item fence",
                        no_fence,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        reroll.as_slice(),
                    ),
                    (
                        "missing catalogue",
                        admitted,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        reroll.as_slice(),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let reply = owner
                        .task_board_wire(session, u64::try_from(index)? + 1, kind, payload)
                        .await;
                    assert!(
                        matches!(reply, TaskBoardReply::Rejected),
                        "{label}: {reply:?}"
                    );
                    assert_eq!(
                        durable_counts().fetch_one(&harness.pool).await?,
                        (0, 0),
                        "{label}"
                    );
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            }
            .await;
            harness.cleanup().await?;
            result?;
            println!(
                "POSTGRES_CASE_COMPLETED task_board_rejects_invalid_ingress_without_creating_board_or_receipt"
            );
            Ok(())
        })
    })
}
