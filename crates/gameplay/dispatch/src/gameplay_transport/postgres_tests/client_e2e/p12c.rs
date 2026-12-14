use super::super::fixture::{Harness, id, pvp_source_death_fixture};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use client::cyclopedia_character::{CharacterTab, KillStatus};
use oteryn_client_ui::cyclopedia_character::{
    self as ui, CyclopediaCharacterPanel, Intent, PreparedRequest,
};

#[test]
fn client_e2e_p12c_private_kill_history() -> TestResult {
    support::scenario(support::Case::P12c)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
    let at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM now())*1000)::bigint - 10000")
            .fetch_one(&h.pool)
            .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_unjustified_points(character_id,death_occurrence_id,victim_character_id,points_milli,committed_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1000,timestamptz 'epoch' + $4::bigint * interval '1 millisecond')")
        .bind(id(41).as_slice()).bind(id(80).as_slice()).bind(id(60).as_slice()).bind(at)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    let victim: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(60).as_slice())
    .fetch_one(&h.pool)
    .await?;

    support::with_step_peer(owner, admitted, async |mut session| {
        for (target, status) in [
            (None, client::CommandStatus::Accepted),
            (Some(id(60)), client::CommandStatus::Rejected),
        ] {
            let mut panel = CyclopediaCharacterPanel {
                selected: true,
                tab: CharacterTab::RecentPvpKills,
                ..Default::default()
            };
            panel.change_target(target);
            let request =
                PreparedRequest::character(&panel, Intent::SelectTab(CharacterTab::RecentPvpKills))
                    .ok_or("kill history query")?;
            request.mark_pending(&mut panel);
            let result = client::raw_feature::send(&mut session, request.command()).await?;
            assert_eq!(result.status, status);
            request.apply_reply(&mut panel, None, &result, false);
            let rows = ui::history_rows(&panel);
            if target.is_some() {
                assert!(rows.is_empty());
                assert_eq!(
                    panel.feedback,
                    Some("The server refused the character query")
                );
            } else {
                assert_eq!(rows.len(), 1);
                assert_eq!(
                    (rows[0].at, rows[0].status),
                    (at, Some(KillStatus::Unjustified))
                );
                assert_eq!(rows[0].description, format!("Killed {victim}."));
            }
        }
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_character_unjustified_points").await?,
            1
        );
        Ok(())
    })
    .await
}
