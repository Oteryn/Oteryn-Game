//! Lost Time is a carried corpse. The target is an exact live occurrence.
use super::{
    TestResult,
    fixture::debug,
    qengine_voucher_stories_fixtures::quantity,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial_entities::EntityRef,
};

const CORPSE: &str = "oteryn:item.tibia.i23729";

#[test]
fn lost_time_consumes_one_corpse_for_one_time_waster() -> TestResult {
    walk_premium(
        "lost-time",
        Place {
            from: tile(32974, 31659, -14),
            to: tile(32980, 31665, -14),
            start: tile(32977, 31662, -14),
        },
        |walk| Box::pin(play(walk)),
    )
}

async fn play(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    {
        let mut runtime = walk.owner.runtime.lock().await;
        walk.owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let at = tile(32977, 31662, -14);
    walk.give(CORPSE, at).await?;
    let wrong = spawn(walk, "oteryn:creature.lost_time", -1).await?;
    let target = spawn(walk, "oteryn:creature.time_waster", 1).await?;
    assert_ne!(use_on(walk, wrong).await?, UseDisposition::Committed);
    assert_eq!(quantity(walk.h, 23729).await?, 1);
    assert_eq!(use_on(walk, target).await?, UseDisposition::Committed);
    assert!(
        walk.lines()
            .iter()
            .any(|s| s == "The time waster hungrily consumes the time and vanishes.")
    );
    assert_eq!(quantity(walk.h, 23729).await?, 0);
    assert!(
        !walk
            .owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .iter()
            .any(|v| v.actor.placement_identity() == target.identity
                && v.generation == target.generation)
    );
    walk.give(CORPSE, at).await?;
    assert_ne!(use_on(walk, target).await?, UseDisposition::Committed);
    assert_eq!(quantity(walk.h, 23729).await?, 1);
    Ok(())
}
async fn spawn(walk: &Walk<'_, '_, '_, '_>, creature: &str, offset: i32) -> TestResult<EntityRef> {
    let mut runtime = walk.owner.runtime.lock().await;
    let at = runtime
        .read_actor_position(walk.admitted.runtime_actor.ok_or("player")?)
        .map_err(debug)?
        .position();
    let health = runtime
        .companion_policy(creature)
        .map_err(debug)?
        .maximum_health;
    let actor = runtime
        .admit_encounter_actor(
            creature,
            health,
            MovementLocalPosition {
                x: at.x + offset,
                ..at
            },
        )
        .map_err(debug)?;
    runtime
        .install_creature_policy(actor, creature)
        .map_err(debug)?;
    let generation = runtime
        .visible_entities()
        .creatures
        .iter()
        .find(|v| v.actor == actor)
        .ok_or("creature")?
        .generation;
    Ok(EntityRef {
        identity: actor.placement_identity(),
        generation,
    })
}

async fn use_on(walk: &mut Walk<'_, '_, '_, '_>, target: EntityRef) -> TestResult<UseDisposition> {
    tokio::time::sleep(std::time::Duration::from_millis(210)).await;
    let owner = &*walk.owner;
    let admitted = &mut *walk.admitted;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", CORPSE, "definition-r1"))
        .ok_or("native item definition")?;
    let request = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, result, _) =
        super::rust_lottery_fixtures::exchange(owner, *admitted, command, &request, None, None)
            .await?;
    *admitted = next;
    Ok(result)
}
