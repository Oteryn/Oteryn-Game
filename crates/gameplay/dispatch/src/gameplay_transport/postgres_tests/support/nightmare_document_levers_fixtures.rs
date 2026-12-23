use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) const NIGHTMARE_DOCUMENT: &str = "nightmare-document-follower";
pub(super) const NIGHTMARE_START: Position = Position {
    x: 32836,
    y: 32222,
    floor: -14,
};

pub(super) fn nightmare_world(
    native: &NativeGameplayState,
    callback: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
    let [_, active] = callback.lever.ok_or("Nightmare lever appearances")?;
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z14-x128-y125.b3"
            )),
            region: (14, 128, 125),
            bounds: (32835, 32220, 32839, 32224),
            start: (NIGHTMARE_START.x, NIGHTMARE_START.y),
            expected: vec![],
        }],
        &[],
        &[active],
    )
}

pub(super) async fn exercise_nightmare_document(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    callback: &Callback,
) -> TestResult {
    async fn pull(
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        position: Position,
        appearance: u16,
    ) -> TestResult<UseDisposition> {
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let target = super::questpc7_hoist_story_fixtures::target(owner, position, appearance)?;
        let command = admitted.continuity.next_command_id;
        let reply =
            super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 2, target)
                .await?;
        oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)
    }

    let position = callback
        .selector
        .native
        .as_ref()
        .ok_or("native Nightmare lever")?
        .position;
    let [resting, active] = callback.lever.ok_or("lever appearances")?;
    let [offering] = callback.offerings.as_slice() else {
        return Err("diamond offering".into());
    };
    let [rank, _] = callback.storage.as_slice() else {
        return Err("rank and claim".into());
    };
    let scene = callback.effects.scene.as_ref().ok_or("scene")?;
    let [output] = scene.open.as_slice() else {
        return Err("portable output".into());
    };
    let appearance = output.create.ok_or("created document")?;
    let definition = format!("oteryn:item.tibia.i{appearance}");
    let cell = crate::durability::map_item_mint_audit::map_item_spatial_position(
        offering.position.x,
        offering.position.y,
        offering.position.floor,
    );
    let count_at = |definition: &str| {
        sqlx::query_scalar::<_, i64>(
            "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances i
             JOIN game_item_ground_locations g USING(item_instance_id,world_id)
             WHERE i.lifecycle=1 AND i.definition_production_key=$1 AND g.spatial_position=$2",
        )
        .bind(definition.to_owned())
        .bind(cell.clone())
        .fetch_one(&harness.pool)
    };

    super::quest_world_callbacks_fixtures::offering(owner, fence, offering, 90001).await?;
    let before = super::m07_dreamer_levers_fixtures::counts(harness).await?;
    assert_eq!(
        pull(owner, admitted, position, resting).await?,
        UseDisposition::Rejected
    );
    assert_eq!(count_at(&offering.item).await?, 1);
    assert_eq!(count_at(&definition).await?, 0);

    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let document_use = rewards
        .iter()
        .find(|row| row.key.ends_with("l10-nightmare-use-follower"))
        .ok_or("ordinary follower document Use")?;
    let mut prerequisites = vec![(rank.track.clone(), rank.minimum)];
    prerequisites.extend(
        document_use
            .requires
            .iter()
            .map(|guard| (guard.track.clone(), guard.minimum)),
    );
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        harness,
        owner,
        admitted,
        &prerequisites,
        152,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert_eq!(
        pull(owner, admitted, position, resting).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        super::m07_dreamer_levers_fixtures::counts(harness).await?.1,
        before.1 + 1
    );
    assert_eq!(count_at(&offering.item).await?, 0);
    assert_eq!(count_at(&definition).await?, 1);
    assert_eq!(
        pull(owner, admitted, position, active).await?,
        UseDisposition::NothingToUse
    );

    let map = owner.bundle_map().ok_or("Nightmare map")?;
    let due = map.facts.next_movement_decay_time().ok_or("lever reset")?;
    assert_eq!(map.facts.expire_movement_items(due - 1), 0);
    assert_eq!(map.facts.expire_movement_items(due), 1);
    super::quest_world_callbacks_fixtures::offering(owner, fence, offering, 90004).await?;
    assert_eq!(
        pull(owner, admitted, position, resting).await?,
        UseDisposition::Rejected
    );
    assert_eq!(count_at(&offering.item).await?, 1);
    assert_eq!(count_at(&definition).await?, 1);

    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, UseCommand},
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    let roots = owner
        .root
        .read_item_loop_ground(owner.world_id, owner.channel_id)
        .await?;
    let document = roots
        .iter()
        .find(|root| root.item.definition.production_key == definition)
        .ok_or("portable document in the normal Ground view")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 90008,
        item_fence: Some(fence),
    };
    assert_eq!(
        owner
            .move_loop_item(
                actor,
                command,
                LoopMove {
                    item: ItemKey::Instance(document.item.item_instance_id),
                    count: None,
                    target: LoopTarget::MainBackpack,
                    slot: None,
                }
            )
            .await,
        LoopMoveResult::Committed
    );
    assert_eq!(count_at(&definition).await?, 0);
    owner.clock_origin -= std::time::Duration::from_secs(1);
    // The document is played from its inventory handle.
    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &[4, 6, 11, 15, 18])?;
    super::questpc7_outfit_items_fixtures::use_token(owner, admitted, u32::from(appearance))
        .await?;
    assert_eq!(
        super::questpc7_outfit_items_fixtures::quantity(harness, u32::from(appearance)).await?,
        0
    );
    Ok(())
}
