//! Part of `gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::targets`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::cast_reads::CastReads;
use crate::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::{
    SpatialPhase, TargetPhase,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::reject;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::gameplay_transport::pvp_live::SpellPvp;
use crate::spell::OperationalCastFacts;
use crate::spell::SpellDefinition;
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::{ChainCreature, ChainStart};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::reach_refusal;
use oteryn_gameplay_spell_rules::ordinary_combat::World;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::BTreeSet;

/// Whether the cast asks the PvP rule about the players it hits. Direct damage and the
/// single-target paralyze rune share the real PvP legality owner.
pub fn judges_players(
    spell: &SpellDefinition,
    profile: &crate::spell::executable_catalog::OperationalProfile,
) -> bool {
    spell.aggressive
        && spell.chain.is_none()
        && profile.dependencies.effects.iter().all(|e| {
            e.operation == "damage"
                || (matches!(
                    spell.carrier,
                    crate::spell::Carrier::Rune { item: 3165, .. }
                ) && e.operation == "condition"
                    && e.condition.as_ref().is_some_and(|c| c.kind == "paralyze"))
        })
        && profile
            .dependencies
            .abilities
            .iter()
            .all(|a| a.chain.is_none())
}

#[allow(clippy::too_many_arguments)]
pub async fn qualify_targets(
    reads: &mut CastReads<'_, '_>,
    owner: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    profile: &crate::spell::executable_catalog::OperationalProfile,
    actor: ExactActorRef,
    named: Option<(ExactActorRef, &ParameterSpellCastIntent)>,
    pvp: SpellPvp<'_>,
    players: &[(ExactActorRef, GameSessionId, PlayerSpellState)],
    creatures: &[crate::foundation::CompanionSnapshot],
    spatial: SpatialPhase,
    now: SemanticTimeMicros,
) -> Result<TargetPhase, SpellCastDisposition> {
    let SpatialPhase {
        direction_available,
        caster_position,
        origin,
        facing,
        bindings,
        chain_creatures,
        sight_origin,
        tiles,
        hit_tiles,
        sight,
        attack_target_actor,
        attack_target_tile,
        caster_protection,
    } = spatial;
    let mut pvp_targets = Vec::new();
    let mut equipment = Vec::new();
    let basic_pvp = judges_players(spell, profile);
    if basic_pvp {
        for (target, session, _) in players {
            // Who stands elsewhere is not hit, so nothing is read about them.
            let hit = chain_creatures.iter().any(|c| {
                c.id == u64::from(target.actor_local_id()) && hit_tiles.contains(&c.position)
            });
            if *target == actor || !hit {
                continue;
            }
            let Some(tx) = reads.stored() else {
                return reject();
            };
            if let Ok(facts) = crate::gameplay_transport::pvp_live::legal_player(
                tx, owner.root, authority, runtime, states, room, objects, actor, *target, pvp,
            )
            .await
            {
                if profile
                    .dependencies
                    .effects
                    .iter()
                    .any(|effect| effect.operation == "damage")
                    && let Some(gear) = owner
                        .capture_spell_equipment(
                            tx,
                            &facts,
                            *target,
                            *session,
                            runtime.content_pin().server_artifact_digest(),
                        )
                        .await?
                {
                    equipment.push(gear);
                }
                pvp_targets.push((*target, facts.target_black));
            }
        }
    }
    let mut legal_summons = BTreeSet::new();
    // Use the ordinary PvP spell lane. Delayed chain hits have a separate owner.
    if basic_pvp {
        let summon_candidates: Vec<_> = chain_creatures
            .iter()
            .filter_map(|candidate| {
                let summon = creatures
                    .iter()
                    .find(|summon| u64::from(summon.actor.actor_local_id()) == candidate.id)?;
                let master = summon.state.master?;
                let summon_tile = tiles
                    .get(&candidate.position)
                    .filter(|_| hit_tiles.contains(&candidate.position))?;
                let (_, _, owner) = players.iter().find(|(player, session, _)| {
                    *player == master.actor && *session == master.session
                })?;
                (master.actor != actor
                    && summon.health > 0
                    && summon.state.policy.flags.attackable
                    && owner.vitals().health > 0
                    && !states.is_dead(master.actor)
                    && !runtime
                        .actor_staff_visibility(master.actor)
                        .is_ok_and(|f| f.0)
                    && !runtime.is_tibiadrome(master.actor)
                    && summon_tile.present
                    && !summon_tile.floor_change
                    && !summon_tile.solid
                    && !summon_tile.protection)
                    .then_some((
                        candidate.id,
                        summon.position,
                        master,
                        owner.character_facts().level,
                    ))
            })
            .collect();
        if !caster_protection
            && !runtime.is_tibiadrome(actor)
            && !runtime.actor_staff_visibility(actor).is_ok_and(|f| f.0)
            && !summon_candidates.is_empty()
        {
            use crate::durability::pvp_live::read_live_pvp_in_transaction;
            use crate::spell::world_execution::qualified_combat_tile_in_transaction;
            use oteryn_gameplay_combat_rules::pvp::PvpActor;
            use oteryn_gameplay_combat_rules::pvp::PvpTarget;

            let Some(tx) = reads.stored() else {
                return reject();
            };
            let source_tile = qualified_combat_tile_in_transaction(
                tx,
                authority,
                room,
                runtime,
                objects,
                runtime
                    .read_actor_position(actor)
                    .map_err(|_| SpellCastDisposition::Rejected)?
                    .position(),
            )
            .await
            .map_err(|_| SpellCastDisposition::TargetIllegal)?;
            let source = states
                .get(runtime, actor, authority.game_session_id())
                .ok_or(SpellCastDisposition::TargetIllegal)?;
            let source_tile = (source_tile.protection_zone(), source_tile.no_pvp_zone());
            for (summon_id, summon_position, master, level) in summon_candidates {
                let Ok(facts) = read_live_pvp_in_transaction(
                    tx,
                    owner.root,
                    authority,
                    runtime,
                    actor,
                    master.actor,
                    master.session,
                )
                .await
                else {
                    continue;
                };
                let Ok(target_tile) = qualified_combat_tile_in_transaction(
                    tx,
                    authority,
                    room,
                    runtime,
                    objects,
                    summon_position,
                )
                .await
                else {
                    continue;
                };
                let attacker = PvpActor {
                    level: source.character_facts().level,
                    in_protection_zone: source_tile.0,
                    on_no_pvp_tile: source_tile.1,
                    post_login_immune: facts.post_login_immune,
                    black_skull: facts.actor_black,
                    secure_mode: pvp.modes.modes.secure,
                    expert_mode: crate::gameplay_transport::pvp_expert::effective_mode(
                        pvp.modes.expert,
                        facts.actor_black,
                    ),
                };
                let owner = PvpTarget {
                    level,
                    in_protection_zone: target_tile.protection_zone(),
                    on_no_pvp_tile: target_tile.no_pvp_zone(),
                    marked: facts.marked,
                };
                if oteryn_gameplay_spell_rules::ordinary_combat::summon_owner_allows_hit(
                    facts.world,
                    &attacker,
                    &owner,
                    &facts.relation,
                ) {
                    legal_summons.insert(summon_id);
                }
            }
        }
    }
    let legal = chain_creatures
        .iter()
        .filter(|c| {
            let Some(t) = tiles.get(&c.position) else {
                return false;
            };
            if !t.present || t.floor_change || t.solid {
                return false;
            }
            if spell.aggressive {
                creatures
                    .iter()
                    .find(|m| u64::from(m.actor.actor_local_id()) == c.id)
                    .is_some_and(|m| {
                        m.health > 0
                            && m.state.master.is_none()
                            && m.state.policy.flags.attackable
                            && !t.protection
                            && !caster_protection
                    })
                    || legal_summons.contains(&c.id)
                    || pvp_targets
                        .iter()
                        .any(|(a, _)| u64::from(a.actor_local_id()) == c.id)
            } else {
                true
            }
        })
        .map(|c| c.id)
        .collect::<BTreeSet<_>>();
    let selected = if matches!(
        intent.target,
        SpellTarget::Position(_) | SpellTarget::AttackTarget
    ) {
        chain_creatures
            .iter()
            .filter(|c| {
                attack_target_actor.is_none_or(|t| u64::from(t.actor_local_id()) == c.id)
                    && c.position == attack_target_tile.unwrap_or(origin)
                    && legal.contains(&c.id)
                    && named.is_none_or(|(a, _)| u64::from(a.actor_local_id()) == c.id)
            })
            .min_by_key(|c| c.id)
    } else {
        None
    };
    let selected_actor = selected.and_then(|c| bindings.iter().find(|b| b.source_id == c.id));
    // A position or player name cannot bypass direct-target visibility. Untargeted
    // area effects still resolve their tiles, including unseen occupants.
    if (profile.header.targeting.needs_target
        || named.is_some()
        || intent.target == SpellTarget::AttackTarget)
        && selected_actor
            .is_some_and(|target| states.player_hidden_from(runtime, actor, target.actor, now))
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if let Some(target) = attack_target_tile
        && (selected_actor.is_none()
            || !(caster_position == target || sight.contains(&(caster_position, target)))
            || reach_refusal(
                profile,
                (caster_position.x, caster_position.y, caster_position.floor),
                (target.x, target.y, target.floor),
            )
            .is_some())
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if named.is_some_and(|(a, _)| selected_actor.is_none_or(|b| b.actor != a)) {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if selected_actor.is_some_and(|t| t.actor == actor) && !profile.header.targeting.allow_on_self {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    // Name-directed healing uses player owners; rune self/own-summon rules
    // remain explicitly owned by allowed_targets and the actual master binding.
    if profile.header.targeting.parameter == "player_name"
        && selected_actor.is_some_and(|t| runtime.contains_live_creature(t.actor))
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let target = selected.map(|c| crate::spell::target::CastTarget {
        caster: u64::from(actor.actor_local_id()),
        creature: c.id,
        actor: c.actor.clone(),
        master: creatures
            .iter()
            .find(|m| u64::from(m.actor.actor_local_id()) == c.id)
            .and_then(|m| m.state.master.map(|m| u64::from(m.actor.actor_local_id()))),
    });
    // Self origin satisfies target qualification without adding the caster to damage selection.
    let target = if intent.target == SpellTarget::SelfOrigin {
        let caster = u64::from(actor.actor_local_id());
        Some(crate::spell::target::CastTarget {
            caster,
            creature: caster,
            actor: crate::spell::combat_execution::actor_atom(actor),
            master: None,
        })
    } else {
        target
    };
    let operational = OperationalCastFacts {
        caster_position,
        target_position: matches!(
            intent.target,
            SpellTarget::Position(_) | SpellTarget::AttackTarget | SpellTarget::SelfOrigin
        )
        .then_some(origin),
        target,
        line_of_sight_clear: Some(
            caster_position == origin || sight.contains(&(caster_position, origin)),
        ),
        direction_available,
        wheel_unlocked: None,
        in_protection_zone: caster_protection,
        target_tile_solid: tiles.get(&origin).map(|t| t.solid),
        target_tile_creature: Some(chain_creatures.iter().any(|c| c.position == origin)),
    };
    let world = World {
        origin,
        sight_origin,
        direction: facing,
        caster: ChainCreature {
            id: u64::from(actor.actor_local_id()),
            actor: crate::spell::combat_execution::actor_atom(actor),
            position: caster_position,
        },
        creatures: chain_creatures,
        legal,
        sight,
        tiles,
    };
    let chain_start = ChainStart {
        target: selected_actor.map(|b| b.source_id),
        attacked: None,
    };
    Ok(TargetPhase {
        world,
        operational,
        pvp_targets,
        equipment,
        chain_start,
        bindings,
    })
}
