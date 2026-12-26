//! Drive the axe and clearance through the ordinary carried-tool dispatch on a native map crop.
use super::*;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseIntent, UseTarget, decode_use_result, encode_item_use_intent,
};

pub(super) const NAME: &str = "demon-oak/bird/final-cut";
pub(super) const REWARD: &str = "demon-oak/chest-1002";

pub(super) fn start(target: Position) -> Position {
    if target.floor == -8 {
        return Position {
            x: target.x + 1,
            y: target.y + 1,
            ..target
        };
    }
    Position {
        y: target.y - 1,
        ..target
    }
}

pub(super) fn world(
    native: &NativeGameplayState,
    target: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::super::super::l6_world_pickups_fixtures::{
        ExpectedTeleport, NativeCrop, native_scene_with_appearances,
    };
    let origin = start(target);
    let surface = target.floor == -7;
    let bytes: &[u8] = if surface {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z07-x127-y126.b3"
        ))
    } else {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z08-x127-y126.b3"
        ))
    };
    let exit = [ExpectedTeleport {
        position: (32714, 32345, 7),
        ordinal: 3,
        destination: (32716, 32340, 7),
    }];
    let bounds = if surface {
        (target.x - 6, target.y - 10, target.x + 8, target.y + 8)
    } else {
        (target.x - 1, target.y - 1, target.x + 4, target.y + 3)
    };
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes,
            region: (if surface { 7 } else { 8 }, 127, 126),
            bounds,
            start: (origin.x, origin.y),
            expected: Vec::new(),
        }],
        if surface { &exit } else { &[] },
        &[],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    fence: CurrentCharacterGameplayFence,
    cut: &Callback,
) -> TestResult {
    let binding = cut.selector.native.as_ref().ok_or("Oak target binding")?;
    let tool = cut.item_on_target.as_ref().ok_or("Oak axe")?;
    let wave = cut.effects.wave.as_ref().ok_or("Oak wave")?;
    let finish = callback("demon-oak/bird/clear")?;
    let track = cut
        .storage
        .iter()
        .find(|state| !state.preserve)
        .ok_or("cut track")?;
    let done = finish
        .storage
        .iter()
        .find(|state| state.track.ends_with("/done"))
        .ok_or("victory track")?;
    for state in &cut.storage {
        if state.track == done.track {
            continue;
        }
        seed(h, fence, &cut.quest, &state.track, state.minimum).await?;
    }
    // The axe is a carried item used on a map object. A session without the item-use and
    // world-interaction capabilities cannot decode that intent.
    super::super::super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[4, 6, 11, 15, 18],
    )?;
    owner.admit_quest_session(admitted).await;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: binding.position,
            item: tool.item.clone(),
            count: tool.count,
        },
        81,
        true,
    )
    .await?;

    let defender = wave.monsters.first().ok_or("final defender")?;
    let blocker = {
        let mut runtime = owner.runtime.lock().await;
        owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native policies")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let health = runtime
            .companion_policy(defender)
            .map_err(debug)?
            .maximum_health;
        runtime
            .commit_quest_creature_spawn(&[(defender, health, local(wave.positions[0]))])
            .map_err(debug)?[0]
    };
    assert_ne!(
        use_axe(owner, admitted, binding, &tool.item).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(h, &track.track).await?, Some(track.minimum));
    assert!(owner.runtime.lock().await.kill_creature_for_test(blocker));

    assert_eq!(
        use_axe(owner, admitted, binding, &tool.item).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(h, &track.track).await?, Some(track.set));
    let actors = owner
        .runtime
        .lock()
        .await
        .current_live_creature_census()
        .map_err(debug)?;
    let [final_defender] = actors.as_slice() else {
        return Err("the final cut must spawn exactly one live defender".into());
    };
    assert_ne!(
        use_axe(owner, admitted, binding, &tool.item).await?,
        UseDisposition::Committed
    );
    // The final cut's preserve guard on `done` writes the absent value back.
    assert_eq!(value(h, &done.track).await?, Some(0));
    assert!(
        owner
            .runtime
            .lock()
            .await
            .kill_creature_for_test(*final_defender)
    );

    assert_eq!(
        use_axe(owner, admitted, binding, &tool.item).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(h, &done.track).await?, Some(done.set));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(finish.teleport.ok_or("ejection")?)
    );
    Ok(())
}

async fn use_axe(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    binding: &oteryn_gameplay_quests::quest::world_callbacks::NativeSelector,
    tool: &str,
) -> TestResult<UseDisposition> {
    let Position { x, y, floor } = binding.position;
    let target = super::super::super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        TilePos { x, y, floor },
        binding.ordinal,
    )?;
    let reference = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", tool, "definition-r1"))
        .ok_or("axe definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let reply = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        2,
        payload,
    )
    .await?;
    decode_use_result(&reply).map_err(debug)
}

async fn value(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?,
    )
}

pub(super) async fn reward(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    fence: CurrentCharacterGameplayFence,
    chest: &Callback,
) -> TestResult {
    use super::super::super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    let done = chest.storage.first().ok_or("reward track")?;
    seed(h, fence, &chest.quest, &done.track, done.minimum).await?;
    owner.admit_quest_session(admitted).await;
    let other = callback("demon-oak/chest-1003")?;
    for (row, expected) in [(chest, true), (&other, false)] {
        let binding = row.selector.native.as_ref().ok_or("chest binding")?;
        let Position { x, y, floor } = binding.position;
        let target = object_target(owner, TilePos { x, y, floor }, binding.ordinal)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &target).await? == UseDisposition::Committed,
            expected
        );
    }
    assert_eq!(value(h, &done.track).await?, Some(done.set));
    for (row, quantity) in [
        (
            chest,
            i64::from(chest.item_reward().as_ref().ok_or("reward")?.count),
        ),
        (&other, 0),
    ] {
        let item = &row.item_reward().as_ref().ok_or("chest reward")?.item;
        let actual: i64 = sqlx::query_scalar("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
            .bind(item).fetch_one(&h.pool).await?;
        assert_eq!(actual, quantity);
    }
    Ok(())
}

async fn seed(
    h: &Harness,
    fence: CurrentCharacterGameplayFence,
    quest: &str,
    key: &str,
    value: i64,
) -> TestResult {
    // Saved state has no receipt here, so it skips the receipt-equality trigger.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(key).bind(quest).bind(value).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
