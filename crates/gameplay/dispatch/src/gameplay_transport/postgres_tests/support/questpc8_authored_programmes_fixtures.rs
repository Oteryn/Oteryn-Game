use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use super::fixture::{Harness, debug, id};

use super::{TestResult, quest_world_callbacks_fixtures as quest_world_callbacks};

use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

use crate::map::{overlay::TilePos, view::MapFacts};

use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};

use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};

pub(super) async fn exercise_braindeath(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let premium = owner.premium_coordinator.take();
    step(owner, admitted, 1, StepDirection::East).await?;
    assert_eq!(
        progress(h, "stage").await?,
        -1,
        "absent native Premium authority cannot enter the programme"
    );
    owner.premium_coordinator = premium;
    owner.admit_premium(id(40), admitted.game_session_id);
    step(owner, admitted, 2, StepDirection::West).await?;
    step(owner, admitted, 3, StepDirection::East).await?;
    assert_eq!(progress(h, "stage").await?, 1);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    super::grizzly_npc_fixtures::questpc8_campaign::hunt(
        owner,
        admitted,
        "oteryn:creature.braindeath",
        1,
        4,
    )
    .await?;
    assert_eq!(progress(h, "kills").await?, 1);
    let reward_target = coffin_target(owner)?;
    assert_eq!(
        use_target(owner, admitted, 4, &reward_target).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(h, "stage").await?, 3);
    let bags = "SELECT count(*) FROM game_item_instances
         WHERE definition_production_key='oteryn:item.tibia.i2867' AND lifecycle=1";
    assert_eq!(
        use_target(owner, admitted, 4, &reward_target).await?,
        UseDisposition::Committed
    );
    let taken: i64 = sqlx::query_scalar(bags).fetch_one(&h.pool).await?;
    assert_eq!(taken, 0, "the quest step gives no item, replayed or not");
    // Then the same coffin opens once as the Beregar chest.
    assert_eq!(coffin(owner, admitted, 5).await?, UseDisposition::Committed);
    let quantity: i64 = sqlx::query_scalar("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3035' AND lifecycle=1").fetch_one(&h.pool).await?;
    assert_eq!(quantity, 13);
    let potions: i64 = sqlx::query_scalar("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i239' AND lifecycle=1").fetch_one(&h.pool).await?;
    assert_eq!(potions, 2);
    let taken: i64 = sqlx::query_scalar(bags).fetch_one(&h.pool).await?;
    assert_eq!(taken, 1);
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT child.definition_production_key, child.quantity::bigint
         FROM (
             SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries
         ) AS entry
         JOIN game_item_instances AS child USING (item_instance_id)
         JOIN game_item_instances AS bag ON bag.item_instance_id=entry.parent_item_instance_id
         WHERE bag.definition_production_key='oteryn:item.tibia.i2867'
           AND bag.lifecycle=1 AND child.lifecycle=1
         ORDER BY child.definition_production_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        contents,
        [
            ("oteryn:item.tibia.i239".into(), 2),
            ("oteryn:item.tibia.i268".into(), 1),
            ("oteryn:item.tibia.i3003".into(), 1),
            ("oteryn:item.tibia.i3035".into(), 13),
            ("oteryn:item.tibia.i3457".into(), 1),
        ]
    );
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(coffin(owner, admitted, 5).await?, UseDisposition::Committed);
    assert_eq!(
        coffin(owner, admitted, 6).await?,
        UseDisposition::NothingToUse
    );
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(after, before);
    let complete: bool = sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
         WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.authored.braindeath_quest'",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(complete);
    Ok(())
}

async fn progress(h: &Harness, suffix: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),-1)").bind(id(41).as_slice()).bind(format!("oteryn:quest-progress/chosen/braindeath/{suffix}")).fetch_one(&h.pool).await?)
}

async fn coffin(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
) -> TestResult<UseDisposition> {
    let target = coffin_target(owner)?;
    use_target(owner, admitted, command, &target).await
}

fn coffin_target(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("map")?;
    let key = crate::map::view::placement_key(
        TilePos {
            x: 32546,
            y: 31522,
            floor: -11,
        },
        1,
    )
    .ok_or("coffin key")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

pub(super) async fn use_target(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    target: &WorldObjectTarget,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let result = quest_world_callbacks::wire(
        owner,
        admitted,
        command,
        2,
        encode_use_intent(target).map_err(debug)?,
    )
    .await?;
    decode_use_result(&result).map_err(debug)
}

pub(super) async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    direction: StepDirection,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let result = quest_world_callbacks::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result(&result).map_err(debug)?,
        StepDisposition::Moved,
        "command={command} direction={direction:?} position={:?}",
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
    );
    Ok(())
}

pub(super) async fn exercise_tinder_box(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
in_season:bool,
    repeat: bool,
) -> TestResult {
    // The seasonal selector and SQL cooldown share this fixture clock.
    h.root.set_test_quest_clock(if repeat { 1_775_001_599 } else { 1_775_001_600 })?;
    let target = object_target(
        owner,
        TilePos {
            x: 32085,
            y: 31025,
            floor: -1,
        },
        1,
    )?;
    let premium = owner.premium_coordinator.take();
    step(owner, admitted, 1, StepDirection::East).await?;
    assert_eq!(
        use_target(owner, admitted, 2, &target).await?,
        UseDisposition::Rejected
    );
    owner.premium_coordinator = premium;
    owner.admit_premium(id(40), admitted.game_session_id);
    let stage: i64 = sqlx::query_scalar("SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key='oteryn:quest-progress/chosen/tinder-box/stage'),-1)").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(stage, -1);
    step(owner, admitted, 3, StepDirection::West).await?;
    step(owner, admitted, 4, StepDirection::East).await?;
    if !in_season {
        assert_eq!(use_target(owner, admitted, 5, &target).await?, UseDisposition::Rejected);
        let progress: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/chosen/tinder-box/stage'")
            .fetch_one(&h.pool).await?;
        assert_eq!(progress, 0);
        return Ok(());
    }

    if repeat {
        assert_eq!(use_target(owner, admitted, 5, &target).await?, UseDisposition::Rejected);
        h.root.advance_test_quest_clock(1)?;
    }
    let first_claim = if repeat { 6 } else { 5 };
    assert_eq!(
        use_target(owner, admitted, first_claim, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_target(owner, admitted, first_claim, &target).await?,
        UseDisposition::Committed
    );
    let target = object_target(
        owner,
        TilePos {
            x: 32085,
            y: 31025,
            floor: -1,
        },
        1,
    )?;
    assert_eq!(
        use_target(owner, admitted, first_claim + 1, &target).await?,
        UseDisposition::Rejected
    );
    let quantity: i64 = sqlx::query_scalar("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i20357' AND lifecycle=1").fetch_one(&h.pool).await?;
    assert_eq!(quantity, 1);
    let complete: bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.tinder_box_quest_chyllfroest'").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert!(complete);
    if repeat {
        h.root.advance_test_quest_clock(72_000)?;
        assert_eq!(
            use_target(owner, admitted, first_claim + 2, &target).await?,
            UseDisposition::Rejected
        );
        h.root.advance_test_quest_clock(1)?;
        assert_eq!(
            use_target(owner, admitted, first_claim + 3, &target).await?,
            UseDisposition::Committed
        );
        let quantity: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances              WHERE definition_production_key='oteryn:item.tibia.i20357' AND lifecycle=1",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(quantity, 2);
    }

    Ok(())
}

pub(super) fn object_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pos: TilePos,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("map")?;
    let key = crate::map::view::placement_key(pos, ordinal).ok_or("key")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

pub(super) async fn exercise_tinder_ice(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };

    h.root.set_test_quest_clock(1_775_001_600)?;
    // The horn is played from its inventory handle on a map object.
    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &[4, 6, 11, 15, 18])?;
    let key = callback.item_on_target.as_ref().ok_or("melting horn")?.item.as_str();
    let pos = callback.selector.position.ok_or("ice position")?;
    let ordinal = u8::try_from(callback.selector.ordinal.ok_or("ice ordinal")?)?;
    let target = TilePos { x: pos.x, y: pos.y, floor: pos.floor };
    let stand = oteryn_gameplay_quests::quest::world_callbacks::Position { x: pos.x + 1, ..pos };
    let carried_horns = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
        )
        .bind(key)
        .fetch_one(&h.pool)
    };
    let reference = owner.active_generation.and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", key, "definition-r1"))
        .ok_or("horn definition")?;
    let placement_key = crate::map::view::placement_key(target, ordinal).ok_or("ice placement")?;
    let original = owner.bundle_map().ok_or("map")?.overlay.base()
        .tile(pos.x, pos.y, pos.floor).ok_or("ice tile")?.ids()[usize::from(ordinal)];
    let base_appearance = callback.selector.appearance.ok_or("frozen appearance")?;
    let cracked = callback.effects.transform.ok_or("cracked appearance")?;
    for (index, (roll, appearance, count)) in [
        (1, cracked, 0),
        (100, base_appearance + 1, 1),
        (100, base_appearance + 2, 1),
        (100, cracked, 0),
    ].into_iter().enumerate() {
        if index < 2 {
            let pair = ["oteryn:item.tibia.i20357", "oteryn:item.tibia.i20356"];
            for (offset, item) in pair.into_iter().enumerate() {
                let fence = owner.current_quest_fence(admitted.game_session_id).await
                    .map_err(|()| "quest fence")?.ok_or("quest fence")?;
                quest_world_callbacks::input_item(
                    owner, fence.item_fence(),
                    &Offering { position: stand, item: item.into(), count: 1 },
                    401 + u64::try_from(index * pair.len() + offset)?, true,
                ).await?;
            }
            let definitions = owner.active_generation.and_then(|g| g.native_gameplay())
                .and_then(|native| native.item_index()).ok_or("craft definition index")?;
            let tinder = definitions.definition_ref("Item", pair[0], "definition-r1").ok_or("tinder box")?;
            let fireproof = definitions.definition_ref("Item", pair[1], "definition-r1").ok_or("fireproof horn")?;
            let craft = encode_item_use_intent(&UseIntent {
                target: UseTarget::ItemByDefinition(tinder),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            }).map_err(debug)?;
            let (next, result, _) = super::item_craft_fixtures::exchange_carried(
                owner, *admitted, admitted.continuity.next_command_id, &craft, Some(tinder), Some(fireproof),
            ).await?;
            *admitted = next;
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(carried_horns().await?, 1);
        }
        owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
            .ok_or("callback clock")?;
        owner.states.quest_callbacks.fixture_outcome_roll.store(roll, std::sync::atomic::Ordering::Relaxed);
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(reference),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(owner, target, ordinal)?)),
            use_with_position: None,
        }).map_err(debug)?;
        let (next, result, _) = super::item_craft_fixtures::exchange(
            owner, *admitted, admitted.continuity.next_command_id, &payload, Some(reference),
        ).await?;
        *admitted = next;
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(carried_horns().await?, count);
        let map = owner.bundle_map().ok_or("ice map")?;
        assert_eq!(map.facts.base_entry(target, ordinal, original).ok_or("live ice")?.appearance_id, appearance);
        if appearance == cracked {
            let revision = map.facts.object_revision(placement_key);
            let due = map.facts.next_movement_decay_time().ok_or("ice reset")?;
            assert_eq!(map.facts.expire_movement_items(due - 1), 0);
            assert_eq!(map.facts.expire_movement_items(due), 1);
            assert_eq!(map.facts.object_revision(placement_key), revision + 1);
            assert_eq!(map.facts.base_entry(target, ordinal, original).ok_or("reset ice")?.appearance_id, base_appearance);
        }
    }
    let eligible: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1",
    )
    .bind("oteryn:content.mount.ursagrodon/quest-grant")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(eligible, 1);
    Ok(())
}
