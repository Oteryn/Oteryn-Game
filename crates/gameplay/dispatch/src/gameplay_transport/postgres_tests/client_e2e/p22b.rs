use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime::CommandStatus};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::cyclopedia_tracker::{CyclopediaTrackerPanel, tracker_rows};

const BOSS: &str = "oteryn:creature.ferumbras";

#[test]
fn client_e2e_p22b_bosstiary_kill_gate() -> TestResult {
    support::scenario(support::Case::P22b)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let character = admitted.item_fence.ok_or("character fence")?.character_id;
    support::with_step_peer(owner, admitted, async |mut session| {
            let mut panel = CyclopediaTrackerPanel { selected: true, boss: true, ..Default::default() };
            support::tracker_add(&mut session, &mut panel, BOSS, CommandStatus::Rejected).await?;
            assert_eq!(panel.feedback, Some("The server refused the tracker action"));
            assert!(tracker_rows(&panel, true).is_empty());
            assert!(support::tracked_keys(h, 2).await?.is_empty());

            sqlx::query("INSERT INTO game_character_bosstiary_progress (character_id,boss_key,kill_count) VALUES (encode($1,'hex')::uuid,$2,1)")
                .bind(character.as_bytes().as_slice()).bind(BOSS).execute(&h.pool).await?;
            support::tracker_add(&mut session, &mut panel, BOSS, CommandStatus::Accepted).await?;
            let rows = tracker_rows(&panel, true);
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].creature_key.as_str(), rows[0].kill_count), (BOSS, 1));
            assert_eq!(panel.feedback, None);
            assert_eq!(support::tracked_keys(h, 2).await?, [BOSS]);
            Ok(())
        }).await
}
