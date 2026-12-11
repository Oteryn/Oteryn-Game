use super::super::client_e2e_runtime as support;
use super::{
    Case, ComposedFreshAdmission, DROME_CUBE_KEY, Duration, ExactActorRef, GameSessionId, Harness,
    ItemDefinitionIndex, TestResult, WireOwner, cases, id, reward, reward_index, scenario,
    source_quantity,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_dev_client::client_runtime::world_interaction::{self, Action, Command, Target};
use oteryn_protocol_oteryn::{
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1, tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    world_object::CAPABILITY_ITEM_USE_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w09_drome_cube_reward_and_full_backpack_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(Case::Client)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    let mut admitted = cases::admitted(owner, actor, session)?;
    // The client uses a definition shortcut and the main inventory, not a nested-container view.
    let capabilities = &[
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_USE_V1,
        CAPABILITY_TUTORIAL_NOTICES_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, capabilities)
            .ok_or("cube client capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    let definition = |key| index.definition_ref("Item", key, index.revision(key)?);
    let cube = definition(DROME_CUBE_KEY).ok_or("cube definition")?;
    let selected = reward_index(id(110), 1)
        .and_then(reward)
        .ok_or("cube reward")?;
    let granted = definition(selected.production_key()).ok_or("reward definition")?;
    let notice = cases::reward_notice(owner, selected)?;
    super::fixture::fill_main_backpack(h, index, true).await?;
    let owner = WireOwner(owner, false);
    support::play_selected(&owner, admitted, async |mut peer| {
        let command = Command { action: Action::Use, target: Target::Definition(cube), selection: None };
        assert_eq!(world_interaction::send(&mut peer, &command).await?, "Use: already full");
        assert_eq!(source_quantity(h).await?, 1);
        assert_eq!(h.count("game_drome_cube_uses").await?, 0);
        assert_eq!(peer.inventory().ok_or("full backpack")?.entries.len(), 20);
        assert!(!peer.take_events().iter().any(|event| matches!(event, SessionEvent::TutorialNotice(_))));

        super::fixture::fill_main_backpack(h, index, false).await?;
        assert_eq!(world_interaction::send(&mut peer, &command).await?, "Use: completed");
        let reward_visible = |peer: &oteryn_session::Session<_>| {
            peer.inventory().is_some_and(|inventory| {
                inventory.entries.iter().any(|item| {
                    item.item_definition_ref == granted && item.count.get() == 1
                })
            })
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut received_notice = false;
        while !received_notice || !reward_visible(&peer) {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or("timed out waiting for the cube reward and notice")?;
            received_notice |= peer.wait_for_events(remaining).await?.iter().any(|event| {
                matches!(event, SessionEvent::TutorialNotice(delta) if delta.value == notice)
            });
        }
        assert!(received_notice);
        assert!(reward_visible(&peer));
        assert_eq!(source_quantity(h).await?, 0);
        let row: (i16, String, i64) = sqlx::query_as(
            "SELECT p.reward_index,u.flask_definition_production_key,u.flask_quantity_after FROM game_drome_cube_uses p JOIN game_item_use_records u USING(transaction_id)",
        ).fetch_one(&h.pool).await?;
        assert_eq!(row, (selected.index() as i16, selected.production_key().into(), 1));
        Ok(())
    }).await
}
