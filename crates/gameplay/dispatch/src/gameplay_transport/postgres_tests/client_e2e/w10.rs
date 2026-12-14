use super::{
    AdmittedSession, BossEncounterPanel, ComposedFreshAdmission, Harness, Intent, TestResult,
    apply_result, id, panel_text, request, scenario, wire,
};
use oteryn_dev_client::client_runtime::raw_feature;

#[test]
fn client_e2e_w10_hazard_selection_and_locked_level_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, false, true).await
    })
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = BossEncounterPanel { selected: peer.is_selected(wire::CAPABILITY_BOSS_ENCOUNTER_V1), ..Default::default() };
        panel.fields[2] = String::from("2");
        let command = request(&mut panel, Intent::HazardSelect).ok_or("hazard level control")?;
        let refusal = raw_feature::send(&mut peer, &command).await?;
        assert_eq!(refusal.status, raw_feature::CommandStatus::Rejected);
        assert!(!apply_result(&mut panel, &refusal));
        assert_eq!(panel.feedback, Some("The server refused the boss status query"));
        assert!(panel.hazard.is_none());

        let command = request(&mut panel, Intent::HazardQuery).ok_or("hazard read control")?;
        let result = raw_feature::send(&mut peer, &command).await?;
        assert_eq!(result.status, raw_feature::CommandStatus::Accepted);
        assert!(apply_result(&mut panel, &result));
        assert_eq!(panel.hazard, Some((1, 1)));
        assert!(panel_text(&panel).contains("Hazard: 1 | Unlocked: 1"));
        let row: (i16, i16) = sqlx::query_as("SELECT unlocked,selected FROM game_character_hazard WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row, (1, 1));
        Ok(())
    }).await?;
    Ok(())
}
