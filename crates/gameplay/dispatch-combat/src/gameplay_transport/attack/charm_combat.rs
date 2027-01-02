//! Charm consumers at the existing attack, leech and source damage seams.

use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::{
    effect, evaluate,
};
use oteryn_gameplay_progression::charm_effects::CharmHitSource;
use oteryn_gameplay_progression::charm_effects::{
    CharmCatalogueRead, CharmEffectOutcome, CharmHookEvent, CharmOutcome,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::{Digest, Sha256};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::source_vitals;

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

/// Feed passive Low Blow / Savage Blow into the real numerical spell owner.
/// No chance is rolled here: the qualified AoE owner retains its common roll.
#[allow(
    clippy::too_many_arguments,
    reason = "current actor, source catalogue and spell provenance stay explicit"
)]
pub fn select_spell_critical(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    actor: ExactActorRef,
    command: CommandRef,
    magnitude: &mut crate::spell::magnitude_owner::PreparedMagnitudeOwner,
) -> Result<(), crate::spell::combat_batch::Error> {
    use crate::spell::combat_batch::Error;
    let offence = crate::gameplay_transport::attack::equipped_offence::attacker_offence(
        states,
        runtime,
        actor,
        command.game_session_id(),
    );
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let hash = Sha256::new()
        .chain_update(b"oteryn:spell-passive-charm:v1")
        .chain_update(actor.placement_identity())
        .chain_update(command.command_id().get().to_le_bytes())
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    let occurrence = DecisionOccurrenceId::from_bytes(bytes);
    let mut selected = Vec::new();
    for (target, race) in magnitude.charm_targets() {
        let outcomes = evaluate(
            states,
            runtime,
            catalogue,
            actor,
            command.game_session_id(),
            race,
            &root,
            occurrence,
            CharmHookEvent::AttackDamageCalculation {
                source: oteryn_gameplay_progression::charm_effects::CharmHitSource::CharacterAttack,
            },
        );
        let mut augmented = offence.clone();
        bonuses(&mut augmented, &outcomes);
        let chance = augmented
            .critical_chance
            .saturating_sub(offence.critical_chance);
        let extra = augmented
            .critical_damage
            .saturating_sub(offence.critical_damage);
        if chance != 0 || extra != 0 {
            selected
                .try_reserve(1)
                .map_err(|_| Error::AllocationFailed)?;
            selected.push((target, chance, extra));
        }
    }
    magnitude.select_charm_critical(selected)
}

pub const CARNAGE_KEY: &str = "oteryn:charm.carnage";

#[derive(Clone, Copy)]
pub enum AutoAttackTarget {
    Primary,
    AreaSecondary,
    CleaveExtension,
}

impl AutoAttackTarget {
    pub fn classify(extension: bool, has_area: bool) -> Self {
        match (extension, has_area) {
            (false, _) => Self::Primary,
            (true, true) => Self::AreaSecondary,
            (true, false) => Self::CleaveExtension,
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the exact actor, occurrence and race stay explicit"
    )]
    pub fn outcomes(
        self,
        states: &ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        catalogue: &dyn CharmCatalogueRead,
        actor: ExactActorRef,
        session: GameSessionId,
        race: &str,
        root: &GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
        event: impl FnOnce(CharmHitSource) -> CharmHookEvent,
    ) -> Vec<CharmOutcome> {
        let source = match self {
            Self::Primary => CharmHitSource::CharacterAttack,
            Self::AreaSecondary => CharmHitSource::CharacterAutoAttackOffTarget,
            Self::CleaveExtension => return Vec::new(),
        };
        evaluate(
            states,
            runtime,
            catalogue,
            actor,
            session,
            race,
            root,
            occurrence,
            event(source),
        )
    }
}

/// W22b: the loot owner's Gut Charm bonus on `race`, in hundredths of a percent; 0 without one.
/// Gut has no trigger roll, so the death's occurrence only keys the evaluation.
#[allow(clippy::too_many_arguments)]
pub fn gut_bonus_hundredths(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    actor: ExactActorRef,
    session: GameSessionId,
    race: &str,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
) -> u32 {
    evaluate(
        states,
        runtime,
        catalogue,
        actor,
        session,
        race,
        root,
        occurrence,
        CharmHookEvent::CreatureLoot,
    )
    .iter()
    .find_map(|outcome| match effect(outcome) {
        Some(CharmEffectOutcome::CreatureProductBonus { percent }) => Some(percent.hundredths()),
        _ => None,
    })
    .unwrap_or(0)
}

/// The committed hit's passive contributions. Melee cleaves suppress ordinary leech.
/// Callers supply any eligible D186 charm outcomes.
pub fn committed_hit_bonuses(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    outcomes: &[CharmOutcome],
    cleave: bool,
) {
    let ordinary = (offence.life_leech, offence.mana_leech);
    // Eligibility uses the original installed skill. Zeroing it first would
    // also suppress the two D186 secondary-target charm exceptions.
    bonuses(offence, outcomes);
    if cleave {
        offence.life_leech = offence.life_leech.saturating_sub(ordinary.0);
        offence.mana_leech = offence.mana_leech.saturating_sub(ordinary.1);
    }
}
