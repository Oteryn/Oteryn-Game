//! Part of `gameplay_transport::actor_spell::native_combat_cast::delayed_strikes::grenade`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::{
    Aim, aim_point,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::plan_position;
use crate::spell::SpellDefinition;
use crate::spell::chain::TilePosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile;
use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::reach_refusal;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;

pub fn held_origin(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    caster: MovementLocalPosition,
    spell: &SpellDefinition,
    held: Option<EntityRef>,
    now: SemanticTimeMicros,
) -> Result<TilePosition, SpellCastDisposition> {
    let position = tile(caster);
    let target = aim_point(runtime, states, actor, caster, Aim::Target, held, now)?;
    Ok(target
        .filter(|&target| {
            spell.authored.as_ref().is_some_and(|profile| {
                reach_refusal(profile, plan_position(position), plan_position(target)).is_none()
            })
        })
        .unwrap_or(position))
}
