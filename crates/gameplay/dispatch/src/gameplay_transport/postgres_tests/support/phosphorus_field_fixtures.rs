//! Native scheduled Phosphorus curse and served movement over its cleansing surface.
use super::fixture::debug;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use std::time::Duration;

pub(super) const NAME: &str = "make-believe-phosphorus-field";
pub(super) const START: Position = Position {
    x: 33744,
    y: 32753,
    floor: -15,
};
const FIELD: TilePos = TilePos {
    x: 33745,
    y: 32753,
    floor: -15,
};
const CAST_CELL: Position = Position {
    x: 33744,
    y: 32754,
    floor: -15,
};
const CURSE: &str = "oteryn:effect.spell.phosphorus_curse.effect-condition-1";
const BOSS: &str = "oteryn:creature.phosphorus_final";
const SHIMMERING_FIELD: u16 = 54636;

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, START, &[CAST_CELL])
}

pub(super) async fn is_cursed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<bool> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor.ok_or("Phosphorus target")?;
    let player = states
        .get(&runtime, actor, admitted.game_session_id)
        .ok_or("current target state")?;
    Ok(player
        .owned_conditions()
        .instances()
        .iter()
        .any(|condition| condition.definition().key() == CURSE))
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    super::shards_research_fixtures::enable_native_views(owner, admitted)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let visible_field = |map: &crate::map::boot::BundleMap| {
        map.facts.movement_items(FIELD).into_iter().any(|entry| {
            entry.facts.appearance_id == SHIMMERING_FIELD
                && entry.facts.bound
                && !entry.facts.pickupable
        })
    };
    assert!(!visible_field(
        owner.bundle_map().ok_or("published Phosphorus room")?
    ));
    assert!(!is_cursed(owner, admitted).await?);
    let boss = {
        let mut runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin().clone();
        runtime
            .realize_native_qualification_spawn(pin, BOSS, local(CAST_CELL))
            .map_err(debug)?
            .actor
    };
    for _ in 0..12 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_millis(
                crate::ai_think::CREATURE_THINK_INTERVAL_MILLIS,
            ))
            .ok_or("Phosphorus cast clock")?;
        owner.drain_monster_melee().await;
    }
    assert!(owner.runtime.lock().await.contains_live_creature(boss));
    assert!(is_cursed(owner, admitted).await?);
    assert!(visible_field(
        owner.bundle_map().ok_or("published Phosphorus room")?
    ));
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    assert!(!is_cursed(owner, admitted).await?);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(20))
        .ok_or("Phosphorus field clock")?;
    let map = owner.bundle_map().ok_or("published Phosphorus room")?;
    map.facts.expire_movement_items(owner.owner_now().get());
    assert!(
        !map.facts
            .movement_items(FIELD)
            .iter()
            .any(|entry| entry.facts.appearance_id == SHIMMERING_FIELD)
    );
    Ok(())
}
