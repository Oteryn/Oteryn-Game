use super::super::fixture::{Harness, id};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::boss_encounter::{self as ui, BossEncounterPanel, Intent};

const BOSS: &str = "oteryn:creature.ferumbras";

#[test]
fn client_e2e_p02_boss_points_and_slot_gate() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P02)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    sqlx::query("INSERT INTO game_character_bosstiary_progress(character_id,boss_key,kill_count,boss_points) VALUES(encode($1,'hex')::uuid,$2,3,40)")
        .bind(id(41).as_slice()).bind(BOSS).execute(&h.pool).await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = BossEncounterPanel { selected: true, ..Default::default() };
        panel.fields[0] = BOSS.into();
        // Ferumbras progress unlocks slot one. At 40 points, slot two is still locked.
        panel.fields[1] = "2".into();
        for (intent, status) in [(Intent::SlotsQuery, 0), (Intent::SlotEquip, 1)] {
            let command = ui::request(&mut panel, intent).ok_or("boss slot command")?;
            let result = client::raw_feature::send(&mut session, &command).await?;
            assert_eq!(result.status, client::CommandStatus::Accepted);
            assert!(ui::apply_result(&mut panel, &result));
            let slots = panel.slots.as_ref().ok_or("boss slots panel")?;
            assert_eq!((slots.status, slots.points, slots.unlocked), (status, 40, 0b01));
            assert!(slots.bosses.iter().all(String::is_empty));
        }
        assert!(panel.summary.contains("Locked or ineligible"));
        assert_eq!(support::count(h, "SELECT count(*) FROM game_character_boss_slots").await?, 0);
        let stored: (i64, i64) = sqlx::query_as("SELECT kill_count,boss_points::bigint FROM game_character_bosstiary_progress WHERE boss_key=$1")
            .bind(BOSS).fetch_one(&h.pool).await?;
        assert_eq!(stored, (3, 40));
        Ok(())
    }).await
}
