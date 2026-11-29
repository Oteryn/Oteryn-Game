use super::super::ordinary_combat::{Aim, aim_point};
use super::*;
use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::reach_refusal;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(in super::super) fn held_origin(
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
