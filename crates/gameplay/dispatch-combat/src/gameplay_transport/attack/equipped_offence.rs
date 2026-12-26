//! PARITY-EQUIP-MODIFIERS-1: the worn equipment's critical hit on a drawn swing and its life and
//! mana leech on a committed creature hit.

use crate::content::QualifiedNativeEntryRoom;
use crate::foundation::CommandRef;
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::attack::drain;
use crate::gameplay_transport::attack::hex;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_gameplay_combat_rules::resolution::SwingWeapon;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::{
    FATAL_ROLL_MAX, leech_amount_for_targets,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::equipped_offence::HitModifiers;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    ActorAttack, swing_draw, target_facts,
};
use oteryn_simulation_determinism::{GameplayDecisionRoot, SemanticTimeMicros};
use sha2::Digest;

/// The attacker's installed offence and the current swing's event bonus.
pub fn attacker_offence(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> EquippedOffence {
    use oteryn_gameplay_foundation::scheduled_events;

    let Some(state) = states.get(runtime, actor, session) else {
        return EquippedOffence::default();
    };
    let mut offence = state.equipped_offence();
    let rates = scheduled_events::current_rates();
    offence.onslaught_bonus = rates
        .overload_profile
        .map_or(0, |event| event.onslaught_permyriad());
    offence.exaltation_overload = rates.overload_profile.is_none()
        && rates.exaltation_overload
        && runtime.read_actor_position(actor).is_ok_and(|snapshot| {
            let position = snapshot.position();
            scheduled_events::exaltation_overload_allowed_at(position.x, position.y)
        });
    let (life, mana) = crate::gameplay_transport::item_spell_augments::world_event_leech(runtime);
    offence.life_leech = offence.life_leech.saturating_add(life);
    offence.mana_leech = offence.mana_leech.saturating_add(mana);
    offence
}

/// Crystal player.cpp:7448-7458 applies Avatar critical skills to weapon swings.
pub fn apply_avatar_critical(
    offence: &mut EquippedOffence,
    state: &crate::spell::cast::PlayerSpellState,
    now: SemanticTimeMicros,
) {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    if let Some(ConditionValues::Attributes {
        critical_chance_percent,
        critical_extra_percentage_points,
        ..
    }) = state.owned_conditions().attributes_at(now.get())
    {
        let permyriad =
            |percent: u32| u16::try_from(percent.saturating_mul(100)).unwrap_or(u16::MAX);
        offence.critical_chance = offence
            .critical_chance
            .saturating_add(permyriad(critical_chance_percent));
        offence.critical_damage = offence
            .critical_damage
            .saturating_add(permyriad(critical_extra_percentage_points));
    }
}

/// `Combat::applyExtensions` (`combat.cpp:2724-2742`): a drawn swing meets the critical roll
/// before the target's defence, armor or the PvP halving. The caller supplies the attack's
/// shared tagged critical draw; target-specific damage draws remain independent. EQMOD2 then
/// draws the tier/amplified fatal hit and adds its rounded 60% bonus. `None` when a required draw cannot be made (fail closed).
pub fn critical_swing(
    offence: &EquippedOffence,
    root: &GameplayDecisionRoot,
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    damage: i64,
    critical_roll: u64,
) -> Option<(i64, bool)> {
    let rolls_fatal =
        offence.weapon_tier > 0 || offence.exaltation_overload || offence.onslaught_bonus > 0;
    if damage <= 0 || (!offence.rolls_critical() && !rolls_fatal) {
        return Some((damage, false));
    }
    let damage = u32::try_from(damage).ok()?;
    let damage = if offence.rolls_critical() {
        offence.critical(damage, critical_roll)
    } else {
        damage
    };
    let (damage, fatal) = if rolls_fatal {
        let roll = swing_draw(
            root,
            attacker,
            lineage,
            ordinal,
            b"fatal-hit",
            "attack.fatal-hit",
            0,
            FATAL_ROLL_MAX,
        )?;
        let roll = u64::try_from(roll).ok()?;
        // A successful fatal bonus rounds to at least one on positive damage.
        // Leave one point of headroom to detect it, then restore any saturated base.
        let basis = damage.min(u32::MAX - 1);
        let after_fatal = offence.fatal(basis, roll);
        (damage.max(after_fatal), after_fatal > basis)
    } else {
        (damage, false)
    };
    Some((i64::from(damage), fatal))
}

// Crystal 201189f8 src/utils/utils_definitions.hpp:141,195.
pub const CRITICAL_EFFECT: u16 = 173;

pub const FATAL_EFFECT: u16 = 230;

/// The hit effect of one drawn swing, from the same draws `critical_swing` uses.
/// Crystal 201189f8 src/game/game.cpp:8103-8106 gives a fatal hit precedence over
/// the critical one. `None` for an ordinal hit or when the fatal draw cannot be made.
pub fn hit_effect(
    offence: &EquippedOffence,
    root: &GameplayDecisionRoot,
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    critical_roll: u64,
) -> Option<u16> {
    if offence.weapon_tier > 0 || offence.exaltation_overload {
        let roll = swing_draw(
            root,
            attacker,
            lineage,
            ordinal,
            b"fatal-hit",
            "attack.fatal-hit",
            0,
            FATAL_ROLL_MAX,
        )?;
        // A successful roll adds the rounded 60% bonus even to a one-point hit.
        if offence.fatal(1, u64::try_from(roll).ok()?) > 1 {
            return Some(FATAL_EFFECT);
        }
    }
    (offence.rolls_critical() && critical_roll <= u64::from(offence.player_critical().0))
        .then_some(CRITICAL_EFFECT)
}

/// Only an applied owner receipt permits leech. The admitted attack supplies
/// its pre-Prey, pre-overkill damage; HP loss is not the leech basis. Both gains
/// use the existing compare-committed vitals write and cannot replay.
pub fn leech_hit(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    offence: &EquippedOffence,
    (damage, affected): (u32, usize),
    result: &crate::foundation::OwnerDamageResult,
) {
    if !result.applied || (offence.life_leech == 0 && offence.mana_leech == 0) {
        return;
    }
    let Some(next) = states.get(runtime, actor, session).and_then(|state| {
        state.after_leech(
            leech_amount_for_targets(damage, offence.life_leech, affected),
            leech_amount_for_targets(damage, offence.mana_leech, affected),
        )
    }) else {
        return;
    };
    let gained = states.get(runtime, actor, session).map_or(0, |before| {
        next.vitals().health.saturating_sub(before.vitals().health)
    });
    if states.commit(runtime, actor, session, next) {
        states.analyser.impact(actor, session, gained, None);
    }
}

/// Reuse target admission for each occupied flank tile; no generic radius or chain.
pub fn cleave_targets(
    entry: &ActorAttack,
    selected: &drain::SelectedSwing,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    now: SemanticTimeMicros,
) -> Vec<ExactActorRef> {
    if selected.weapon.ranged.is_some()
        || !matches!(selected.weapon.weapon, SwingWeapon::Melee { .. })
    {
        return Vec::new();
    }
    let Ok(from) = runtime.read_actor_position(entry.actor) else {
        return Vec::new();
    };
    let Ok(to) = runtime.read_actor_position(selected.target) else {
        return Vec::new();
    };
    let (from, to) = (from.position(), to.position());
    let Some(tiles) = oteryn_gameplay_combat_rules::resolution::equipped_offence::cleave_tiles(
        (from.x, from.y),
        (to.x, to.y),
    ) else {
        return Vec::new();
    };
    // A cleaved tile lies beside the attacker.
    let visible = runtime.visible_entities_near(from, 1);
    let mut targets = Vec::new();
    for tile in tiles {
        for row in visible.creatures.iter().chain(if entry.modes.secure {
            [].iter()
        } else {
            visible.players.iter()
        }) {
            if row.actor == entry.actor || row.actor == selected.target {
                continue;
            }
            let Ok(position) = runtime.read_actor_position(row.actor) else {
                continue;
            };
            let at = position.position();
            if at.floor != to.floor || (at.x, at.y) != tile {
                continue;
            }
            let Ok(facts) = target_facts(runtime, room, entry.actor, entry.session, row.actor, now)
            else {
                continue;
            };
            if facts.present_and_visible
                && facts.attackable_kind
                && facts.alive
                && facts.same_floor
                && facts.distance <= 1
                && !facts.attacker_in_protection_zone
                && !facts.target_in_protection_zone
                && !facts.attacker_reentry_protected
                && !facts.target_reentry_protected
            {
                targets.push(row.actor);
            }
        }
    }
    targets
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub fn publish_hit_modifiers(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (attacker, session): (ExactActorRef, GameSessionId),
        (target, position): (ExactActorRef, Option<MovementLocalPosition>),
        occurrence: &str,
        modifiers: HitModifiers,
    ) {
        let HitModifiers {
            critical,
            fatal,
            perfect_shot,
        } = modifiers;
        if !critical && !fatal && !perfect_shot {
            return;
        }

        let trace_id = hex(&sha2::Sha256::new()
            .chain_update(occurrence.as_bytes())
            .chain_update(target.placement_identity())
            .finalize()[..16]);
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &Line::new(Level::Info, "gameplay_transport", "combat_hit_modifiers")
                .trace(&trace_id)
                .field(
                    "critical",
                    FieldValue::Token(if critical { "true" } else { "false" }),
                )
                .field(
                    "fatal",
                    FieldValue::Token(if fatal { "true" } else { "false" }),
                )
                .field(
                    "perfect_shot",
                    FieldValue::Token(if perfect_shot { "true" } else { "false" }),
                ),
        );

        // Crystal game.cpp:8103-8106 and utils_definitions.hpp:141,195.
        let effect_id = if fatal {
            230
        } else if critical {
            173
        } else {
            0
        };
        if let Some(position) = position {
            states
                .sounds
                .record_item_effect(runtime, attacker, position, effect_id, false);
        }
        // Crystal adds the label to attacker feedback, with no perfect-shot magic effect.
        if perfect_shot {
            self.states
                .chat
                .push_system_feedback(session, "perfect shot");
        }
    }
}
