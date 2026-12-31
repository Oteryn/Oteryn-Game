//! A player in an activity (a boss room) has an Instance fence that names no House. The
//! appearance projection of the entry reads the durable look under the activity's own fence.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use crate::durability::character_appearance::{
    AppearancePredecessor, AppearancePredecessorState, AppearanceWriteError,
};
use crate::foundation::RuntimeScopeRefV1;

#[test]
fn a_player_in_an_activity_keeps_a_readable_appearance_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "activity_appearance", true, false).await?;
        let result = case(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn case(h: &Harness) -> TestResult {
    let entered = super::activity_runtime_fixtures::enter_fixture(h).await?;
    let character = *entered.fence.character_id.as_bytes();
    // Opening proves the creation receipts, which know nothing of the rows prepared below.
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    // The activity fixture has no progression row and no creation sex.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_roots SET sex=1 WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_character_progression_state SELECT character_id,character_revision,50,1000,profile_revision,ruleset_revision,content_revision,'simulation-1','evidence-1','declaration-1','policy-1','reward-1' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let fence = h
        .root
        .read_current_gameplay_fence(&authority, entered.fence.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("activity gameplay fence")?;
    assert_eq!(fence.runtime_scope, entered.receipt.destination_scope);
    let RuntimeScopeRefV1::Channel { channel_id, .. } =
        entered.request.participants[0].source.runtime_scope
    else {
        return Err("activity origin Channel".into());
    };
    let origin = *channel_id.as_bytes();

    let look = h
        .root
        .read_current_house_character_appearance_state(
            &authority,
            &h.node,
            fence,
            origin,
            Vec::new(),
        )
        .await
        .map_err(debug)?;
    assert_eq!(look.sex, crate::domain::appearance::Sex::Female);
    // The outfit window and the mount read the same state without a House origin.
    let own = h
        .root
        .read_current_character_appearance_state(&authority, &h.node, fence, Vec::new())
        .await
        .map_err(debug)?;
    assert_eq!(own, look);
    let predecessor = |fence| AppearancePredecessor {
        session: entered.fence.game_session_id,
        reconnectable: false,
        fence: Some(fence),
        state: AppearancePredecessorState::Visible,
    };
    h.root
        .validate_appearance_projection(&authority, &h.node, Some(origin), vec![predecessor(fence)])
        .await
        .map_err(debug)?;

    // An activity of another ownership generation still proves nothing.
    let mut stale = fence;
    stale.scope_ownership_generation = crate::foundation::ScopeOwnershipGeneration::new(
        fence.scope_ownership_generation.get() + 1,
    )
    .map_err(debug)?;
    let refused = h
        .root
        .read_current_house_character_appearance_state(
            &authority,
            &h.node,
            stale,
            origin,
            Vec::new(),
        )
        .await;
    assert!(
        matches!(refused, Err(AppearanceWriteError::Fence(_))),
        "{refused:?}"
    );
    Ok(())
}
