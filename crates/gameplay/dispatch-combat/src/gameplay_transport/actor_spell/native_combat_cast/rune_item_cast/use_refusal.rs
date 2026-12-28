//! Diagnose a native refusal using the same current owners and authored legality checks.

use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::foundation::ChannelRuntimeV1;
use crate::spell::SpellDefinition;
use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality as legality;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use sqlx::{Postgres, Transaction};

/// Preserve the USE distinctions that the spell wire intentionally folds into
/// TargetIllegal/Rejected. Read the same current owners in the same transaction;
/// this diagnoses a refusal and never authorizes or prepares another cast.
#[allow(clippy::too_many_arguments)]
pub async fn use_refusal(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &crate::world_runtime::LocalObjectRuntime,
    spell: &SpellDefinition,
    actor: crate::foundation::ExactActorRef,
    intent: &ItemSpellCastIntent,
    legacy: &oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse,
    reason: oteryn_protocol_oteryn::actor_spell::SpellCastDisposition,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    staged: Option<&crate::gameplay_transport::actor_spell::native_combat_cast::native_animate_read::AnimateTiles>,
) -> oteryn_protocol_oteryn::world_object::UseDisposition {
    use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition as S;
    use oteryn_protocol_oteryn::actor_spell::SpellTarget;
    use oteryn_protocol_oteryn::world_object::UseDisposition as U;
    let session = authority.game_session_id();
    let Some(state) = states.get(runtime, actor, session) else {
        return U::Rejected;
    };
    if crate::spell::cast::admit_condition_gates(state, spell, now).is_err() {
        return U::RequirementNotMet;
    }
    if !matches!(reason, S::Rejected | S::TargetIllegal | S::TargetRequired) {
        return crate::gameplay_transport::rune_use_bridge::spell_disposition(reason);
    }
    if spell.aggressive
        && runtime
            .current_player_reentry_protection(actor, session, now.get())
            .unwrap_or(true)
    {
        return U::TargetIllegal;
    }
    let Ok(position) = runtime.read_actor_position(actor) else {
        return U::Rejected;
    };
    let from =
        oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile(
            position.position(),
        );
    let source = match staged {
        Some(tiles) => tiles.get(from),
        None => {
            crate::gameplay_transport::actor_spell::native_combat_cast::read_tile(
                tx, authority, room, runtime, objects, from,
            )
            .await
        }
    };
    let Ok(source) = source else {
        return U::Rejected;
    };
    let Some(profile) = spell.authored.as_ref() else {
        return U::Rejected;
    };
    if legality::protection_rejected(profile, source.protection) {
        return U::ProtectionZone;
    }
    let target = match intent.intent.target {
        SpellTarget::Position(p) => Some(crate::spell::chain::TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        }),
        SpellTarget::AttackTarget => legacy.creature.and_then(|wanted| {
            crate::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::resolve_attack_target(
                runtime,
                states,
                spell,
                actor,
                position.position(),
                wanted,
                now,
            )
            .map(|(_, tile)| tile)
        }),
        SpellTarget::None => Some(from),
        SpellTarget::SelfOrigin => None,
    };
    if let Some(target) = target {
        match legality::reach_refusal(
            profile,
            (from.x, from.y, from.floor),
            (target.x, target.y, target.floor),
        ) {
            Some(legality::PositionRefusal::Range) => return U::TooFar,
            Some(legality::PositionRefusal::Spatial) => return U::TargetIllegal,
            None => (),
        }
        let tile = match staged {
            Some(tiles) => tiles.get(target),
            None => {
                crate::gameplay_transport::actor_spell::native_combat_cast::read_tile(
                    tx, authority, room, runtime, objects, target,
                )
                .await
            }
        };
        let Ok(tile) = tile else {
            return U::Rejected;
        };
        if legality::protection_rejected(profile, tile.protection)
            || !tile.present
            || tile.floor_change
        {
            return U::TargetIllegal;
        }
        let mut sight_clear = true;
        if reason == S::Rejected {
            let Ok(steps) = crate::gameplay_transport::actor_spell::native_combat_cast::sight_steps(
                from, target,
            ) else {
                return U::Rejected;
            };
            for (position, exempt) in steps {
                if exempt {
                    continue;
                }
                let tile = match staged {
                    Some(tiles) => tiles.get(position),
                    None => {
                        crate::gameplay_transport::actor_spell::native_combat_cast::read_tile(
                            tx, authority, room, runtime, objects, position,
                        )
                        .await
                    }
                };
                let Ok(tile) = tile else {
                    return U::Rejected;
                };
                if tile.projectile {
                    sight_clear = false;
                    break;
                }
            }
        }
        let on_target = crate::foundation::MovementLocalPosition {
            x: target.x,
            y: target.y,
            floor: target.floor,
        };
        let occupied = runtime
            .positioned_actors_near(on_target, 0)
            .is_ok_and(|actors| {
                actors
                    .iter()
                    .any(|(_, p, _)| oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile(p.position()) == target)
            });
        match legality::position_refusal(
            profile,
            (from.x, from.y, from.floor),
            (target.x, target.y, target.floor),
            Some(sight_clear),
            Some(tile.solid),
            Some(occupied),
        ) {
            Some(legality::PositionRefusal::Range) => return U::TooFar,
            Some(legality::PositionRefusal::Spatial) => return U::TargetIllegal,
            None => (),
        }
    }
    crate::gameplay_transport::rune_use_bridge::spell_disposition(reason)
}
