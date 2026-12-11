use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::rest_status::{self as ui, RestStatusPanel};

#[test]
fn client_e2e_p10_resting_area_bonuses() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P10)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("resting actor")?;
    let fence = admitted.item_fence.ok_or("resting fence")?;
    let mut tx = h.pool.begin().await?;
    // The published epoch is already a daily claim window. Seed the streak on that window.
    let seeded = sqlx::query("INSERT INTO game_character_daily_rewards(character_id,world_id,lane_day,streak,last_claim_epoch,last_claim_day) SELECT encode($1,'hex')::uuid,world_id,2,7,reset_epoch,reset_day FROM game_world_reset_history WHERE world_id=encode($2,'hex')::uuid ORDER BY reset_epoch DESC LIMIT 1")
        .bind(fence.character_id.as_bytes().as_slice()).bind(admitted.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    assert_eq!(seeded.rows_affected(), 1);
    sqlx::query("INSERT INTO game_character_daily_reward_claims(character_id,world_id,reset_epoch,reset_day,transaction_id,request_binding,lane_day,streak_before,streak_after,jokers_spent,premium) SELECT character_id,world_id,last_claim_epoch,last_claim_day,encode($1,'hex')::uuid,$2,1,6,7,0,false FROM game_character_daily_rewards WHERE character_id=encode($3,'hex')::uuid")
        .bind(id(91).as_slice()).bind([3_u8;32].as_slice()).bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let streak = h
        .root
        .read_daily_reward_streak(owner.character, fence.character_id, admitted.world_id)
        .await
        .map_err(debug)?;
    assert_eq!(streak, 7);
    owner
        .states
        .resting_areas
        .install(admitted.game_session_id, actor, streak);

    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = RestStatusPanel {
            selected: true,
            ..Default::default()
        };
        let payload = ui::request(&mut panel).ok_or("rest status query")?;
        let mut command = client::raw_feature::FeatureCommand {
            capability: ui::CAPABILITY_REST_STATUS_V1,
            kind: ui::COMMAND_TYPE_REST_STATUS_QUERY,
            payload,
        };
        let result = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(result.status, client::CommandStatus::Accepted);
        assert!(panel.finish(true, &result.payload));
        let state = panel.snapshot.ok_or("rest status panel snapshot")?;
        assert!(state.inside_resting_area);
        assert_eq!(
            (
                state.streak,
                state.health_multiplier,
                state.mana_multiplier,
                state.stamina,
                state.soul
            ),
            (7, 1, 1, false, false)
        );

        command.payload.push(0);
        let refused = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(refused.status, client::CommandStatus::Rejected);
        assert!(!panel.finish(false, &refused.payload));
        assert!(panel.snapshot.is_none());
        assert_eq!(
            panel.error,
            Some("Rest status could not be refreshed. Try Refresh.")
        );
        assert_eq!(
            support::count(h, "SELECT streak::bigint FROM game_character_daily_rewards").await?,
            7
        );
        Ok(())
    })
    .await
}
