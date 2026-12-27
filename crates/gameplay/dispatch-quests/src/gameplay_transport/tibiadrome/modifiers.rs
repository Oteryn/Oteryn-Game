//! A source-qualified context owns modifier policy; the legacy hall is never its proof.

pub mod actions;
pub mod hazards;
#[cfg(any(test, feature = "test-support"))]
pub mod test_context;

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::tibiadrome::modifiers::actions::apply;
use crate::gameplay_transport::tibiadrome::modifiers::hazards::publish_hazard;
use crate::gameplay_transport::tibiadrome::{entry_room, walkable};
use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::Battle;
use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::modifiers::{
    ModifierOwner, PendingEffect,
};
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::{
    DromeCreatureRole, DromeModifierEffect as Effect, DromeModifierState, DromeParticipant,
    drome_rotation_modifiers,
};

/// Build a run from the durable rotation and the current Channel's admitted map and pool.
pub fn qualified_context(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    run: [u8; 16],
    rotation: u32,
    center: MovementLocalPosition,
) -> Option<ModifierOwner> {
    let room = entry_room(owner, runtime, center)?;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(context) = test_context::context(owner, runtime, run, 1, center) {
        return Some(context);
    }

    for role in DromeCreatureRole::ALL {
        let policy = runtime.companion_policy(role.key()).ok()?;
        // The generic lookup also accepts display names. Drome requires exact native keys.
        if policy.definition_key != role.key() {
            return None;
        }
    }

    let state = DromeModifierState::new(
        drome_rotation_modifiers(rotation),
        run,
        1,
        room,
        owner.owner_now().get(),
    )
    .ok()?;
    Some(ModifierOwner {
        state,
        pending: Vec::new(),
        ordinal: 0,
        melee_ordinal: 0,
        admission_size: None,
        hazards: Vec::new(),
    })
}

pub fn tick(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    battle: &mut Battle,
    players: &[(ExactActorRef, GameSessionId)],
) {
    let Some(modifiers) = &mut battle.modifiers else {
        return;
    };
    let participants = participants(runtime, players);
    let now = owner.owner_now();
    let all_dead = !battle.opponents.is_empty()
        && battle.opponents.iter().all(|target| {
            runtime
                .borrow_combat_death()
                .projected_death(*target)
                .is_ok()
        });
    if all_dead {
        // Death callbacks settle before the clear; future wave timers do not outlive the wave.
        modifiers.pending.retain(|effect| {
            matches!(
                effect.effect,
                Effect::CurrentHealthDamage {
                    percent: 25 | 40,
                    ..
                }
            )
        });
    } else {
        modifiers.pending.extend(
            modifiers
                .state
                .tick(battle.wave, now.get(), &participants, |at| {
                    walkable(owner, runtime, at) && runtime.native_summon_cell_free(at)
                })
                .into_iter()
                .map(PendingEffect::ordinary),
        );
    }
    let mut states = owner.states.spell_states.try_lock().ok();
    modifiers
        .hazards
        .retain(|hazard| hazard.expires_at_micros > now.get());
    let mut retained = Vec::new();
    for pending in std::mem::take(&mut modifiers.pending) {
        match &pending.effect {
            Effect::Mark {
                kind,
                positions,
                resolves_at,
            } => {
                if publish_hazard(owner, runtime, modifiers, *kind, positions, *resolves_at) {
                    continue;
                }
                retained.push(pending);
                continue;
            }
            Effect::Seed {
                kind,
                position,
                resolves_at,
            } => {
                if publish_hazard(owner, runtime, modifiers, *kind, &[*position], *resolves_at) {
                    continue;
                }
                retained.push(pending);
                continue;
            }
            _ => {}
        }
        let applied = apply(
            owner,
            runtime,
            states.as_deref_mut(),
            Recipients {
                opponents: &battle.opponents,
                players,
                death_source: pending.death_source,
            },
            modifiers.ordinal,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            pending.effect.clone(),
        );
        if applied {
            modifiers.ordinal = modifiers.ordinal.saturating_add(1);
        } else {
            retained.push(pending);
        }
    }
    modifiers.pending = retained;
}

pub fn deaths(
    runtime: &mut ChannelRuntimeV1,
    battle: &mut Battle,
    players: &[(ExactActorRef, GameSessionId)],
) {
    let Some(modifiers) = &mut battle.modifiers else {
        return;
    };
    let participants = participants(runtime, players);
    for target in &battle.opponents {
        if runtime
            .borrow_combat_death()
            .projected_death(*target)
            .is_err()
        {
            continue;
        }
        if battle.modifier_deaths.contains(target) {
            continue;
        }
        battle.modifier_deaths.push(*target);
        let Ok(at) = runtime.read_actor_position(*target) else {
            continue;
        };
        let hitter = runtime.tibiadrome_last_hitter(*target).and_then(|actor| {
            runtime
                .read_actor_position(actor)
                .ok()
                .map(|position| DromeParticipant {
                    actor,
                    position: position.position(),
                })
        });
        modifiers.pending.extend(
            modifiers
                .state
                .death_at(at.position(), hitter, &participants)
                .into_iter()
                .map(|effect| PendingEffect {
                    effect,
                    death_source: Some(*target),
                }),
        );
    }
}

pub fn participants(
    runtime: &ChannelRuntimeV1,
    players: &[(ExactActorRef, GameSessionId)],
) -> Vec<DromeParticipant> {
    let mut participants: Vec<_> = players
        .iter()
        .filter_map(|(actor, session)| {
            runtime.player_control_facts(*actor, *session).ok()?;
            Some(DromeParticipant {
                actor: *actor,
                position: runtime.read_actor_position(*actor).ok()?.position(),
            })
        })
        .collect();
    participants.sort_by_key(|player| player.actor.placement_identity());
    participants
}

pub struct Recipients<'a> {
    pub opponents: &'a [ExactActorRef],
    pub players: &'a [(ExactActorRef, GameSessionId)],
    pub death_source: Option<ExactActorRef>,
}

pub fn melee(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    source: ExactActorRef,
) {
    // This callback runs only after the existing native melee owner admitted the attack.
    let _ = runtime.drome_role_attack_started(source, owner.owner_now().get());
    let Ok(live) = owner.states.tibiadrome.live.lock() else {
        return;
    };
    let mut visited = std::collections::HashSet::new();
    for current in live.values() {
        if !visited.insert(current.run) {
            continue;
        }
        let Ok(mut battle) = current.battle.lock() else {
            continue;
        };
        if battle.ended || battle.preparing || !battle.opponents.contains(&source) {
            continue;
        }
        let players: Vec<_> = live
            .iter()
            .filter(|(_, member)| !member.ended && member.run == current.run)
            .map(|(session, member)| (member.actor, *session))
            .collect();
        let participants = participants(runtime, &players);
        let Ok(at) = runtime.read_actor_position(source) else {
            continue;
        };
        let Some(modifiers) = &mut battle.modifiers else {
            continue;
        };
        let Some(draw) = modifiers.state.melee_draw(modifiers.melee_ordinal) else {
            continue;
        };
        modifiers.melee_ordinal = modifiers.melee_ordinal.saturating_add(1);
        modifiers.pending.extend(
            modifiers
                .state
                .melee(source, at.position(), draw, &participants, |at| {
                    walkable(owner, runtime, at) && runtime.native_summon_cell_free(at)
                })
                .into_iter()
                .map(PendingEffect::ordinary),
        );
    }
}
