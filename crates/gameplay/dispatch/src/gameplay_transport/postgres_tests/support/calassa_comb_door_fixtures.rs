//! Calassa source geometry, native USE and the original first-addon NPC exchange.
use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use super::{
    classic_quests_fixtures, l6_native_signs_fixtures, l6_world_pickups_fixtures,
    qengine_rewards_fixtures, quest_world_callbacks_fixtures, questpc7_ferumbras_fixtures,
    questpc7_hoist_story_fixtures,
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::*};

pub(super) const PREFIX: &str = "qengine-rewards-calassa-comb-";
const CHEST: Position = Position {
    x: 32088,
    y: 32780,
    floor: -11,
};
const CHEST_APPEARANCE: u16 = 2472;

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    callback: &Callback,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    use l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_crop};
    let door = callback.selector.position.ok_or("door position")?;
    native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z11-x125-y128.b3"
            )),
            region: (11, 125, 128),
            bounds: (32083, 32774, 32090, 32782),
            start: (start.x, start.y),
            expected: vec![
                ExpectedTile {
                    position: (door.x, door.y),
                    ids: vec![
                        5744,
                        callback.selector.appearance.ok_or("closed pose")?.into(),
                    ],
                    counted_entry: None,
                },
                ExpectedTile {
                    position: (CHEST.x, CHEST.y),
                    ids: vec![5744, CHEST_APPEARANCE.into()],
                    counted_entry: None,
                },
            ],
        },
    )
}

async fn use_at(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: Position,
    appearance: u16,
) -> TestResult<UseDisposition> {
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let target = questpc7_hoist_story_fixtures::target(owner, position, appearance)?;
    let command = admitted.continuity.next_command_id;
    let response = quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_USE_INTENT,
        target,
    )
    .await?;
    decode_use_result(&response).map_err(debug)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
    start: Position,
    name: &str,
) -> TestResult {
    use super::qengine_outfit_stories_fixtures::{
        seed_quest_prerequisites, select_outfit_capabilities, supply,
    };
    select_outfit_capabilities(owner, admitted)?;
    let door = callback.selector.position.ok_or("door position")?;
    let closed = callback.selector.appearance.ok_or("closed pose")?;
    let open = callback.effects.transform.ok_or("open pose")?;
    let key = crate::map::view::placement_key(
        crate::map::overlay::TilePos {
            x: door.x,
            y: door.y,
            floor: door.floor,
        },
        u8::try_from(callback.selector.ordinal.ok_or("door ordinal")?)?,
    )
    .ok_or("door key")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let assert_unchanged = async |owner: &ComposedFreshAdmission<'_, '_, '_>| -> TestResult {
        assert_eq!(
            owner.bundle_map().ok_or("map")?.facts.object_revision(key),
            0
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            quest_world_callbacks_fixtures::local(start),
        );
        Ok(())
    };
    assert_eq!(
        use_at(owner, admitted, door, closed).await?,
        UseDisposition::Rejected
    );
    assert_unchanged(owner).await?;

    let sex = if name.contains("-male-") {
        "male"
    } else {
        "female"
    };
    let rewards = reward_callbacks::load_for(owner.quest_catalogue.as_deref().ok_or("catalogue")?)?;
    let reward = |step| {
        let key = format!("oteryn:quest-reward/l5-oriental-{sex}-{step}");
        rewards
            .iter()
            .find(|reward| reward.key == key)
            .ok_or("Oriental NPC callback")
    };
    let introduction = reward("first-start")?;
    let hand_in = reward("comb")?;
    let prerequisites: Vec<_> = introduction
        .requires
        .iter()
        .map(|gate| (gate.track.clone(), gate.minimum))
        .collect();
    seed_quest_prerequisites(h, owner, admitted, &prerequisites, 106).await?;
    owner.refresh_quest_session(session, false).await;
    let npc_at = Position {
        x: start.x - 1,
        ..start
    };
    let [npc] = classic_quests_fixtures::install_positions(
        owner,
        admitted,
        [introduction.npc.as_str()],
        [npc_at],
    )
    .await?;
    assert_eq!(
        qengine_rewards_fixtures::wire_reward(owner, admitted, npc, introduction, true)
            .await?
            .0,
        NpcIntentDisposition::Ok
    );

    let already_owned = name.ends_with("-owned");
    let comb = hand_in.take.first().ok_or("comb hand-in item")?;
    if already_owned {
        supply(owner, admitted, h, comb, &mut Vec::new(), &mut 500).await?;
    } else {
        assert_eq!(
            use_at(owner, admitted, door, closed).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            owner.bundle_map().ok_or("map")?.facts.object_revision(key),
            1
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            quest_world_callbacks_fixtures::local(door),
        );
        questpc7_hoist_story_fixtures::target(owner, door, open)?;
        // The native path south of the doorway reaches the real indexed chest.
        questpc7_ferumbras_fixtures::walk(
            owner,
            admitted,
            Position {
                x: door.x,
                y: CHEST.y - 1,
                ..door
            },
        )
        .await?;
        questpc7_ferumbras_fixtures::walk(
            owner,
            admitted,
            Position {
                y: CHEST.y - 1,
                ..CHEST
            },
        )
        .await?;
        assert_eq!(
            use_at(owner, admitted, CHEST, CHEST_APPEARANCE).await?,
            UseDisposition::Committed
        );
        l6_native_signs_fixtures::relocate(owner, actor, session, start).await?;
    }
    let (result, _, _) =
        qengine_rewards_fixtures::wire_reward(owner, admitted, npc, hand_in, true).await?;
    assert_eq!(result, NpcIntentDisposition::Ok);
    let outfit = hand_in.outfit.as_ref().ok_or("first addon award")?;
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks WHERE unlock_key=$1)",
    )
    .bind(outfit.grant_key(1))
    .fetch_one(&h.pool)
    .await?;
    assert!(granted);
    if already_owned {
        // Isolate ownership from the independent stage guard.
        let gate = callback.storage.first().ok_or("first addon stage")?;
        seed_quest_prerequisites(
            h,
            owner,
            admitted,
            &[(gate.track.clone(), gate.minimum)],
            107,
        )
        .await?;
        assert_eq!(
            use_at(owner, admitted, door, closed).await?,
            UseDisposition::Rejected
        );
        assert_unchanged(owner).await?;
    }
    Ok(())
}
