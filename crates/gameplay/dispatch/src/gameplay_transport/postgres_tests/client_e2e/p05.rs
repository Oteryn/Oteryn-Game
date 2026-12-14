use super::super::fixture::{Harness, id};
use super::TestResult;
use super::support;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::task_board::{FullIntent, TaskBoardPanel, TaskBoardStatus};
use oteryn_gameplay_quests::quest::task_board;

#[test]
fn client_e2e_p05_talisman_upgrade() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P05)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = TaskBoardPanel { selected: true, ..Default::default() };
        // Establish a committed quest revision before seeding previously earned points.
        assert!(support::task_board(&mut session, &mut panel, FullIntent::StartWeekly(0)).await?);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let seeded = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,5,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
            .bind(id(41).as_slice()).bind(task_board::BOUNTY_POINTS).bind(task_board::QUEST)
            .execute(&mut *tx).await?;
        assert_eq!(seeded.rows_affected(), 1);
        tx.commit().await?;
        owner.refresh_quest_session(admitted.game_session_id, false).await;

        assert!(support::task_board(&mut session, &mut panel, FullIntent::UpgradeTalisman(0)).await?);
        let reply = panel.weekly.as_ref().ok_or("talisman panel")?;
        assert_eq!((reply.bounty_points, reply.talisman[0].level, reply.talisman[0].next_cost), (0, 1, 17));

        assert!(!support::task_board(&mut session, &mut panel, FullIntent::UpgradeTalisman(0)).await?);
        assert!(matches!(panel.status, TaskBoardStatus::Refused { code: Some(4), .. }));
        let reply = panel.weekly.as_ref().ok_or("retained talisman panel")?;
        assert_eq!((reply.bounty_points, reply.talisman[0].level), (0, 1));
        let stored: (i64, i64) = sqlx::query_as("SELECT max(value) FILTER (WHERE track_key=$1), max(value) FILTER (WHERE track_key=$2) FROM game_character_quest_tracks WHERE character_id=encode($3,'hex')::uuid")
            .bind(task_board::BOUNTY_POINTS).bind(task_board::TALISMAN_DAMAGE).bind(id(41).as_slice())
            .fetch_one(&h.pool).await?;
        assert_eq!(stored, (0, 1));
        Ok(())
    }).await
}
