//! One physical Channel transaction and the existing player-vitals owner.
//! The guards are held through each phase: the check phase and the infallible install phase. Every fallible check,
//! clone, allocation and effect application occurs before either owner mutates. A physical
//! receipt replay never charges resources or installs another player successor.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reflection {
    creature: String,
    element: String,
    percent: u32,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static REFLECTION: std::sync::LazyLock<Reflection> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/combat/damage-reflection.json"
    ))
    .expect("invalid embedded combat/damage-reflection.json")
});

#[cfg(test)]
#[test]
fn loads_reflection() {
    assert!(REFLECTION.percent <= 100 && !REFLECTION.creature.is_empty());
}

use super::{ChannelSpellStates, SpellCastDisposition};
use crate::foundation::StagedSpellBatch;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::spell_cooldowns::CooldownCommit;
use crate::gameplay_transport::{analyser, monster_reflection};
use crate::player_lethal::PlayerHitKind;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::{CombatBatchReceipt, Error, OwnerCombatBatch, OwnerCombatChange};
use oteryn_protocol_oteryn::damage_element::DamageElement;

// Player splits carry the primary HP loss. Creature splits are clipped against the receipt.
pub(in crate::gameplay_transport) type DamageSplit = (u16, i64, DamageElement, DamageElement);

#[derive(Debug)]
struct Replacement {
    index: usize,
    actor: ExactActorRef,
    session: GameSessionId,
    before: PlayerSpellState,
    next: PlayerSpellState,
}

#[derive(Debug)]
struct ReflectionInput {
    source: analyser::HitSource,
    parts: [(u32, PlayerHitKind); 2],
}

/// Construction is private. Its retained values describe a prepared transaction; each
/// installation must independently compare the actual current actors and player state.
#[derive(Debug)]
pub struct PlayerBatchPreflight {
    batch: OwnerCombatBatch,
    analyser_element: oteryn_protocol_oteryn::damage_element::DamageElement,
    analyser_leech: u32,
    analyser_parts: Vec<DamageSplit>,
    dodged: Vec<u16>,
    analyser_reflections: Vec<ReflectionInput>,
    replacements: Vec<Replacement>,
    wheel_shielding: Vec<(ExactActorRef, u32)>,
    preprocessed_caster: Option<(usize, ExactActorRef, GameSessionId, PlayerSpellState)>,
    health_receipts: Vec<crate::foundation::runtime_actor_spell_types::EffectReceipt>,
    pub(in crate::gameplay_transport) deaths:
        Vec<(ExactActorRef, GameSessionId, super::PlayerDeath)>,
    pub(in crate::gameplay_transport) pvp_locks: Vec<(ExactActorRef, GameSessionId, bool)>,
}

#[cfg(test)]
impl PlayerBatchPreflight {
    pub(crate) fn grant_test_pvp_target(&mut self, target: ExactActorRef, session: GameSessionId) {
        self.pvp_locks.push((target, session, false));
    }

    pub(crate) fn apply_test_bounty(
        runtime: &ChannelRuntimeV1,
        owners: (
            &ChannelSpellStates,
            &mut crate::spell::magnitude_owner::PreparedMagnitudeOwner,
        ),
        batch: &mut OwnerCombatBatch,
        snapshot: &crate::durability::task_board::BountyTalismanSnapshot,
        root: &oteryn_simulation_determinism::GameplayDecisionRoot,
        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId,
    ) -> Option<()> {
        crate::gameplay_transport::task_board::bounty_talisman::apply_spell_bonuses_with_leech(
            runtime,
            batch,
            snapshot,
            root,
            occurrence,
            &mut [],
            (owners.0, Some(owners.1)),
        )?;
        Some(())
    }
}

impl crate::foundation::runtime_actor_spell_types::player_proof_seal::Sealed
    for PlayerBatchPreflight
{
}

impl crate::foundation::runtime_actor_spell_types::PlayerBatchProof for PlayerBatchPreflight {
    fn matches_batch(&self, batch: &OwnerCombatBatch) -> bool {
        self.matches_batch(batch)
    }
    fn health_receipt(
        &self,
        target: ExactActorRef,
        sub_ordinal: u16,
    ) -> Option<crate::foundation::OwnerDamageResult> {
        self.health_receipts
            .iter()
            .find(|effect| effect.target == target && effect.sub_ordinal == sub_ordinal)
            .and_then(|effect| effect.health)
    }
}

impl PlayerBatchPreflight {
    /// Attach a condition to the already staged survivor, retaining it with the
    /// damage successor if the PvP transaction needs reconciliation.
    pub(in crate::gameplay_transport) fn stage_pvp_hit_condition(
        &mut self,
        digest: [u8; 32],
        target: ExactActorRef,
        definition: &crate::foundation::ConditionDefinition,
        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId,
    ) {
        use crate::foundation::{ApplicationFacts, ConditionSourceKind};
        use oteryn_gameplay_foundation::foundation::condition::ConditionLineage;
        use oteryn_simulation_determinism::GameplayDecisionRoot;

        let Some(now) = self.batch.now_us else {
            return;
        };
        if !self.health_receipts.iter().any(|effect| {
            effect.target == target
                && effect
                    .health
                    .is_some_and(|hit| hit.health_after > 0 && hit.health_after < hit.health_before)
        }) {
            return;
        }
        let Some(replacement) = self.replacements.iter_mut().find(|r| r.actor == target) else {
            return;
        };
        let expected = replacement.next.owned_conditions().clone();
        let mut next = expected.clone();
        let facts = ApplicationFacts {
            now: now.get(),
            base_speed: u16::try_from(replacement.next.owned_base_speed()).unwrap_or(u16::MAX),
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &GameplayDecisionRoot::from_bytes(digest),
            occurrence,
        };
        let lineage = ConditionLineage {
            source_character: *self.batch.attacker.as_bytes(),
            source_session: *self.batch.command.game_session_id().as_bytes(),
            source_lease_generation: self.batch.current_lease_generation,
            source_actor_placement: self.batch.caster.placement_identity(),
            source_scope_generation: self.batch.caster.scope_generation().get(),
            source_content_digest: digest,
            source_catalog_digest: digest,
            source_creation_command: self.batch.command.command_id().get(),
        };
        let deflected = crate::spell::source_player_conditions::deflect_equipped_paralysis(
            &mut next,
            definition,
            replacement
                .next
                .equipped_offence()
                .paralysis_deflection_percent,
            true,
            &facts,
        );
        match deflected {
            Ok(false) => {}
            Ok(true) => {
                let _ = replacement.next.apply_batch_conditions(&expected, &next);
                return;
            }
            Err(_) => return,
        }
        if next
            .apply_with_lineage(
                definition,
                Some(crate::spell::combat_execution::actor_atom(
                    self.batch.caster,
                )),
                ConditionSourceKind::Player,
                &[],
                &facts,
                &lineage,
            )
            .is_ok()
        {
            let _ = replacement.next.apply_batch_conditions(&expected, &next);
        }
    }

    /// Stage teleport pacification beside the existing paid/victim successors. Installation
    /// remains atomic with the sealed relocation, including unknown-COMMIT reconciliation.
    pub(super) fn stage_stairhop(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), SpellCastDisposition> {
        use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
        let Some(index) = states.actors.iter().position(|(held, session, _)| {
            *held == actor && states.get(runtime, *held, *session).is_some()
        }) else {
            // No cast state means no spell or auto-attack can execute for this actor.
            return Ok(());
        };
        let until = now
            .checked_add(STAIRHOP_MICROS)
            .map_err(|_| SpellCastDisposition::Rejected)?;
        if !self.replacements.iter().any(|r| r.index == index) {
            let (_, session, before) = &states.actors[index];
            self.replacements.push(Replacement {
                index,
                actor,
                session: *session,
                before: before.clone(),
                next: before.clone(),
            });
        }
        if let Some(replacement) = self.replacements.iter_mut().find(|r| r.index == index) {
            replacement
                .next
                .cooldowns
                .groups
                .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
        }
        Ok(())
    }

    /// The numerical/player owner has already qualified the original source.
    /// Join only physical creature leaves; they grant no player vitals or Leech.
    pub(super) fn join_charm_children(&mut self, batch: &OwnerCombatBatch) -> Result<(), Error> {
        let mut source = batch.clone();
        let mut binding: serde_json::Value =
            serde_json::from_slice(&source.binding).map_err(|_| Error::InvalidBatch)?;
        binding
            .as_object_mut()
            .ok_or(Error::InvalidBatch)?
            .remove("source_charm_children");
        source.binding = serde_json::to_vec(&binding).map_err(|_| Error::InvalidBatch)?;
        if source != self.batch {
            return Err(Error::CommandConflict);
        }
        self.batch = batch.clone();
        Ok(())
    }

    pub fn matches_batch(&self, batch: &OwnerCombatBatch) -> bool {
        &self.batch == batch
    }

    /// The borrowing check that completes an already allocated caster successor with the
    /// genuine training receipt-qualified payment, without rerunning or reallocating combat
    /// effects (ARCH-SPELL-LOCK-2 §1.6). It runs only after a proven COMMIT, so it asks only for
    /// what the batch's reservation keeps.
    pub fn check_rebind_training(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        qualified_paid: &PlayerSpellState,
    ) -> Result<(), SpellCastDisposition> {
        self.validate_reserved(runtime, states)?;
        let anchor = self
            .batch
            .anchor
            .as_ref()
            .ok_or(SpellCastDisposition::Rejected)?;
        let replacement = self
            .caster_replacement()
            .ok_or(SpellCastDisposition::Rejected)?;
        replacement
            .next
            .check_rebind_staged_training(&replacement.before, anchor, qualified_paid)
            .map_err(|_| SpellCastDisposition::Rejected)
    }

    /// The infallible move, only after [`Self::check_rebind_training`] passed under the same
    /// guards.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; phase 1 proved the caster replacement"
    )]
    pub fn install_rebind_training(&mut self, qualified_paid: PlayerSpellState) {
        let caster = self.batch.caster;
        let session = self.batch.command.game_session_id();
        self.replacements
            .iter_mut()
            .find(|value| value.actor == caster && value.session == session)
            .expect("checked caster replacement")
            .next
            .install_rebind_staged_training(qualified_paid);
    }

    fn caster_replacement(&self) -> Option<&Replacement> {
        self.replacements.iter().find(|value| {
            value.actor == self.batch.caster
                && value.session == self.batch.command.game_session_id()
        })
    }

    /// Leech is staged from qualified damage before overkill/Prey, but only an
    /// applied receipt permits the gain. Both gains join the existing atomic install.
    pub(in crate::gameplay_transport) fn stage_item_spell_leech(
        &mut self,
        runtime: &ChannelRuntimeV1,
        physical: &StagedSpellBatch,
        inputs: &[crate::gameplay_transport::item_spell_augments::leech_projection::Target],
        bounty: &[crate::gameplay_transport::task_board::bounty_talisman::SpellLeech],
    ) -> Result<(), Error> {
        self.stage_leech(
            runtime,
            physical,
            inputs,
            bounty,
            crate::foundation::runtime_actor_spell_types::MAX_EFFECTS,
        )
    }

    pub(in crate::gameplay_transport) fn stage_pvp_swing_leech(
        &mut self,
        runtime: &ChannelRuntimeV1,
        physical: &StagedSpellBatch,
        input: &crate::gameplay_transport::item_spell_augments::leech_projection::Target,
    ) -> Result<(), Error> {
        // A swing stages one player hit at a time, but its blast can include
        // more targets than a spell batch can hold.
        self.stage_leech(
            runtime,
            physical,
            std::slice::from_ref(input),
            &[],
            runtime.actor_slot_capacity(),
        )
    }

    fn stage_leech(
        &mut self,
        runtime: &ChannelRuntimeV1,
        physical: &StagedSpellBatch,
        inputs: &[crate::gameplay_transport::item_spell_augments::leech_projection::Target],
        bounty: &[crate::gameplay_transport::task_board::bounty_talisman::SpellLeech],
        max_affected: usize,
    ) -> Result<(), Error> {
        use oteryn_gameplay_combat_rules::resolution::equipped_offence::leech_amount_for_targets;
        if !physical.will_apply() || inputs.is_empty() {
            return Ok(());
        }
        let damage = self
            .batch
            .effects
            .iter()
            .filter(|effect| {
                crate::gameplay_transport::task_board::bounty_talisman::damage_effect(
                    &effect.change,
                )
            })
            .collect::<Vec<_>>();
        if damage.len() != inputs.len() {
            return Err(Error::InvalidBatch);
        }
        if inputs
            .iter()
            .any(|input| input.affected == 0 || input.affected > max_affected)
        {
            return Err(Error::InvalidBatch);
        }
        let mut gains = (0u32, 0u32);
        for effect in damage {
            let input = inputs
                .iter()
                .find(|input| input.target == effect.target && input.ordinal == effect.sub_ordinal)
                .ok_or(Error::InvalidBatch)?;
            let receipt = physical
                .preview_effect_receipts()
                .iter()
                .chain(self.health_receipts.iter())
                .find(|receipt| {
                    receipt.target == effect.target
                        && receipt.sub_ordinal == effect.sub_ordinal
                        && receipt.health.is_some()
                })
                .and_then(|receipt| receipt.health.as_ref())
                .ok_or(Error::InvalidBatch)?;
            if !receipt.applied || self.dodged.contains(&effect.sub_ordinal) {
                continue;
            }
            let damage = match input.damage {
                Some(damage) => {
                    let healing = match &effect.change {
                        OwnerCombatChange::DamageWithHealing { healing, .. } => *healing,
                        _ => 0,
                    };
                    crate::gameplay_transport::item_spell_augments::leech_projection::owner_damage_basis(
                        runtime, effect.target, damage, receipt.health_before, healing,
                    )?
                }
                None => u32::try_from(
                    receipt
                        .health_before
                        .saturating_sub(receipt.health_after.max(0))
                        .max(0),
                )
                .unwrap_or(u32::MAX),
            };
            let amount = |rate: u32| {
                leech_amount_for_targets(
                    damage,
                    u16::try_from(rate).unwrap_or(u16::MAX),
                    input.affected,
                )
            };
            let bonus = bounty
                .iter()
                .find(|(target, ordinal, _)| {
                    *target == effect.target && *ordinal == effect.sub_ordinal
                })
                .map_or(0, |(_, _, rate)| u32::from(*rate));
            gains.0 = gains
                .0
                .saturating_add(amount(input.rates.0.saturating_add(bonus)));
            gains.1 = gains.1.saturating_add(amount(input.rates.1));
        }
        if gains == (0, 0) {
            return Ok(());
        }
        if !self
            .replacements
            .iter()
            .any(|r| r.actor == self.batch.caster)
        {
            let (index, actor, session, before) = self
                .preprocessed_caster
                .as_ref()
                .ok_or(Error::InvalidBatch)?;
            let mut next = before.clone();
            next.advance_batch_revision()
                .map_err(|_| Error::InvalidBatch)?;
            self.replacements.push(Replacement {
                index: *index,
                actor: *actor,
                session: *session,
                before: before.clone(),
                next,
            });
        }
        let caster = self
            .replacements
            .iter_mut()
            .find(|r| r.actor == self.batch.caster)
            .ok_or(Error::InvalidBatch)?;
        let health_before = caster.next.vitals().health;
        caster.next.apply_batch_leech(gains.0, gains.1);
        self.analyser_leech = caster.next.vitals().health.saturating_sub(health_before);
        Ok(())
    }

    pub fn validate_current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Result<(), SpellCastDisposition> {
        self.validate_reserved(runtime, states)?;
        for (actor, shielding) in &self.wheel_shielding {
            let replacement = self
                .replacements
                .iter()
                .find(|r| r.actor == *actor)
                .ok_or(SpellCastDisposition::Rejected)?;
            let now = self
                .batch
                .now_us
                .map(|time| time.get())
                .or_else(|| self.batch.now_ms.checked_mul(1_000))
                .ok_or(SpellCastDisposition::Rejected)?;
            if replacement
                .before
                .wheel_battle_instinct(runtime, *actor, now)
                .map(|bonus| bonus.shielding)
                != Some(*shielding)
            {
                return Err(SpellCastDisposition::Rejected);
            }
        }
        Ok(())
    }

    /// The part of [`Self::validate_current`] that the batch's reservation keeps true while its
    /// transaction runs without the Channel guards. Monsters around a defender may move in that
    /// time, and another player's login or logout may shift this player's index: neither may
    /// refuse a hit that is already committed.
    fn validate_reserved(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Result<(), SpellCastDisposition> {
        let caster = runtime
            .player_control_facts(self.batch.caster, self.batch.command.game_session_id())
            .map_err(|_| SpellCastDisposition::Rejected)?;
        if caster.control_loss.is_some() && !runtime.qualified_deferred_batch(&self.batch) {
            return Err(SpellCastDisposition::Rejected);
        }
        if let Some((_, actor, session, before)) = &self.preprocessed_caster
            && states.get(runtime, *actor, *session) != Some(before)
        {
            return Err(SpellCastDisposition::Rejected);
        }
        for replacement in &self.replacements {
            if states.get(runtime, replacement.actor, replacement.session)
                != Some(&replacement.before)
            {
                return Err(SpellCastDisposition::Rejected);
            }
        }
        Ok(())
    }

    // Only the compositor below calls this, after the unchanged exclusive owner borrow
    // has validated every player. Publish the advisory receipts after all successors are
    // installed; lock updates then use those same owned books.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; phase 1 found every replaced player"
    )]
    fn install(
        mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
    ) -> OwnerCombatBatch {
        states.deaths.extend(self.deaths);
        states.pvp_locks.retain(|(actor, session, _)| {
            states
                .actors
                .iter()
                .any(|(a, s, _)| a == actor && s == session)
        });
        for replacement in &mut self.replacements {
            replacement.index = states
                .index(replacement.actor, replacement.session)
                .expect("checked current player state");
            std::mem::swap(
                &mut states.actors[replacement.index].2,
                &mut replacement.next,
            );
        }
        for replacement in self.replacements {
            let commit = (self.batch.anchor.is_some()
                && replacement.actor == self.batch.caster
                && replacement.session == self.batch.command.game_session_id())
            .then(|| CooldownCommit {
                command_id: self.batch.command.command_id().get(),
                clock_us: self
                    .batch
                    .now_us
                    .map_or_else(|| self.batch.now_ms.saturating_mul(1000), |now| now.get()),
            });
            states.committed_cooldowns(
                runtime,
                replacement.actor,
                replacement.session,
                &replacement.before,
                &states.actors[replacement.index].2,
                commit,
            );
        }
        if let Some(now) = self.batch.now_us {
            for (actor, session, aggression) in self.pvp_locks {
                super::super::pvp_live::record_hit(states, actor, session, now, aggression);
                super::super::pvp_live::publish_imbuement_fight(states, actor, session, now);
            }
        }
        self.batch
    }
}

pub fn stage_player_batch(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    caster_successor: Option<PlayerSpellState>,
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    stage_player_batch_with_magnitude(runtime, states, batch, caster_successor, None)
}

/// The final player-vitals owner accepts preprocessed damage only after the numerical
/// owner proves each result against the current actor and player state.
pub fn stage_player_batch_with_magnitude(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    caster_successor: Option<PlayerSpellState>,
    magnitude: Option<&crate::spell::magnitude_owner::PreparedMagnitudeOwner>,
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    if let Some(magnitude) = magnitude {
        magnitude
            .qualify_preprocessed_player_batch(runtime, batch, &|actor| {
                states
                    .actors
                    .iter()
                    .find(|(held, session, state)| {
                        *held == actor && states.get(runtime, *held, *session) == Some(state)
                    })
                    .map(|(_, _, state)| state)
            })
            .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let mut splits = Vec::new();
    if let Some(magnitude) = magnitude {
        let mut components = magnitude.damage_components().collect::<Vec<_>>();
        for effect in &batch.effects {
            let total = match effect.change {
                OwnerCombatChange::Damage { magnitude, .. } => magnitude,
                OwnerCombatChange::DamageWithHealing { damage, .. } => damage,
                _ => continue,
            };
            if let Some(index) = components
                .iter()
                .position(|parts| parts.matches_effect(effect.target, effect.sub_ordinal, total))
            {
                splits.push((effect.sub_ordinal, components.remove(index)));
            }
        }
    }
    let mut prepared = stage_player_batch_inner(
        runtime,
        states,
        batch,
        caster_successor,
        magnitude.map(crate::spell::magnitude_owner::PreparedMagnitudeOwner::analyser_element),
        None,
        &splits,
    )?;
    prepared.stage_receive_reflection(runtime, states, &splits, magnitude.is_some())?;
    Ok(prepared)
}

pub fn stage_player_batch_with_attack(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    attack: &crate::spell::cast::PreparedWheelAttackHit,
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    if !attack.qualify_batch(runtime, batch, &|actor, session| {
        states.get(runtime, actor, session)
    }) {
        return Err(SpellCastDisposition::Rejected);
    }
    let (first, _) = attack.component_kinds();
    let mut prepared = stage_player_batch_inner(
        runtime,
        states,
        batch,
        None,
        Some(super::super::analyser::element(first)),
        Some(attack),
        &[],
    )?;
    prepared.stage_receive_reflection(runtime, states, &[], false)?;
    Ok(prepared)
}

impl PlayerBatchPreflight {
    /// Reflection joins the same paid cast/attack successor. Only the sealed
    /// magnitude or attack owners call this after proving final source elements;
    /// a plain batch cannot infer a physical element from presentation metadata.
    fn stage_receive_reflection(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        splits: &[(u16, crate::spell::magnitude_owner::DamageComponents)],
        sealed_magnitude: bool,
    ) -> Result<(), SpellCastDisposition> {
        use oteryn_protocol_oteryn::damage_element::DamageElement as Element;
        enum ReturnHit {
            Native {
                parts: [(u32, PlayerHitKind); 2],
                prey: u8,
                reflector: ExactActorRef,
            },
            Phase(u32, PlayerHitKind, ExactActorRef),
            Lua(u32),
        }
        let element_key = |element| match element {
            Element::Physical => Some("physical"),
            Element::Fire => Some("fire"),
            Element::Earth => Some("earth"),
            Element::Energy => Some("energy"),
            Element::Ice => Some("ice"),
            Element::Holy => Some("holy"),
            Element::Death => Some("death"),
            Element::LifeDrain => Some("life_drain"),
            Element::ManaDrain => Some("mana_drain"),
            Element::Drowning => Some("drowning"),
            _ => None,
        };
        let actor = self.batch.caster;
        let session = self.batch.command.game_session_id();
        let now = self
            .batch
            .now_us
            .map(|now| now.get())
            .unwrap_or_else(|| self.batch.now_ms.saturating_mul(1_000));
        let player_caster = runtime.player_control_facts(actor, session).is_ok();
        let mut reflected = Vec::new();
        for effect in &self.batch.effects {
            let (magnitude, healing) = match &effect.change {
                OwnerCombatChange::Damage { magnitude, .. } => (*magnitude, false),
                OwnerCombatChange::DamageWithHealing { damage, .. } => (*damage, false),
                OwnerCombatChange::Heal { magnitude, .. } => (*magnitude, true),
                _ => continue,
            };
            let observed = splits.iter().find(|split| split.0 == effect.sub_ordinal);
            if magnitude <= 0 && observed.is_none() {
                continue;
            }
            let Ok(definition) = runtime.current_live_creature_identity(effect.target) else {
                continue;
            };
            let mut lua_reflected = Vec::new();
            if sealed_magnitude
                && player_caster
                && runtime.companion_snapshot(effect.target).is_ok()
                && let Some(event) = runtime
                    .native_health_event(effect.target)
                    .map_err(|_| SpellCastDisposition::Rejected)?
            {
                let incoming = observed.map_or([magnitude, 0], |(_, split)| split.post_block());
                for amount in event.reflected_components(incoming, healing) {
                    if amount > 0 {
                        lua_reflected.push(ReturnHit::Lua(amount));
                    }
                }
            }
            let mut native_parts = [(0, PlayerHitKind::Mitigated); 2];
            let parts = if let Some((_, split)) = observed {
                [
                    (split.post_block()[0], self.analyser_element),
                    (
                        split.post_block()[1],
                        split.secondary_element.unwrap_or(Element::Untyped),
                    ),
                ]
            } else {
                [
                    (magnitude, self.analyser_element),
                    (0, self.analyser_element),
                ]
            };
            for (index, (amount, element)) in parts.into_iter().enumerate() {
                let key = element_key(element);
                let amount = u64::try_from(amount).map_err(|_| SpellCastDisposition::Rejected)?;
                // CreatureEvent forwards signed health components to Lua:
                // ordinary damage is negative and fails the source's > 0
                // guard. Only Player healing reaches this literal Cage branch.
                let lua_percent = if player_caster && healing {
                    runtime
                        .soul_war_health_callback(effect.target)
                        .map_err(|_| SpellCastDisposition::Rejected)?
                        .map_or(0, |policy| policy.lua_reflection_percent(key))
                } else {
                    0
                };
                if lua_percent > 0 && amount > 0 {
                    let direct = amount
                        .checked_mul(u64::from(lua_percent))
                        .ok_or(SpellCastDisposition::Rejected)?
                        / 100;
                    lua_reflected.push(ReturnHit::Lua(
                        u32::try_from(direct).map_err(|_| SpellCastDisposition::Rejected)?,
                    ));
                }
                // Crystal's Condensed Sins give a player's death damage back in full.
                let phase_percent = if key == Some(REFLECTION.element.as_str())
                    && definition == REFLECTION.creature.as_bytes()
                {
                    REFLECTION.percent
                } else {
                    runtime.encounter_reflection(effect.target)
                };
                if !healing && amount > 0 && phase_percent != 0 {
                    let reflected_amount = amount
                        .checked_mul(u64::from(phase_percent))
                        .ok_or(SpellCastDisposition::Rejected)?
                        / 100;
                    if reflected_amount > 0 {
                        reflected.push(ReturnHit::Phase(
                            u32::try_from(reflected_amount)
                                .map_err(|_| SpellCastDisposition::Rejected)?,
                            crate::player_lethal::PlayerHitKind::from_element(key),
                            effect.target,
                        ));
                    }
                }
                let Some(element) = key.filter(|_| !healing) else {
                    continue;
                };
                let percent = monster_reflection::percent(
                    runtime,
                    effect.target,
                    definition,
                    element,
                    player_caster && observed.is_some(),
                )
                .map_err(|_| SpellCastDisposition::Rejected)?;
                if percent == 0 || amount == 0 {
                    continue;
                }
                let caster = states
                    .get(
                        runtime,
                        self.batch.caster,
                        self.batch.command.game_session_id(),
                    )
                    .ok_or(SpellCastDisposition::Rejected)?;
                let amount =
                    monster_reflection::damage(amount, percent, caster.vitals().max_health)
                        .ok_or(SpellCastDisposition::Rejected)?;
                if amount == 0 {
                    continue;
                }
                native_parts[index] = (amount, PlayerHitKind::from_element(Some(element)));
            }
            if native_parts.iter().any(|(amount, _)| *amount > 0) {
                let prey = std::str::from_utf8(definition).ok().map_or(0, |race| {
                    monster_reflection::defense_prey(runtime, states, (actor, session), race, now)
                });
                reflected.push(ReturnHit::Native {
                    parts: native_parts,
                    prey,
                    reflector: effect.target,
                });
            }
            // combatBlockHit's native reflection precedes onHealthChange's
            // primary/secondary Lua calls for this exact target.
            reflected.extend(lua_reflected);
        }
        if reflected.is_empty() {
            return Ok(());
        }
        let index = states
            .index(actor, session)
            .ok_or(SpellCastDisposition::Rejected)?;
        if !self
            .replacements
            .iter()
            .any(|replacement| replacement.index == index)
        {
            let before = states
                .get(runtime, actor, session)
                .ok_or(SpellCastDisposition::Rejected)?;
            self.replacements.push(Replacement {
                index,
                actor,
                session,
                before: before.clone(),
                next: before.clone(),
            });
        }
        let replacement = self
            .replacements
            .iter_mut()
            .find(|replacement| replacement.index == index)
            .ok_or(SpellCastDisposition::Rejected)?;
        for hit in reflected {
            if replacement.next.vitals().health == 0 {
                break;
            }
            let ((next, damage), reflector) = match hit {
                ReturnHit::Native {
                    parts,
                    prey,
                    reflector,
                } => {
                    let (next, damage, primary) = monster_reflection::stage_hit(
                        runtime,
                        actor,
                        &replacement.next,
                        parts,
                        now,
                        prey,
                    )?;
                    if damage.applied > 0 {
                        self.analyser_reflections.push(ReflectionInput {
                            source: analyser::source(runtime, reflector),
                            parts: [
                                (primary, parts[0].1),
                                (damage.applied - primary, parts[1].1),
                            ],
                        });
                    }
                    ((next, damage), Some(reflector))
                }
                // Lua attacker:addHealth invokes the nil-caster HP path.
                ReturnHit::Phase(amount, kind, target) => (
                    crate::spell::actor_conditions::stage_typed_hit_in_world(
                        runtime,
                        actor,
                        &replacement.next,
                        amount,
                        kind,
                        now,
                    )?,
                    Some(target),
                ),
                ReturnHit::Lua(amount) => (
                    crate::spell::actor_conditions::stage_soul_war_lua_health_loss(
                        &replacement.next,
                        amount,
                        now,
                    )?,
                    None,
                ),
            };
            if damage.health_after == 0 && !self.deaths.iter().any(|(held, _, _)| *held == actor) {
                self.deaths.push((
                    actor,
                    session,
                    super::PlayerDeath {
                        public_cause: reflector
                            .and_then(|actor| super::native_public_death_cause(runtime, actor)),
                        occurrence: (states.mint_death)().ok_or(SpellCastDisposition::Rejected)?,
                        cell: runtime
                            .read_actor_position(actor)
                            .map_err(|_| SpellCastDisposition::Rejected)?
                            .position(),
                    },
                ));
            }
            replacement.next = next;
        }
        // Each staged hit advances the revision; a paid batch still publishes its
        // single caster successor, anchor.next_revision == before + 1.
        if self.batch.anchor.is_some()
            && replacement.next.revision() != replacement.before.revision()
        {
            replacement.next.source_set_batch_revision(
                replacement
                    .before
                    .revision()
                    .checked_add(1)
                    .ok_or(SpellCastDisposition::Rejected)?,
            );
        }
        self.validate_current(runtime, states)
    }
}

/// A due Combat has no new resource payment, but consumes its current Focus window.
/// Its scheduler token and numerical predecessor remain independent required proofs.
pub(super) fn stage_due_player_batch(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    magnitude: &crate::spell::magnitude_owner::PreparedMagnitudeOwner,
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    if batch.anchor.is_some() || !runtime.qualified_deferred_batch(batch) {
        return Err(SpellCastDisposition::Rejected);
    }
    let mut preflight =
        stage_player_batch_with_magnitude(runtime, states, batch, None, Some(magnitude))?;
    let session = batch.command.game_session_id();
    let index = states
        .index(batch.caster, session)
        .ok_or(SpellCastDisposition::Rejected)?;
    if let Some(replacement) = preflight.replacements.iter_mut().find(|r| r.index == index) {
        magnitude
            .apply_wheel_cast_state(&mut replacement.next)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    } else {
        let before = states
            .get(runtime, batch.caster, session)
            .ok_or(SpellCastDisposition::Rejected)?;
        let mut next = before.clone();
        magnitude
            .apply_wheel_cast_state(&mut next)
            .map_err(|_| SpellCastDisposition::Rejected)?;
        if next != *before {
            next.advance_batch_revision()?;
            preflight.replacements.push(Replacement {
                index,
                actor: batch.caster,
                session,
                before: before.clone(),
                next,
            });
        }
    }
    preflight.validate_current(runtime, states)?;
    Ok(preflight)
}

fn stage_player_batch_inner(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    caster_successor: Option<PlayerSpellState>,
    analyser_element: Option<DamageElement>,
    attack: Option<&crate::spell::cast::PreparedWheelAttackHit>,
    splits: &[(u16, crate::spell::magnitude_owner::DamageComponents)],
) -> Result<PlayerBatchPreflight, SpellCastDisposition> {
    let preprocessed = analyser_element.is_some();
    let analyser_element = analyser_element.unwrap_or(DamageElement::Physical);
    let source_time = batch
        .now_us
        .map_or_else(|| batch.now_ms.saturating_mul(1000), |at| at.get());
    if let Some(source) = runtime
        .current_soul_war_player_source(
            batch.caster,
            batch.command.game_session_id(),
            Some(batch.command),
            source_time,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?
        && states
            .get(runtime, batch.caster, batch.command.game_session_id())
            .map(|state| state.revision())
            != Some(source.before_revision)
    {
        return Err(SpellCastDisposition::Rejected);
    }
    let preprocessed_caster = if preprocessed {
        let session = batch.command.game_session_id();
        Some((
            states
                .index(batch.caster, session)
                .ok_or(SpellCastDisposition::Rejected)?,
            batch.caster,
            session,
            states
                .get(runtime, batch.caster, session)
                .ok_or(SpellCastDisposition::Rejected)?
                .clone(),
        ))
    } else {
        None
    };
    let mut deaths = Vec::new();
    let mut health_receipts = Vec::new();
    health_receipts
        .try_reserve(batch.effects.len())
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let mut replacements: Vec<Replacement> = Vec::new();
    let mut wheel_shielding = Vec::new();
    replacements
        .try_reserve(batch.effects.len().saturating_add(1))
        .map_err(|_| SpellCastDisposition::Rejected)?;
    if let Some(anchor) = &batch.anchor {
        let session = batch.command.game_session_id();
        let before = states
            .get(runtime, batch.caster, session)
            .ok_or(SpellCastDisposition::Rejected)?;
        let next = caster_successor.ok_or(SpellCastDisposition::Rejected)?;
        if !next.paid_successor_of(before, anchor) {
            return Err(SpellCastDisposition::Rejected);
        }
        replacements.push(Replacement {
            index: states
                .index(batch.caster, session)
                .ok_or(SpellCastDisposition::Rejected)?,
            actor: batch.caster,
            session,
            before: before.clone(),
            next,
        });
    } else if caster_successor.is_some() {
        return Err(SpellCastDisposition::Rejected);
    }
    let mut analyser_parts = Vec::new();
    let mut dodged = Vec::new();
    for effect in &batch.effects {
        let split = splits
            .iter()
            .find(|(ordinal, _)| *ordinal == effect.sub_ordinal)
            .map(|(_, split)| split);
        if runtime.contains_live_creature(effect.target) {
            if let Some((split, element)) =
                split.and_then(|split| split.secondary_element.map(|element| (split, element)))
            {
                analyser_parts.push((
                    effect.sub_ordinal,
                    split.final_parts[0],
                    analyser_element,
                    element,
                ));
            }
            continue;
        }
        let index = states
            .actors
            .iter()
            .position(|(actor, _, _)| *actor == effect.target)
            .ok_or(SpellCastDisposition::Rejected)?;
        let (actor, session, _) = &states.actors[index];
        let before = states
            .get(runtime, *actor, *session)
            .ok_or(SpellCastDisposition::Rejected)?;
        if !replacements.iter().any(|r| r.index == index) {
            let mut next = before.clone();
            next.advance_batch_revision()?;
            replacements.push(Replacement {
                index,
                actor: *actor,
                session: *session,
                before: before.clone(),
                next,
            });
        }
        let replacement = replacements
            .iter_mut()
            .find(|r| r.index == index)
            .ok_or(SpellCastDisposition::Rejected)?;
        match &effect.change {
            OwnerCombatChange::Damage {
                target_atom,
                magnitude,
            } => {
                if *target_atom != crate::spell::combat_execution::actor_atom(*actor)
                    || states.is_dead(*actor)
                    || batch.caster == *actor
                {
                    return Err(SpellCastDisposition::TargetIllegal);
                }
                let magnitude =
                    u32::try_from(*magnitude).map_err(|_| SpellCastDisposition::Rejected)?;
                let health_before = replacement.next.vitals().health;
                let now = batch
                    .now_us
                    .map(|time| time.get())
                    .or_else(|| batch.now_ms.checked_mul(1_000))
                    .ok_or(SpellCastDisposition::Rejected)?;
                let shielding = replacement
                    .next
                    .wheel_battle_instinct(runtime, *actor, now)
                    .ok_or(SpellCastDisposition::Rejected)?
                    .shielding;
                wheel_shielding.push((*actor, shielding));
                let dodge = magnitude > 0
                    && attack.is_none()
                    && preprocessed
                    && crate::spell::actor_conditions::ruse_dodges(
                        runtime,
                        *actor,
                        &replacement.next,
                        batch.occurrence.id.as_bytes(),
                        u64::from(effect.sub_ordinal),
                    );
                let (next, damage) = if dodge {
                    dodged.push(effect.sub_ordinal);
                    (
                        replacement.next.clone(),
                        crate::ability::creature_bite::floor_creature_damage(health_before, 0),
                    )
                } else if let Some(attack) = attack {
                    let (next, damage, primary) =
                        attack.stage_target_hit(&replacement.next, now)?;
                    let (first, second) = attack.component_kinds();
                    analyser_parts.push((
                        effect.sub_ordinal,
                        i64::from(primary),
                        super::super::analyser::element(first),
                        super::super::analyser::element(second),
                    ));
                    (next, damage)
                } else if let Some((split, element)) =
                    split.and_then(|split| split.secondary_element.map(|element| (split, element)))
                {
                    let [primary, secondary] = split.final_parts.map(|part| {
                        u32::try_from(part).map_err(|_| SpellCastDisposition::Rejected)
                    });
                    let (next, damage, primary) =
                        crate::spell::actor_conditions::stage_preprocessed_player_components(
                            &replacement.next,
                            primary?,
                            secondary?,
                            now,
                        )?;
                    analyser_parts.push((
                        effect.sub_ordinal,
                        i64::from(primary),
                        analyser_element,
                        element,
                    ));
                    (next, damage)
                } else if preprocessed {
                    crate::spell::actor_conditions::stage_preprocessed_player_hit(
                        &replacement.next,
                        magnitude,
                        now,
                    )?
                } else {
                    crate::spell::actor_conditions::stage_creature_hit_in_world(
                        runtime,
                        *actor,
                        &replacement.next,
                        magnitude,
                        now,
                    )?
                };
                replacement.next = next;
                health_receipts.push(
                    crate::foundation::runtime_actor_spell_types::EffectReceipt {
                        target: *actor,
                        sub_ordinal: effect.sub_ordinal,
                        health: Some(crate::foundation::OwnerDamageResult {
                            applied: true,
                            health_before: i64::from(health_before),
                            health_after: i64::from(damage.health_after),
                        }),
                    },
                );
                if damage.health_after == 0 && !deaths.iter().any(|(a, _, _)| a == actor) {
                    deaths.push((
                        *actor,
                        *session,
                        super::PlayerDeath {
                            public_cause: if runtime.companion_snapshot(batch.caster).is_ok() {
                                super::native_public_death_cause(runtime,batch.caster)
                            } else {
                                states.get(runtime,batch.caster,batch.command.game_session_id()).map(|_| crate::durability::character_death::PublicDeathCause::PlayerSession {
                                    game_session_id:*batch.command.game_session_id().as_bytes(),
                                })
                            },
                            occurrence: (states.mint_death)()
                                .ok_or(SpellCastDisposition::Rejected)?,
                            cell: runtime
                                .read_actor_position(*actor)
                                .map_err(|_| SpellCastDisposition::Rejected)?
                                .position(),
                        },
                    ));
                }
            }
            OwnerCombatChange::Heal {
                target_atom,
                magnitude,
            } => {
                if *target_atom != crate::spell::combat_execution::actor_atom(*actor) {
                    return Err(SpellCastDisposition::Rejected);
                }
                let health_before = replacement.next.vitals().health;
                replacement.next.apply_batch_heal(*magnitude)?;
                health_receipts.push(
                    crate::foundation::runtime_actor_spell_types::EffectReceipt {
                        target: *actor,
                        sub_ordinal: effect.sub_ordinal,
                        health: Some(crate::foundation::OwnerDamageResult {
                            applied: true,
                            health_before: i64::from(health_before),
                            health_after: i64::from(replacement.next.vitals().health),
                        }),
                    },
                );
            }
            OwnerCombatChange::PlayerConditions { expected, next } => {
                replacement.next.apply_batch_conditions(expected, next)?;
            }
            change if crate::spell::actor_conditions::supports_condition_change(change) => {
                crate::spell::actor_conditions::apply_combat_change(
                    &mut replacement.next,
                    change,
                    batch.now_ms,
                )?;
            }
            // PvP has its own accepted owner and legality. This player-spell path cannot
            // silently acquire that authority or turn a creature AI override into player state.
            _ => return Err(SpellCastDisposition::TargetIllegal),
        }
    }
    // Clear paralysis on the final heal successor so qualified condition
    // replacements still compare against the conditions captured before the cast.
    for replacement in &mut replacements {
        if batch.effects.iter().any(|effect| {
            effect.target == replacement.actor
                && matches!(effect.change, OwnerCombatChange::Heal { magnitude, .. } if magnitude > 0)
        }) {
            crate::spell::actor_conditions::remove_condition(&mut replacement.next, "paralyze")?;
        }
    }
    let preflight = PlayerBatchPreflight {
        analyser_element,
        analyser_parts,
        analyser_reflections: Vec::new(),
        analyser_leech: 0,
        dodged,
        batch: batch.clone(),
        replacements,
        wheel_shielding,
        preprocessed_caster,
        health_receipts,
        deaths,
        pvp_locks: Vec::new(),
    };
    preflight.validate_current(runtime, states)?;
    Ok(preflight)
}

/// Proof that [`check_owner_batch`] or [`check_committed_owner_batch`] passed for one staged
/// batch and preflight under the held guards. Only those checks build it, and only
/// [`install_owner_batch`] consumes it.
#[derive(Debug)]
pub struct CheckedOwnerBatch {
    _sealed: (),
}

pub fn commit_owner_batch(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    mut staged: StagedSpellBatch,
    preflight: Option<PlayerBatchPreflight>,
) -> Result<CombatBatchReceipt, Error> {
    let checked = if staged.needs_source_reservation() {
        check_owner_batch_inner(
            runtime,
            states,
            &staged,
            preflight.as_ref(),
            PlayerBatchPreflight::validate_current,
            false,
        )?;
        runtime.reserve_spell_batch(&mut staged)?;
        check_owner_batch(runtime, states, &staged, preflight.as_ref())?
    } else {
        check_owner_batch(runtime, states, &staged, preflight.as_ref())?
    };
    Ok(install_owner_batch(
        runtime, states, staged, preflight, checked,
    ))
}

/// The borrowing check of [`commit_owner_batch`] (ARCH-SPELL-LOCK-2 §1.6): it changes no slot,
/// no player state, no staged batch and no preflight.
pub fn check_owner_batch(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    staged: &StagedSpellBatch,
    preflight: Option<&PlayerBatchPreflight>,
) -> Result<CheckedOwnerBatch, Error> {
    check_owner_batch_inner(
        runtime,
        states,
        staged,
        preflight,
        PlayerBatchPreflight::validate_current,
        true,
    )
}

/// [`check_owner_batch`] after a proven COMMIT that ran without the Channel guards. The batch
/// has happened, so only what its reservation keeps may still refuse the install.
pub fn check_committed_owner_batch(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    staged: &StagedSpellBatch,
    preflight: Option<&PlayerBatchPreflight>,
) -> Result<CheckedOwnerBatch, Error> {
    check_owner_batch_inner(
        runtime,
        states,
        staged,
        preflight,
        PlayerBatchPreflight::validate_reserved,
        true,
    )
}

fn check_owner_batch_inner(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    staged: &StagedSpellBatch,
    preflight: Option<&PlayerBatchPreflight>,
    validate: fn(
        &PlayerBatchPreflight,
        &ChannelRuntimeV1,
        &ChannelSpellStates,
    ) -> Result<(), SpellCastDisposition>,
    source_reservations_required: bool,
) -> Result<CheckedOwnerBatch, Error> {
    if !staged.will_apply() {
        runtime.check_spell_batch_commit(staged)?;
        return Ok(CheckedOwnerBatch { _sealed: () });
    }
    let preflight = preflight.ok_or(Error::PlayerVitalsOwnerRequired)?;
    validate(preflight, runtime, states).map_err(|_| Error::SnapshotChanged)?;
    if staged.batch().effects.iter().any(|effect| {
        !runtime.contains_live_creature(effect.target)
            && matches!(effect.change, OwnerCombatChange::Damage { .. })
            && !preflight
                .pvp_locks
                .iter()
                .any(|(target, _, _)| *target == effect.target)
    }) {
        return Err(Error::PlayerVitalsOwnerRequired);
    }
    if !preflight.matches_batch(staged.batch()) {
        return Err(Error::InvalidBatch);
    }
    // With the preflight proven to match, the binding below cannot fail, and the bound batch
    // passes `check_spell_batch_commit` exactly when it passes the staged comparison.
    runtime.validate_staged_spell_batch(staged)?;
    if source_reservations_required {
        staged.check_source_native_reservations(runtime)?;
    }

    Ok(CheckedOwnerBatch { _sealed: () })
}

/// The infallible install, only after [`check_owner_batch`] or [`check_committed_owner_batch`]
/// passed under the same held guards.
#[allow(
    clippy::expect_used,
    reason = "post-validation commit invariant; phase 1 proved the preflight and its binding"
)]
pub fn install_owner_batch(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    mut staged: StagedSpellBatch,
    preflight: Option<PlayerBatchPreflight>,
    _checked: CheckedOwnerBatch,
) -> CombatBatchReceipt {
    if !staged.will_apply() {
        return runtime.install_spell_batch(staged);
    }
    let mut preflight = preflight.expect("checked player preflight");
    staged
        .bind_player_preflight(&preflight)
        .expect("checked matching player preflight");
    let receipt = runtime.install_spell_batch(staged);
    if receipt.applied {
        let element = preflight.analyser_element;
        let leech = preflight.analyser_leech;
        let split = std::mem::take(&mut preflight.analyser_parts);
        let reflections = std::mem::take(&mut preflight.analyser_reflections);
        let batch = preflight.install(runtime, states);
        states.owner_wake.notify_one();
        // Advisory allocation follows both owner installations.
        states.analyser_batch(runtime, &batch, &receipt, element, &split);
        for input in reflections {
            states.analyser.damage_input(
                (batch.caster, batch.command.game_session_id()),
                input.source,
                input.parts,
            );
        }
        states
            .analyser
            .impact(batch.caster, batch.command.game_session_id(), leech, None);
    }
    receipt
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_commit_tests.rs"]
mod tests;

/// Current source/catalogue borrows belong to this owner turn, never to a saved timer.
pub(in crate::gameplay_transport) struct DueCharmCommit<'a> {
    pub states: &'a mut ChannelSpellStates,
    pub attack: &'a mut crate::gameplay_transport::attack::ChannelAttackStates,
    pub content: &'a crate::content::native_gameplay::NativeGameplayState,
    pub catalogue: &'a crate::content::charm_source::CanonicalCharmCatalogue,
}
impl crate::spell::delayed_execution::due_commit_seal::Sealed for DueCharmCommit<'_> {}
impl crate::spell::delayed_execution::DueCombatCommit for DueCharmCommit<'_> {
    fn commit_due_combat(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        payload: &crate::spell::delayed_execution::TimerPayload,
        batch: &OwnerCombatBatch,
    ) -> Result<CombatBatchReceipt, crate::spell::delayed_execution::Error> {
        use crate::spell::delayed_execution::{Error, TimerPayload};
        let (inputs, magnitude) = match payload {
            TimerPayload::Strike(saved) => {
                let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                (&resolved.augments, &resolved.magnitude)
            }
            TimerPayload::OrdinaryCombat(saved) => {
                let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                (&resolved.augments, &resolved.magnitude)
            }
            _ => return commit_due_batch(runtime, self.states, payload, batch, None),
        };
        // A physical replay must not evaluate a new assignment or inspect old live preimages.
        if !runtime
            .stage_spell_batch(batch)
            .map_err(Error::Batch)?
            .will_apply()
        {
            return commit_due_batch(runtime, self.states, payload, batch, inputs.children.get());
        }
        if inputs.children.get().is_none() {
            let prepared = super::native_combat_cast::prepare_due_children(
                runtime,
                self.states,
                self.content,
                self.catalogue,
                batch,
                inputs,
            )
            .map_err(Error::Batch)?;
            inputs
                .children
                .set(prepared)
                .map_err(|_| Error::InvalidPayload)?;
        }
        let receipt =
            commit_due_batch(runtime, self.states, payload, batch, inputs.children.get())?;
        self.attack.record_committed_pve_spell_hit(
            runtime,
            batch,
            &receipt,
            magnitude.has_resisted_pve_hit(),
        );
        Ok(receipt)
    }
}

pub(in crate::gameplay_transport) fn commit_due_batch(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    payload: &crate::spell::delayed_execution::TimerPayload,
    batch: &OwnerCombatBatch,
    children: Option<&crate::spell::delayed_execution::DueSpellChildren>,
) -> Result<CombatBatchReceipt, crate::spell::delayed_execution::Error> {
    use crate::spell::delayed_execution::{Error, TimerPayload};
    let staged = match children.and_then(|children| children.proof.as_ref()) {
        Some(proof) => runtime.stage_spell_batch_with_children(batch, proof),
        None => runtime.stage_spell_batch(batch),
    }
    .map_err(Error::Batch)?;
    if !staged.will_apply() {
        return runtime.commit_spell_batch(staged).map_err(Error::Batch);
    }
    let (mut player, inputs, bounty) = match payload {
        TimerPayload::Strike(saved) => {
            let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
            (
                stage_due_player_batch(runtime, states, batch, &resolved.magnitude)
                    .map_err(|_| Error::StaleOwner)?,
                &resolved.augments.leech,
                &resolved.bounty_leech,
            )
        }
        TimerPayload::OrdinaryCombat(saved) => {
            let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
            (
                stage_player_batch_with_magnitude(
                    runtime,
                    states,
                    batch,
                    None,
                    Some(&resolved.magnitude),
                )
                .map_err(|_| Error::StaleOwner)?,
                &resolved.augments.leech,
                &resolved.bounty_leech,
            )
        }
        _ => return runtime.commit_spell_batch(staged).map_err(Error::Batch),
    };
    player
        .stage_item_spell_leech(runtime, &staged, inputs, bounty)
        .map_err(Error::Batch)?;
    if children.is_some_and(|children| {
        children
            .fatal_holds
            .iter()
            .any(|(actor, _)| states.monster_melee.creature_ai.state(*actor).is_none())
    }) {
        return Err(Error::StaleOwner);
    }
    let receipt =
        commit_owner_batch(runtime, states, staged, Some(player)).map_err(Error::Batch)?;
    if receipt.applied
        && let Some(children) = children
    {
        states.analyser_spell_charms(runtime, batch, &receipt, &children.damage);
        for (actor, until) in &children.fatal_holds {
            states
                .monster_melee
                .creature_ai
                .apply_fatal_hold(*actor, *until);
        }
    }
    Ok(receipt)
}
