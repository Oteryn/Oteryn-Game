//! The Highscores panel shows the persisted rank and handles an invalid query refusal.
use super::super::fixture::{Harness, debug, id};
use super::super::highscores_world_fixtures::snapshot;
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::raw_feature::{self, FeatureCommand};
use oteryn_client_ui::highscores::{Action, HighscoresPanel, apply_result, request};

#[test]
fn highscores_panel_shows_durable_rank_and_query_refusal_postgres() -> TestResult {
    support::scenario(Case::S11)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let head = snapshot(&h.pool, admitted.world_id, 1, &id(41), 51).await?;
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let mut panel = HighscoresPanel::default();
            panel.selected = true;
            let request = |panel: &mut HighscoresPanel| {
                request(panel, Action::Refresh)
                    .map(|command| FeatureCommand {
                        capability: command.capability,
                        kind: command.command_type,
                        payload: command.payload,
                    })
                    .ok_or("highscores refresh")
            };
            let reply = raw_feature::send(&mut client, &request(&mut panel)?).await?;
            apply_result(&mut panel, &reply);
            let score = panel.reply.as_ref().ok_or("highscores page")?;
            assert_eq!(
                (score.snapshot_id, score.rows.len(), score.own_page),
                (head, 50, Some(2))
            );
            let own = score.own_row.as_ref().ok_or("own rank")?;
            assert_eq!((own.name.as_str(), own.rank), ("Own Knight", 1500));
            let mut invalid = request(&mut panel)?;
            invalid.payload.clear();
            let reply = raw_feature::send(&mut client, &invalid).await?;
            apply_result(&mut panel, &reply);
            assert_eq!(
                panel.feedback.as_deref(),
                Some("The server refused the highscores query.")
            );
            assert!(!panel.pending);
            Ok(())
        },
    )
    .await?;
    let row: (i64, String, i64) = sqlx::query_as("SELECT h.current_snapshot_id,r.name,r.rank FROM game_world_highscore_heads h JOIN game_world_highscore_rows r ON r.snapshot_id=h.current_snapshot_id WHERE h.category=1 AND r.filter=0 AND r.position=51")
        .fetch_one(&h.pool).await?;
    assert_eq!(row, (i64::try_from(head)?, "Own Knight".into(), 1500));
    Ok(())
}
