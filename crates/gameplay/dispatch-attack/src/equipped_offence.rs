//! Equipment modifiers and target selection for attack swings.

use crate::content::QualifiedNativeEntryRoom;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::{swing_draw, target_facts};
use oteryn_gameplay_combat_rules::resolution::equipped_offence::{EquippedOffence, FATAL_ROLL_MAX};
use oteryn_simulation_determinism::{GameplayDecisionRoot, SemanticTimeMicros};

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
) -> Option<i64> {
    if damage <= 0 || (!offence.rolls_critical() && offence.weapon_tier == 0) {
        return Some(damage);
    }
    let damage = u32::try_from(damage).ok()?;
    let damage = if offence.rolls_critical() {
        offence.critical(damage, critical_roll)
    } else {
        damage
    };
    let damage = if offence.weapon_tier > 0 {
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
        offence.fatal(damage, u64::try_from(roll).ok()?)
    } else {
        damage
    };
    Some(i64::from(damage))
}

/// Reuse target admission for each occupied flank tile; no generic radius or chain.
pub fn cleave_targets(
    (attacker, session, target): (ExactActorRef, GameSessionId, ExactActorRef),
    secure: bool,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    now: SemanticTimeMicros,
) -> Vec<ExactActorRef> {
    let Ok(from) = runtime.read_actor_position(attacker) else {
        return Vec::new();
    };
    let Ok(to) = runtime.read_actor_position(target) else {
        return Vec::new();
    };
    let (from, to) = (from.position(), to.position());
    let Some(tiles) = oteryn_gameplay_combat_rules::resolution::equipped_offence::cleave_tiles(
        (from.x, from.y),
        (to.x, to.y),
    ) else {
        return Vec::new();
    };
    let visible = runtime.visible_entities();
    let mut targets = Vec::new();
    for tile in tiles {
        for row in visible.creatures.iter().chain(if secure {
            [].iter()
        } else {
            visible.players.iter()
        }) {
            if row.actor == attacker || row.actor == target {
                continue;
            }
            let Ok(position) = runtime.read_actor_position(row.actor) else {
                continue;
            };
            let at = position.position();
            if at.floor != to.floor || (at.x, at.y) != tile {
                continue;
            }
            let Some(facts) = target_facts(runtime, room, attacker, session, row.actor, now) else {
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
