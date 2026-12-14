use super::super::fixture::Harness;
use super::TestResult;
use super::support;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::task_board::{FullIntent, TaskBoardPanel, TaskBoardStatus};

#[test]
fn client_e2e_p04_weekly_board_start() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P04)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = TaskBoardPanel {
            selected: true,
            ..Default::default()
        };
        assert!(support::task_board(&mut session, &mut panel, FullIntent::StartWeekly(0)).await?);
        let weekly = panel.weekly.as_ref().ok_or("weekly board")?.weekly.clone();
        assert!(weekly.started);
        assert_eq!(weekly.difficulty, 0);
        let stored: serde_json::Value =
            sqlx::query_scalar("SELECT body FROM game_character_task_boards")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(stored["weekly"]["any_required"], 1000);

        assert!(!support::task_board(&mut session, &mut panel, FullIntent::StartWeekly(0)).await?);
        assert!(matches!(
            panel.status,
            TaskBoardStatus::Refused { code: Some(2), .. }
        ));
        assert_eq!(
            panel.weekly.as_ref().ok_or("retained board")?.weekly,
            weekly
        );
        let after: serde_json::Value =
            sqlx::query_scalar("SELECT body FROM game_character_task_boards")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(after, stored);
        Ok(())
    })
    .await
}
