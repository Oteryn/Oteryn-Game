use super::{
    Case, ComposedFreshAdmission, DROME_CUBE_KEY, Duration, ExactActorRef, GameSessionId, Harness,
    ItemDefinitionIndex, TestResult, WireOwner, cases, id, reward, reward_index, scenario,
    source_quantity,
};
use oteryn_dev_client::client_runtime::world_interaction::{self, Action, Command, Target};
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w09_drome_cube_reward_and_full_backpack_refusal() -> TestResult {
    scenario(Case::Client)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    let admitted = cases::admitted(owner, actor, session)?;
    let definition = |key| index.definition_ref("Item", key, index.revision(key)?);
    let cube = definition(DROME_CUBE_KEY).ok_or("cube definition")?;
    let selected = reward_index(id(110), 1)
        .and_then(reward)
        .ok_or("cube reward")?;
    let granted = definition(selected.production_key()).ok_or("reward definition")?;
    let notice = cases::reward_notice(owner, selected)?;
    super::fixture::fill_main_backpack(h, index, true).await?;
    let owner = WireOwner(owner, false);
    super::super::source_boss_handoff_fixtures::with_client_peer(&owner, admitted, async |mut peer| {
        let command = Command { action: Action::Use, target: Target::Definition(cube), selection: None };
        assert_eq!(world_interaction::send(&mut peer, &command).await?, "Use: already full");
        assert_eq!(source_quantity(h).await?, 1);
        assert_eq!(h.count("game_drome_cube_uses").await?, 0);
        assert_eq!(peer.inventory().ok_or("full backpack")?.entries.len(), 20);
        assert!(!peer.take_events().iter().any(|event| matches!(event, SessionEvent::TutorialNotice(_))));

        super::fixture::fill_main_backpack(h, index, false).await?;
        assert_eq!(world_interaction::send(&mut peer, &command).await?, "Use: completed");
        peer.service_liveness(Duration::from_millis(150)).await?;
        assert!(peer.take_events().iter().any(|event| matches!(event, SessionEvent::TutorialNotice(delta) if delta.value == notice)));
        assert!(peer.inventory().ok_or("reward backpack")?.entries.iter().any(|item| item.item_definition_ref == granted && item.count.get() == 1));
        assert_eq!(source_quantity(h).await?, 0);
        let row: (i16, String, i64) = sqlx::query_as(
            "SELECT p.reward_index,u.flask_definition_production_key,u.flask_quantity_after FROM game_drome_cube_uses p JOIN game_item_use_records u USING(transaction_id)",
        ).fetch_one(&h.pool).await?;
        assert_eq!(row, (selected.index() as i16, selected.production_key().into(), 1));
        Ok(())
    }).await?;
    Ok(())
}
