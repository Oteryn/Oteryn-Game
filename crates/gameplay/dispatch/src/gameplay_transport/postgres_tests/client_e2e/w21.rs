use super::{AdmittedSession, BOSS, ComposedFreshAdmission, Harness, TestResult, scenario, wire};
use oteryn_client_ui::boss_difficulty::{
    BossDifficultyPanel, Intent, apply_result, panel_text, request,
};
use oteryn_dev_client::client_runtime::raw_feature;

#[test]
fn client_e2e_w21_difficulty_draft_and_profile_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(true).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "boss difficulty client E2E panicked")??;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    sqlx::query("INSERT INTO game_boss_room_catalogue(boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,room_template_key,reward_key,enabled) VALUES($1,'fixture-v1','oteryn:creature.fixture',1,1,1,1,1,'[]','oteryn:room.fixture','oteryn:reward.fixture',true)")
        .bind(BOSS).execute(&h.pool).await?;
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = BossDifficultyPanel {
            selected: peer.is_selected(wire::CAPABILITY_BOSS_DIFFICULTY_V1),
            boss_key: BOSS.into(),
            ..Default::default()
        };
        for (intent, difficulty) in [(Intent::Open, 0), (Intent::Preview, 5), (Intent::Start, 5)] {
            panel.difficulty = difficulty;
            let command = request(&mut panel, intent).ok_or("difficulty control")?;
            let reply = raw_feature::send(&mut peer, &command).await?;
            assert_eq!(reply.status, raw_feature::CommandStatus::Accepted);
            assert!(apply_result(&mut panel, &reply));
            assert!(!panel.pending);
            assert_eq!(panel.difficulty, difficulty);
            assert!(panel_text(&panel).contains(&format!("Selected difficulty: {difficulty}")));
            assert_eq!(panel.feedback, (intent == Intent::Start).then_some(
                "Your character has no accepted boss difficulty profile"
            ));
            let context = panel.context.ok_or("visible draft")?;
            let row: (Vec<u8>, i16, bool) = sqlx::query_as(
                "SELECT uuid_send(context_id),selected_difficulty,closed FROM game_boss_difficulty_contexts WHERE boss_key=$1",
            ).bind(BOSS).fetch_one(&h.pool).await?;
            assert_eq!(row, (context.to_vec(), difficulty as i16, false));
        }
        let activities: i64 = sqlx::query_scalar("SELECT count(*) FROM game_boss_room_activities WHERE boss_key=$1")
            .bind(BOSS).fetch_one(&h.pool).await?;
        assert_eq!(activities, 0);
        Ok(())
    }).await?;
    Ok(())
}
