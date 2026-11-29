//! Qualified pre-Prey, pre-HP-cap direct-spell leech inputs. No client fields,
//! random re-rolls, or new persistence surface; the cast retains these on retry.
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::attack::charm_combat;
use crate::spell::combat_batch::{Error, OwnerCombatBatch, OwnerCombatChange};
use crate::spell::magnitude_owner::PreparedMagnitudeOwner;
use oteryn_gameplay_progression::charm_effects::{
    CharmCatalogueRead, CharmEffectOutcome, CharmHitSource, CharmHookEvent,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

pub(in crate::gameplay_transport) use crate::spell::delayed_execution::SpellLeechTarget as Target;

#[allow(
    clippy::too_many_arguments,
    reason = "cast, actor, catalogue and deterministic provenance remain explicit"
)]
pub(in crate::gameplay_transport) fn capture(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    catalogue: &dyn CharmCatalogueRead,
    batch: &OwnerCombatBatch,
    rates: (u32, u32),
    magnitude: Option<&PreparedMagnitudeOwner>,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
) -> Result<Vec<Target>, Error> {
    if batch.effects.len() > crate::foundation::runtime_actor_spell_types::MAX_EFFECTS {
        return Err(Error::TooManyEffects);
    }
    let suppress_charms = batch.anchor.is_none()
        && serde_json::from_slice::<serde_json::Value>(&batch.binding).is_ok_and(|binding| {
            binding["delayed_strike_due"] == true
                && binding["spell"]["execution"]["native_behavior"]["parameters"]["suppress_charms"]
                    == true
        });
    let mut targets = Vec::new();
    targets
        .try_reserve(batch.effects.len())
        .map_err(|_| Error::AllocationFailed)?;
    for effect in &batch.effects {
        let damage = match effect.change {
            OwnerCombatChange::Damage { magnitude, .. } => magnitude,
            OwnerCombatChange::DamageWithHealing { damage, .. } => damage,
            _ => continue,
        };
        let mut target_rates = rates;
        if !suppress_charms && let Ok(creature) = runtime.companion_snapshot(effect.target) {
            let outcomes = charm_combat::evaluate(
                states,
                runtime,
                catalogue,
                batch.caster,
                batch.command.game_session_id(),
                &creature.state.policy.definition_key,
                root,
                occurrence,
                CharmHookEvent::LeechCalculation {
                    source: CharmHitSource::CharacterAttack,
                },
            );
            for outcome in &outcomes {
                let (rate, percent) = match charm_combat::effect(outcome) {
                    Some(CharmEffectOutcome::LifeLeechBonus { percent }) => {
                        (&mut target_rates.0, percent)
                    }
                    Some(CharmEffectOutcome::ManaLeechBonus { percent }) => {
                        (&mut target_rates.1, percent)
                    }
                    _ => continue,
                };
                // Match the existing auto-attack contract: a charm augments,
                // rather than creates, the corresponding ordinary leech skill.
                if *rate > 0 {
                    *rate = rate.saturating_add(percent.hundredths());
                }
            }
        }
        targets.push(Target {
            target: effect.target,
            ordinal: effect.sub_ordinal,
            damage: runtime
                .contains_live_creature(effect.target)
                .then(|| u32::try_from(damage.max(0)).unwrap_or(u32::MAX)),
            rates: target_rates,
            affected: magnitude
                .and_then(|owner| owner.leech_target_count(effect.target))
                .unwrap_or(0),
        });
    }
    let fallback = targets.len();
    for target in &mut targets {
        if target.affected == 0 {
            target.affected = fallback;
        }
    }
    Ok(targets)
}

/// Apply the same native health-change callback as the physical damage owner,
/// but to the retained pre-Prey magnitude before HP clipping. A batch receipt's
/// health_before includes earlier hits in that batch. DamageWithHealing restores
/// capped HP before its damage callback; match that order without mutating a slot.
/// This is called only beside an applied (or staged-to-apply) owner receipt.
pub(in crate::gameplay_transport) fn owner_damage_basis(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    damage: u32,
    health_before: i64,
    healing: i64,
) -> Result<u32, Error> {
    let damage = owner_damage_amount(runtime, target, i64::from(damage), health_before, healing)?;
    u32::try_from(damage).map_err(|_| Error::InvalidMagnitude)
}

pub(in crate::gameplay_transport) fn owner_damage_amount(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    damage: i64,
    health_before: i64,
    healing: i64,
) -> Result<i64, Error> {
    if healing < 0 {
        return Err(Error::InvalidMagnitude);
    }
    let Some(tag) = runtime.soulpit_variant(target) else {
        return Ok(damage);
    };
    let maximum = runtime
        .companion_snapshot_including_dead(target)?
        .maximum_health;
    let at_damage = health_before.saturating_add(healing).min(maximum);
    Ok(tag.incoming_health_change(damage, at_damage, maximum)?)
}
