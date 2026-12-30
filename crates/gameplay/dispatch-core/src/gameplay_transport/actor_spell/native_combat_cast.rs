//! Core part of `gameplay_transport::actor_spell::native_combat_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod base_field;
pub mod from_memory;
pub mod native_companion_item_cast;
pub mod native_world_item_cast;
pub mod ordinary_combat;
pub mod outgoing_charms;

use super::super::item_spell_augments;
use super::super::rune_use_bridge::LegacyRuneUse;
use super::ChannelSpellStates;
use super::check_committed_owner_batch;
use super::install_owner_batch;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_build::BuildChangeRequest;
use crate::durability::character_build::CommittedBuildChange;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::spell::SpellDefinition;
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::CombatBatchReceipt;
use crate::spell::combat_batch::Error;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::delayed_execution::ValidatedTimerInstall;
use crate::spell::magnitude_owner::PreparedMagnitudeOwner;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use oteryn_gameplay_entities::runtime_actor_carrier::PositionedActorsNear;
pub use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent;
use serde_json::Value;
use std::collections::BTreeMap;

/// One original normalized attempt on the existing caster owner. It is retained
/// before the first potentially committing SQL await, never reconstructed on retry.
#[derive(Debug)]
pub struct PendingNativeCast {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub intent: SpellCastIntent,
    pub rune: Option<ItemSpellCastIntent>,
    pub legacy: Option<LegacyRuneUse>,
    pub parameter: Option<ParameterSpellCastIntent>,
    pub fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    pub prepared: PreparedNativeCombatCast,
    pub owned: OwnedCastFacts,
    pub request: crate::durability::spell_items_abi::SpellItemTransactionRequest,
    pub bounty_leech: Vec<crate::gameplay_transport::task_board::bounty_talisman::SpellLeech>,
    pub pvp_protection: crate::gameplay_transport::pvp_live::SpellProtection,
    pub expired_spell_equipment: Vec<GameSessionId>,
}

/// The identity of a native attempt in its pending marker (§1.4): the original intent with its
/// rune and parameter forms.
pub type NativeMarkerIntent = (
    SpellCastIntent,
    Option<ItemSpellCastIntent>,
    Option<ParameterSpellCastIntent>,
    Option<LegacyRuneUse>,
);

impl ChannelSpellStates {
    pub fn has_pending_native(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending_native.iter().any(|p| p.is_for(actor, session))
    }
}

#[derive(Debug)]
pub struct PreparedNativeCombatCast {
    pub field_removal: Option<Box<crate::map::facts::PreparedSceneClose>>,
    pub shield_slam_debuff:
        Option<oteryn_gameplay_spell_rules::native_actor_states::NextAutoAttackEffect>,
    pub outgoing_charms: Option<outgoing_charms::PreparedOutgoingCharms>,
    pub leech_inputs: Vec<item_spell_augments::leech_projection::Target>,
    pub item_spell_leech: (u32, u32),
    pub corpse_companion: Option<native_companion_item_cast::PreparedCorpseCompanionState>,
    pub direct_companion: Option<native_companion_item_cast::PreparedDirectCompanionState>,
    pub field_policy_revision: Option<String>,
    pub carried_target: Option<native_world_item_cast::CarriedTargetBinding>,
    pub item_operations: Vec<crate::durability::spell_items_abi::SpellItemOperation>,
    pub item_creations: Vec<ordinary_combat::OrdinaryItemCreation>,
    pub party: Option<super::super::party_spell_owner::SourcePartyWorld>,
    pub before: PlayerSpellState,
    pub paid: PlayerSpellState,
    pub batch: OwnerCombatBatch,
    pub tile_facts: BTreeMap<TilePosition, TileFlags>,
    pub roster: PositionedActorsNear,
    pub training: PreparedPlayerTraining,
    pub timers: Option<ValidatedTimerInstall>,
    // Keep the expanded numerical owner out of every cast/reconciliation future frame.
    pub magnitude: Option<Box<PreparedMagnitudeOwner>>,
    pub facts_binding: crate::spell::owned_cast_facts::CastFactsBinding,
    pub creatures: Vec<crate::foundation::CompanionSnapshot>,
    pub players: Vec<(ExactActorRef, GameSessionId, PlayerSpellState)>,
    pub equipment: crate::durability::character_equipment::EquipmentSnapshot,
    pub presentation: Option<super::super::spell_presentations::PreparedPresentation>,
    pub installation: Option<PreparedOwnerInstallation>,
}

#[derive(Debug)]
pub struct PreparedOwnerInstallation {
    pub physical: crate::foundation::StagedSpellBatch,
    pub player: super::PlayerBatchPreflight,
    pub paid: PlayerSpellState,
}

impl PreparedNativeCombatCast {
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    fn current_connection_binding(
        &self,
        runtime: &ChannelRuntimeV1,
        owned: &OwnedCastFacts,
        reconnect: Option<
            &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
        >,
    ) -> Result<crate::spell::owned_cast_facts::CastFactsBinding, Error> {
        let mut expected = self.facts_binding.clone();
        if owned.binding().connection_generation != expected.connection_generation {
            let actual = runtime.binding();
            let character = crate::domain::CharacterId::from_bytes(self.facts_binding.character)
                .map_err(|_| Error::InvalidBatch)?;
            if !reconnect.is_some_and(|proof| {
                proof.matches(
                    crate::foundation::ConnectionGeneration::new(expected.connection_generation)
                        .expect("qualified original connection"),
                    crate::foundation::ConnectionGeneration::new(
                        owned.binding().connection_generation,
                    )
                    .expect("qualified current connection"),
                    self.batch.command,
                    character,
                    self.batch.current_lease_generation,
                    actual.runtime_scope(),
                    actual.scope_generation().get(),
                )
            }) {
                return Err(Error::SnapshotChanged);
            }
            expected.connection_generation = owned.binding().connection_generation;
        }
        Ok(expected)
    }
    /// Invoked by the source writer only on its NEW-write branch, before its first INSERT.
    /// A genuine historical receipt instead completes the already accepted immutable decision.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    pub fn validate_new_write(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        owned: &OwnedCastFacts,
        original_owned: &OwnedCastFacts,
        spell: &SpellDefinition,
        now: u64,
        reconnect: Option<
            &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
        >,
    ) -> Result<(), Error> {
        owned
            .check_current_access(spell, now)
            .map_err(|_| Error::InvalidBatch)?;
        if owned.binding() != &self.current_connection_binding(runtime, owned, reconnect)?
            || owned.wheel_revision() != original_owned.wheel_revision()
            || states.get(
                runtime,
                self.batch.caster,
                self.batch.command.game_session_id(),
            ) != Some(&self.before)
        {
            return Err(Error::SnapshotChanged);
        }
        runtime.validate_positioned_actors_near(&self.roster)?;
        for creature in &self.creatures {
            runtime.validate_companion_snapshot(creature)?;
        }
        for (actor, session, before) in &self.players {
            if states.get(runtime, *actor, *session) != Some(before) {
                return Err(Error::SnapshotChanged);
            }
        }
        if let Some(magnitude) = &self.magnitude {
            magnitude.validate_current_with_lookup(
                runtime,
                &self.before,
                owned.magnitude().ok_or(Error::InvalidBatch)?,
                &|actor| {
                    self.players
                        .iter()
                        .find(|(a, _, _)| *a == actor)
                        .map(|(_, _, p)| p)
                },
            )?;
        }
        Ok(())
    }
    /// All bounded owner allocations happen before the source cost transaction can COMMIT.
    /// A retained unknown outcome refreshes these proofs before any retry of durable work.
    pub fn stage_installation(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        bounty_leech: &[crate::gameplay_transport::task_board::bounty_talisman::SpellLeech],
    ) -> Result<(), Error> {
        if let Some(companion) = self.direct_companion.as_mut() {
            companion
                .reservation
                .reserve_physical(runtime)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        if let Some(companion) = self.corpse_companion.as_mut() {
            companion
                .spawn
                .reserve_physical(runtime)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        if let Some(timers) = self.timers.as_mut() {
            timers
                .refresh_current(
                    states.spell_timers.as_ref().ok_or(Error::InvalidBatch)?,
                    runtime.owner_fence()?,
                    &self.batch,
                )
                .map_err(|_| Error::SnapshotChanged)?;
        }
        let physical_batch = self
            .outgoing_charms
            .as_ref()
            .map_or(&self.batch, |charms| &charms.batch);
        if let Some(charms) = &self.outgoing_charms {
            charms.validate_fatal_holds(states)?;
        }
        let mut physical = match self
            .outgoing_charms
            .as_ref()
            .and_then(|charms| charms.children.as_ref())
        {
            Some(children) => runtime.stage_spell_batch_with_children(physical_batch, children)?,
            None => runtime.stage_spell_batch(physical_batch)?,
        };
        let mut player = super::stage_player_batch_with_magnitude(
            runtime,
            states,
            &self.batch,
            Some(self.paid.clone()),
            self.magnitude.as_deref(),
        )
        .map_err(|_| Error::PlayerVitalsOwnerRequired)?;
        if self
            .outgoing_charms
            .as_ref()
            .is_some_and(|charms| charms.children.is_some())
        {
            player.join_charm_children(physical_batch)?;
        }
        player.stage_item_spell_leech(runtime, &physical, &self.leech_inputs, bounty_leech)?;
        // A committed-but-uninstalled attempt retains its original legality grant and death
        // identity. A new-write verdict may replace the grant after fresh qualification.
        if let Some(original) = self.installation.as_ref() {
            player.pvp_locks.clone_from(&original.player.pvp_locks);
            player.deaths.clone_from(&original.player.deaths);
        }
        states
            .deaths
            .try_reserve(self.batch.effects.len())
            .map_err(|_| Error::InvalidBatch)?;
        states
            .pvp_locks
            .try_reserve(self.batch.effects.len().saturating_mul(2).saturating_add(1))
            .map_err(|_| Error::InvalidBatch)?;
        runtime.reserve_spell_batch(&mut physical)?;
        self.installation = Some(PreparedOwnerInstallation {
            physical,
            player,
            paid: self.paid.clone(),
        });
        if let Some(presentation) = &self.presentation {
            states
                .presentations
                .as_mut()
                .ok_or(Error::InvalidBatch)?
                .hold_prepared_before_sql(runtime, presentation, &self.batch)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        Ok(())
    }
    pub fn training_request(&self) -> Option<&BuildChangeRequest> {
        self.training.request()
    }
    pub fn batch(&self) -> &OwnerCombatBatch {
        &self.batch
    }
    /// Phase 1 of the commit (ARCH-SPELL-LOCK-2 §1.6): every check, borrowing only. It changes
    /// no runtime slot, player state, staged batch, training or companion reservation, so a
    /// refusal leaves the attempt fully retained for its retry.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    pub fn check_commit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        owned: &OwnedCastFacts,
        receipt: Option<&CommittedBuildChange>,
        companion_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedCompanionAcquisition,
        >,
        direct_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedDirectCompanionAcquisition,
        >,
        reconnect: Option<
            &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
        >,
    ) -> Result<CheckedNativeCommit, Error> {
        let current = states
            .get(
                runtime,
                self.batch.caster,
                self.batch.command.game_session_id(),
            )
            .ok_or(Error::SnapshotChanged)?;
        let mut expected_binding = self.current_connection_binding(runtime, owned, reconnect)?;
        if let Some(receipt) = receipt {
            if receipt.original_character_revision.get() != expected_binding.character_revision
                || receipt.after != *owned.durable_build()
            {
                return Err(Error::SnapshotChanged);
            }
            expected_binding.character_revision = receipt.committed_character_revision.get();
        }
        expected_binding.equipment_revision = self.equipment.revision;
        let current_equipment = owned.equipment();
        if current != &self.before
            || owned.binding() != &expected_binding
            || current_equipment.character != self.equipment.character
            || current_equipment.content_digest != self.equipment.content_digest
            || current_equipment.revision != self.equipment.revision
            || current_equipment.combat_mode != self.equipment.combat_mode
            || current_equipment.items != self.equipment.items
        {
            return Err(Error::SnapshotChanged);
        }
        for creature in &self.creatures {
            if !self
                .batch
                .effects
                .iter()
                .any(|e| e.target == creature.actor)
            {
                continue;
            }
            if runtime.validate_companion_snapshot(creature).is_err() {
                return Err(Error::SnapshotChanged);
            }
        }
        for (actor, session, before) in &self.players {
            if *actor != self.batch.caster && !self.batch.effects.iter().any(|e| e.target == *actor)
            {
                continue;
            }
            if states.get(runtime, *actor, *session) != Some(before) {
                return Err(Error::SnapshotChanged);
            }
        }
        if self.timers.is_some() && states.spell_timers.is_none() {
            return Err(Error::InvalidBatch);
        }
        if let Some(proof) = &self.timers {
            proof
                .validate_current(
                    states.spell_timers.as_ref().ok_or(Error::InvalidBatch)?,
                    runtime.owner_fence()?,
                    &self.batch,
                )
                .map_err(|_| Error::SnapshotChanged)?;
        }
        if let Some(proof) = &self.presentation {
            states
                .presentations
                .as_ref()
                .ok_or(Error::InvalidBatch)?
                .validate_prepared(runtime, proof, &self.batch)
                .map_err(|_| Error::SnapshotChanged)?;
        }
        let installation = self.installation.as_ref().ok_or(Error::InvalidBatch)?;
        runtime.validate_staged_spell_batch(&installation.physical)?;
        if let Some(companion) = self.direct_companion.as_ref() {
            companion
                .reservation
                .validate_current(runtime, &companion.restrictions)
                .map_err(|_| Error::SnapshotChanged)?;
            if !direct_receipt
                .is_some_and(|receipt| receipt.matches_reservation(&companion.reservation))
            {
                return Err(Error::InvalidBatch);
            }
        }
        if let Some(companion) = self.corpse_companion.as_ref() {
            companion
                .spawn
                .validate_current(runtime, &companion.restrictions)
                .map_err(|_| Error::SnapshotChanged)?;
            if !companion_receipt.is_some_and(|receipt| receipt.matches_spawn(&companion.spawn)) {
                return Err(Error::InvalidBatch);
            }
        }
        let anchor = self.batch.anchor.as_ref().ok_or(Error::InvalidAnchor)?;
        self.training
            .check_install(current, &installation.paid, anchor, receipt)
            .map_err(|_| Error::InvalidAnchor)?;
        let preview = self
            .training
            .qualified_preview(&installation.paid)
            .map_err(|_| Error::InvalidAnchor)?;
        installation
            .player
            .check_rebind_training(runtime, states, &preview)
            .map_err(|_| Error::InvalidAnchor)?;
        if let Some(charms) = &self.outgoing_charms {
            charms.validate_fatal_holds(states)?;
        }
        let owner = check_committed_owner_batch(
            runtime,
            states,
            &installation.physical,
            Some(&installation.player),
        )?;
        Ok(CheckedNativeCommit { owner })
    }
    /// Phase 2: the infallible install, only after [`Self::check_commit`] passed under the same
    /// held runtime and player-state guards, with the same receipts.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; phase 1 proved every slot, receipt and owner"
    )]
    pub fn install_commit(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        checked: CheckedNativeCommit,
        companion_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedCompanionAcquisition,
        >,
        direct_receipt: Option<
            &crate::durability::spell_item_transaction::CommittedDirectCompanionAcquisition,
        >,
    ) -> CombatBatchReceipt {
        let mut installation = self
            .installation
            .take()
            .expect("validated preallocated owner installation");
        self.training.install_into(&mut installation.paid);
        installation
            .player
            .install_rebind_training(installation.paid);
        let result = install_owner_batch(
            runtime,
            states,
            installation.physical,
            Some(installation.player),
            checked.owner,
        );
        #[cfg(feature = "qualification-cast-evidence")]
        if result.applied
            && let Some(magnitude) = &self.magnitude
        {
            let session = crate::gameplay_transport::format_connection_trace(
                *result.command.game_session_id().as_bytes(),
            );
            let command = result.command.command_id().get();
            for damage in magnitude.damage_components() {
                let Some((ordinal, evidence)) = damage.base_damage_evidence() else {
                    continue;
                };
                let mut hits = result.effects.iter().filter_map(|effect| {
                    (effect.target == damage.target)
                        .then(|| {
                            effect
                                .health
                                .and_then(|health| health.committed_health_loss())
                        })
                        .flatten()
                        .map(|loss| (effect.sub_ordinal, loss))
                });
                let Some((_, committed)) = hits.find(|(id, _)| *id == ordinal) else {
                    continue;
                };
                let committed_hits = result
                    .effects
                    .iter()
                    .filter(|effect| {
                        effect.target == damage.target
                            && effect
                                .health
                                .is_some_and(|health| health.committed_health_loss().is_some())
                    })
                    .count();
                let target = crate::gameplay_transport::format_connection_trace(
                    damage.target.placement_identity(),
                );
                let generation = damage.target.actor_local_generation();
                use oteryn_error_codes::{FieldValue, Level, Line};
                if let Some(roll) = evidence.harmony {
                    let line = Line::new(Level::Warn, "gameplay_transport", "c12_harmony_damage")
                        .field("session", FieldValue::Token(&session))
                        .field("command", FieldValue::U64(command))
                        .field("target", FieldValue::Token(&target))
                        .field("generation", FieldValue::U64(generation))
                        .field("pre_harmony_low", FieldValue::U64(roll.low))
                        .field("pre_harmony_high", FieldValue::U64(roll.high))
                        .field("multiplier_numerator", FieldValue::U64(roll.numerator))
                        .field(
                            "multiplier_denominator",
                            FieldValue::U64(crate::spell::harmony::MULTIPLIER_DENOMINATOR),
                        )
                        .field("rolled_damage", FieldValue::U64(roll.rolled))
                        .field("committed_damage", FieldValue::Owned(committed.to_string()));
                    oteryn_error_codes::emit("oteryn-game-server", &line);
                }
                if !evidence.base {
                    continue;
                }
                let line = Line::new(Level::Warn, "gameplay_transport", "c12_base_damage")
                    .field("session", FieldValue::Token(&session))
                    .field("command", FieldValue::U64(command))
                    .field("target", FieldValue::Token(&target))
                    .field("generation", FieldValue::U64(generation))
                    .field("before", FieldValue::Owned(evidence.before.to_string()))
                    .field("after", FieldValue::Owned(evidence.after.to_string()))
                    .field(
                        "critical",
                        FieldValue::Token(if evidence.critical { "true" } else { "false" }),
                    )
                    .field("element", FieldValue::Token(evidence.element))
                    .field("committed", FieldValue::Owned(committed.to_string()))
                    .field("committed_hits", FieldValue::U64(committed_hits as u64))
                    .field(
                        "augment_bps",
                        FieldValue::U64(u64::from(evidence.augment_bps)),
                    )
                    .field(
                        "armor_blocked",
                        FieldValue::Owned(evidence.armor_blocked.to_string()),
                    );
                oteryn_error_codes::emit("oteryn-game-server", &line);
            }
        }
        if result.applied {
            if let Some(removal) = self.field_removal.take() {
                removal.publish();
            }
            if let Some(effect) = self.shield_slam_debuff {
                states.arm_shield_slam(runtime, &self.batch, &result, effect);
            }
            if let Some(charms) = &self.outgoing_charms {
                charms.install_fatal_holds(states);
                states.analyser_spell_charms(runtime, &self.batch, &result, &charms.damage);
            }
            if let Some(companion) = self.direct_companion.take() {
                companion
                    .reservation
                    .install_prevalidated(
                        runtime,
                        direct_receipt.expect("prevalidated actual direct COMMIT"),
                    )
                    .expect("same held guards preserve the prevalidated direct slot");
            }
            if let Some(companion) = self.corpse_companion.take() {
                crate::spell::companion_lifecycle::install_reserved_companion(
                    runtime,
                    companion.spawn,
                    &companion.restrictions,
                    companion_receipt.expect("prevalidated actual compound COMMIT"),
                )
                .expect("same held guards retain the prevalidated companion slot");
            }
            if let Some(proof) = self.presentation.take() {
                states
                    .presentations
                    .as_mut()
                    .expect("prevalidated real presentation owner")
                    .install_preflighted(
                        proof,
                        &result,
                        self.magnitude.as_ref().map_or(
                            oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                            |magnitude| magnitude.analyser_element(),
                        ),
                    );
            }
            if let Some(proof) = self.timers.take() {
                // The same exclusive states borrow retains this exact lane across preflight.
                states
                    .spell_timers
                    .as_mut()
                    .expect("prevalidated actual timer owner")
                    .install_preflighted(proof);
            }
        }
        result
    }
}

/// Proof that [`PreparedNativeCombatCast::check_commit`] passed; only its install consumes it.
#[derive(Debug)]
pub struct CheckedNativeCommit {
    pub owner: super::CheckedOwnerBatch,
}

pub fn tile(p: MovementLocalPosition) -> TilePosition {
    TilePosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}
