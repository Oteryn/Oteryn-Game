//! The purified soul on a Sin Devourer that serves Shulgrax, from the use of the carried item to
//! the removed creature.
use super::TestResult;
use super::fixture::debug;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::foundation::{ExactActorRef, MovementLocalPosition, NativeSummonAdmissionSpec};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU64;

const SOUL: &str = "oteryn:item.tibia.i22698";
const DEVOURER: &str = "oteryn:creature.sin_devourer";
const SHULGRAX: &str = "oteryn:creature.shulgrax";
const RAT: &str = "oteryn:creature.rat";
const DRIVEN_OUT: &str = "oteryn:quest-progress/fa/sin-devourer-driven-out";
const HERE: TilePos = tile(33486, 32791, -13);
const HOLYAREA: u16 = 50;

// Crystal actions_purified_soul.lua:2-16, shulgrax_summon.lua:7-11.
#[test]
fn a_soul_drives_out_one_devourer_and_nothing_else_spends_it() -> TestResult {
    walk(
        "purified-soul",
        Place {
            from: tile(33480, 32785, -13),
            to: tile(33492, 32795, -13),
            start: HERE,
        },
        |walk| Box::pin(drive_out(walk)),
    )
}

async fn drive_out(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    walk.give(SOUL, HERE).await?;
    walk.give(SOUL, HERE).await?;
    let [first, second] = carried(walk).await?[..] else {
        return Err("two souls".into());
    };
    let (shulgrax, devourer, rat) = place(walk).await?;
    let devourer_ref = entity(walk, devourer).await?;
    let rat_ref = entity(walk, rat).await?;

    // Any other target: nothing happens.
    assert_eq!(
        use_soul(walk, 6401, first, rat_ref).await?,
        UseDisposition::Rejected
    );
    assert_eq!(carried(walk).await?, [first, second]);
    assert!(lives(walk, rat).await && lives(walk, devourer).await);
    assert_eq!(walk.track(DRIVEN_OUT).await?, None);
    assert!(spoken(walk)?.is_empty());

    walk.pass(2)?;
    assert_eq!(
        use_soul(walk, 6402, first, devourer_ref).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(walk).await?, [second]);
    assert!(!lives(walk, devourer).await);
    assert!(lives(walk, shulgrax).await, "the master stays");
    assert!(walk.track(DRIVEN_OUT).await?.is_some_and(|at| at > 0));
    let at = tile(HERE.x + 1, HERE.y, HERE.floor);
    let line = (at, "The Sin Devourer has been driven out!".to_owned());
    assert_eq!(spoken(walk)?, std::slice::from_ref(&line));
    assert_eq!(holy(walk)?, [at]);

    // The answer was lost: the same command finds its receipt.
    walk.pass(2)?;
    assert_eq!(
        use_soul(walk, 6402, first, devourer_ref).await?,
        UseDisposition::Committed
    );
    // The creature is gone, so the next soul finds no target.
    walk.pass(2)?;
    assert_eq!(
        use_soul(walk, 6403, second, devourer_ref).await?,
        UseDisposition::Rejected
    );
    assert_eq!(carried(walk).await?, [second]);
    assert_eq!(spoken(walk)?, [line]);
    assert_eq!(holy(walk)?, [at]);
    Ok(())
}

/// Shulgrax, his summoned devourer beside the player, and a rat on the other side.
async fn place(
    walk: &Walk<'_, '_, '_, '_>,
) -> TestResult<(ExactActorRef, ExactActorRef, ExactActorRef)> {
    let active = walk.owner.active_generation.as_ref().ok_or("content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let mut runtime = walk.owner.runtime.lock().await;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let actor = walk.admitted.runtime_actor.ok_or("actor")?;
    let at = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let beside = |x: i32| MovementLocalPosition { x: at.x + x, ..at };
    let health = runtime
        .companion_policy(SHULGRAX)
        .map_err(debug)?
        .maximum_health;
    let shulgrax = runtime
        .admit_source_pinned_lab_creature(beside(3), SHULGRAX, health)
        .map_err(debug)?;
    let rat = runtime
        .admit_source_pinned_lab_creature(beside(-1), RAT, 20)
        .map_err(debug)?;

    let binding = runtime.binding();
    let mut scope = crate::foundation::scoped_fence_fixture(
        binding.runtime_scope(),
        binding.scope_generation(),
    );
    let ordinal = scope
        .accept_input(binding.scope_generation())
        .map_err(debug)?;
    let spec = NativeSummonAdmissionSpec::qualified(
        SHULGRAX,
        DEVOURER,
        runtime
            .companion_policy(DEVOURER)
            .map_err(debug)?
            .maximum_health,
        0,
        1,
        1,
        runtime.content_pin().server_artifact_digest(),
    )
    .map_err(debug)?;
    let devourer = runtime
        .admit_native_summon(&scope, scope.stamp(ordinal), shulgrax, &spec, beside(1))
        .map_err(debug)?;
    runtime
        .install_creature_policy(devourer, DEVOURER)
        .map_err(debug)?;
    assert_eq!(runtime.native_summon_master(devourer), Some(shulgrax));
    Ok((shulgrax, devourer, rat))
}

async fn entity(walk: &Walk<'_, '_, '_, '_>, actor: ExactActorRef) -> TestResult<EntityRef> {
    let visible = walk.owner.runtime.lock().await.visible_entities();
    let generation = visible
        .creatures
        .iter()
        .find(|creature| creature.actor == actor)
        .ok_or("creature")?
        .generation;
    Ok(EntityRef {
        identity: actor.placement_identity(),
        generation,
    })
}

async fn lives(walk: &Walk<'_, '_, '_, '_>, actor: ExactActorRef) -> bool {
    walk.owner
        .runtime
        .lock()
        .await
        .contains_live_creature(actor)
}

fn spoken(walk: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<(TilePos, String)>> {
    let map = walk.owner.bundle_map().ok_or("map")?;
    Ok(map
        .facts
        .movement_speech_since(0)
        .into_iter()
        .map(|(_, speech)| (speech.position, speech.text))
        .collect())
}

fn holy(walk: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<TilePos>> {
    let map = walk.owner.bundle_map().ok_or("map")?;
    Ok(map
        .facts
        .movement_effects_since(0)
        .into_iter()
        .filter(|(_, _, effect)| *effect == HOLYAREA)
        .map(|(_, at, _)| at)
        .collect())
}

async fn carried(walk: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<[u8; 16]>> {
    let fence = walk
        .owner
        .current_quest_fence(walk.admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let inventory = walk
        .owner
        .root
        .read_item_use_inventory(walk.owner.character, walk.owner.holder, fence.item_fence())
        .await
        .map_err(debug)?;
    Ok(inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .filter(|entry| entry.item.definition.production_key == SOUL)
        .map(|entry| entry.item.item_instance_id)
        .collect())
}

async fn use_soul(
    walk: &Walk<'_, '_, '_, '_>,
    command_id: u64,
    soul: [u8; 16],
    target: EntityRef,
) -> TestResult<UseDisposition> {
    let session = walk.admitted.game_session_id;
    let fence = walk
        .owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let used = walk
        .owner
        .use_event_item(
            walk.admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            UseIntent {
                target: UseTarget::Item(NonZeroU64::MIN),
                use_with: Some(target),
                use_with_map_item: None,
                use_with_position: None,
            },
            Some(ItemKey::Instance(soul)),
            true,
        )
        .await
        .map_err(|_| "USE result")?
        .ok_or("carried callback")?;
    Ok(used.disposition)
}
