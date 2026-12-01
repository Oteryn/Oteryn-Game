//! Charm effects applied by both auto-attacks and their other combat consumers.

use crate::combat_attack::AttackConstants;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_progression::charm_effects::{
    CharmDamageKind, CharmEffectOutcome, CharmElement, CharmOutcome, CharmResult,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

pub fn effect(outcome: &CharmOutcome) -> Option<CharmEffectOutcome> {
    match outcome.result {
        CharmResult::Applied(effect)
        | CharmResult::FailedClosed {
            evaluated: effect, ..
        } => Some(effect),
        _ => None,
    }
}

pub fn bonuses(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    outcomes: &[CharmOutcome],
) {
    for outcome in outcomes {
        let (slot, percent, requires_existing_skill) = match effect(outcome) {
            Some(CharmEffectOutcome::CriticalHitChanceBonus { percent }) => {
                (&mut offence.critical_chance, percent, false)
            }
            Some(CharmEffectOutcome::CriticalExtraDamageBonus { percent }) => {
                (&mut offence.critical_damage, percent, false)
            }
            Some(CharmEffectOutcome::LifeLeechBonus { percent }) => {
                (&mut offence.life_leech, percent, true)
            }
            Some(CharmEffectOutcome::ManaLeechBonus { percent }) => {
                (&mut offence.mana_leech, percent, true)
            }
            _ => continue,
        };
        // CipSoft news 8421: critical chance and extra damage exist intrinsically
        // (5% / 10%) even when their additional equipment fields are zero.
        // Leech has no intrinsic amount, so its existing-skill rule is unchanged.
        if requires_existing_skill && *slot == 0 {
            continue;
        }
        *slot = slot.saturating_add(u16::try_from(percent.hundredths()).unwrap_or(u16::MAX));
    }
}

/// The committed hit's passive contributions. Secondary auto targets lose ordinary
/// leech. The supplied outcomes contain any eligible D186 charm effects.
pub fn committed_hit_bonuses(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    outcomes: &[CharmOutcome],
    off_target: bool,
) {
    let ordinary = (offence.life_leech, offence.mana_leech);
    // Eligibility uses the original installed skill. Zeroing it first would
    // also suppress the two D186 secondary-target charm exceptions.
    bonuses(offence, outcomes);
    if off_target {
        offence.life_leech = offence.life_leech.saturating_sub(ordinary.0);
        offence.mana_leech = offence.mana_leech.saturating_sub(ordinary.1);
    }
}

pub fn damage_amount(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    damage: CharmDamageKind,
    amount: u64,
    armor_draw: u64,
) -> Option<u32> {
    let snapshot = runtime.companion_snapshot(target).ok()?;
    let mut amount = u32::try_from(amount).unwrap_or(u32::MAX);
    if damage.reduced_by_armor {
        amount = oteryn_gameplay_combat_rules::resolution::player_armor_mitigated(
            AttackConstants::checked_in()?,
            amount,
            snapshot.state.policy.armor?,
            armor_draw,
        );
    }
    if !damage.ignores_resistances {
        let element = match damage.element {
            CharmElement::Physical => "physical",
            CharmElement::Fire => "fire",
            CharmElement::Earth => "earth",
            CharmElement::Energy => "energy",
            CharmElement::Ice => "ice",
            CharmElement::Holy => "holy",
            CharmElement::Death => "death",
        };
        amount = u32::try_from(
            oteryn_gameplay_combat_rules::resolution::creature_damage_response(
                &snapshot.state.policy,
                i64::from(amount),
                element,
            )?,
        )
        .ok()?;
    }
    Some(amount)
}

/// Cripple/Numb use the existing native actor condition owner and its immunity/CAS rules.
/// Canary 47dfd51f iobestiary.cpp:105-109,149-153; condition.cpp:2542-2553.
#[allow(
    clippy::too_many_arguments,
    reason = "native source, target, session and deterministic occurrence remain explicit"
)]
pub fn paralyse_creature(
    runtime: &mut ChannelRuntimeV1,
    source: ExactActorRef,
    session: GameSessionId,
    target: ExactActorRef,
    duration_ms: u32,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    now: u64,
) -> bool {
    use crate::foundation::{
        ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
        ConditionSourceKind, ConditionValues, SpeedRange,
    };
    let Ok(snapshot) = runtime.companion_snapshot(target) else {
        return false;
    };
    if snapshot.health <= 0 || snapshot.state.master.is_some() || snapshot.state.policy.is_familiar
    {
        return false;
    }
    let Ok(base_speed) = u16::try_from(snapshot.state.policy.base_speed) else {
        return false;
    };
    let Some(definition) = ConditionDefinition::new(
        "oteryn:charm.paralysis",
        1,
        ConditionValues::Speed {
            paralysis: true,
            range: SpeedRange {
                a_min: -1000,
                a_max: -1000,
                b_min: 0,
                b_max: 0,
            },
            duration_ms,
        },
    ) else {
        return false;
    };
    let facts = ApplicationFacts {
        now,
        base_speed,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: false,
        decision_root: root,
        occurrence,
    };
    let time = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
    let Ok(plan) = runtime.prepare_actor_condition(
        target,
        None,
        ActorConditionTransition::Apply {
            definition: &definition,
            source: ConditionSource {
                actor: source,
                session: Some(session),
                kind: ConditionSourceKind::Player,
            },
            immunities: &snapshot.state.policy.condition_immunities,
            facts,
        },
        time,
    ) else {
        return false;
    };
    matches!(runtime.commit_actor_condition(&plan, time), Ok(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;

    #[test]
    #[allow(clippy::expect_used, reason = "the fixed fixture percentage is valid")]
    fn charm_bonuses_augment_intrinsic_critical_but_require_existing_leech() {
        use oteryn_gameplay_progression::charm_effects::{
            CharmHook, CharmMissingSystem, CharmPercent,
        };
        let percent = CharmPercent::from_hundredths(400).expect("percent");
        let outcomes: Vec<_> = [
            CharmEffectOutcome::CriticalHitChanceBonus { percent },
            CharmEffectOutcome::CriticalExtraDamageBonus { percent },
            CharmEffectOutcome::LifeLeechBonus { percent },
            CharmEffectOutcome::ManaLeechBonus { percent },
        ]
        .into_iter()
        .map(|evaluated| CharmOutcome {
            charm_key: "fixture:charm".into(),
            stage: 1,
            hook: CharmHook::AttackHit,
            result: CharmResult::FailedClosed {
                reason: CharmMissingSystem::CriticalHit,
                evaluated,
            },
        })
        .collect();
        let mut empty = EquippedOffence::default();
        bonuses(&mut empty, &outcomes);
        assert_eq!(
            (
                empty.critical_chance,
                empty.critical_damage,
                empty.life_leech,
                empty.mana_leech
            ),
            (400, 400, 0, 0),
            "CipSoft 8421: both critical bonuses augment innate skills without Strike; no free leech"
        );
        assert_eq!(empty.player_critical(), (900, 1400));
        let mut equipped = EquippedOffence::from_sums(100, 5000, 100, 200);
        bonuses(&mut equipped, &outcomes);
        assert_eq!(
            (
                equipped.critical_chance,
                equipped.critical_damage,
                equipped.life_leech,
                equipped.mana_leech
            ),
            (500, 5400, 500, 600)
        );
    }
}
