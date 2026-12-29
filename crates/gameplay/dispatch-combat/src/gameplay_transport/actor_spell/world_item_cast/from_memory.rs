//! Conjured runes, ammunition and food answered from memory (channel memory save design 8.4).
//!
//! The caster and the ground are those of every cast from memory. The reagent comes from the copy
//! of what the Character carries, and what is made goes into it. All of it is one entry of the
//! list, recorded after the last check of the cast and before its effect under the same guards:
//! the player sees either the paid cast with its items or nothing of both.
//!
//! A worn reagent, a full backpack (conjured food then falls on the ground), and an item that
//! decays from the moment it is made stay with [`ComposedFreshAdmission::cast_world_items`] and
//! its transaction, as every cast does while the list of the Channel is off.

use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::CharacterRevision;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::native_world_read::PreparedProjectileMap;
use crate::durability::spell_item_transaction as items;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::from_memory::{
    CastGuards, ground_in_memory,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::replay;
use crate::gameplay_transport::actor_spell::observe_vitals;
use crate::gameplay_transport::actor_spell::world_item_cast::CommittedConjureCooldown;
use crate::gameplay_transport::actor_spell::world_item_cast::grant_reads::GrantReads;
use crate::gameplay_transport::actor_spell::world_item_cast::{
    grants_items, nonce, prepare_item_grant,
};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::gameplay_transport::spell_access_facts::qualify_owned_cast_read;
use crate::spell::Execution;
use crate::spell::SpellDefinition;
use crate::spell::cast::OwnerCastRefusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::install_owner_batch;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::{
    CheckedOwnerBatch, check_committed_owner_batch,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, SpellCastOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::NotRecorded;
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::{
    PLANS, SAVED_WITHIN,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::Arc;
use tokio::time::Instant;

/// One look at a cast.
pub enum Turn {
    Answered(SpellCastOutcome, Option<CommittedConjureCooldown>),
    /// The stored route decides. Nothing has happened.
    NotFromMemory,
    /// The carried items moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

/// A checked cast that is ready to install, and what it does to the carried items.
pub type PlannedGrant = (
    PreparedWorldItemCast,
    CheckedOwnerBatch,
    items::CarriedGrant,
);

/// The answer to a cast that the list did not take.
pub fn unrecorded(reason: NotRecorded) -> Turn {
    match reason {
        NotRecorded::Off => Turn::NotFromMemory,
        NotRecorded::Differs => Turn::Again,
        NotRecorded::Frozen => Turn::Frozen,
        // As a potion that the list does not take.
        NotRecorded::Brake
        | NotRecorded::Held
        | NotRecorded::Full
        | NotRecorded::Ended
        | NotRecorded::Closed => Turn::Answered(SpellCastOutcome::rejected(), None),
    }
}

/// A refusal that the actor's own live state decides. The stored rows cannot answer otherwise.
pub const fn is_own_refusal(disposition: SpellCastDisposition) -> bool {
    matches!(
        disposition,
        SpellCastDisposition::CoolingDown
            | SpellCastDisposition::NotEnoughMana
            | SpellCastDisposition::NotEnoughSoul
    )
}

/// Undo a staged cast. Nothing of it was shown or stored.
pub fn release(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attempt: &PreparedWorldItemCast,
) {
    if attempt.physical.will_apply() {
        // The guards were not given up since the batch was staged, so the release finds its own
        // reservation, or none.
        let _released = runtime.release_definitely_uncommitted_spell_batch(&attempt.physical);
    }
    if let Some(presentations) = states.presentations.as_mut() {
        presentations.release_definitely_uncommitted(&attempt.presentation);
    }
}

/// The checks of a stored cast before and after its COMMIT. Absent when one fails.
pub fn reserve(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attempt: &mut PreparedWorldItemCast,
    spell: &SpellDefinition,
    now: SemanticTimeMicros,
) -> Option<CheckedOwnerBatch> {
    // Training that a level gained belongs to the transaction of the cast.
    if attempt.training.request().is_some() {
        return None;
    }
    let presentations = states.presentations.as_mut()?;
    presentations
        .hold_prepared_before_sql(runtime, &attempt.presentation, &attempt.batch)
        .ok()?;
    presentations
        .validate_prepared(runtime, &attempt.presentation, &attempt.batch)
        .ok()?;
    attempt.player.validate_current(runtime, states).ok()?;
    runtime.reserve_spell_batch(&mut attempt.physical).ok()?;
    attempt.owned.check_current_access(spell, now.get()).ok()?;
    let anchor = attempt.batch.anchor.as_ref()?;
    attempt
        .training
        .check_install(&attempt.before, &attempt.paid, anchor, None)
        .ok()?;
    let preview = attempt.training.qualified_preview(&attempt.paid).ok()?;
    attempt
        .player
        .check_rebind_training(runtime, states, &preview)
        .ok()?;
    check_committed_owner_batch(runtime, states, &attempt.physical, Some(&attempt.player)).ok()
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Cast a spell that makes carried items without a holder pass. `None` leaves it to
    /// [`Self::cast_world_items`]; nothing has happened then but the clock of the caster.
    pub async fn grant_from_memory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
    ) -> Option<SpellCastOutcome> {
        let (spell, active) = self.spells.source_indexed(intent.spell)?;
        if !active || !grants_items(spell) || !self.may_use_rune_from_memory(session) {
            return None;
        }
        let command = crate::foundation::CommandId::new(command_id)
            .map(|id| CommandRef::new(session, id))
            .ok()?;
        let fence = *self.states.owner_copies.caster(session)?.copy.read.fence();
        let (journal, saved) = self.host.journal_of(&fence)?;
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            let carried = self.host.carried_copy(journal, saved, fence).await?;
            // The access is known, so nothing is read for it.
            let budget = AdmissionRetryBudget::for_command(self.root);
            let access = self
                .refresh_and_apply_spell_access_with_budget(actor, session, Some(&budget))
                .await;
            drop(budget);
            let turn = Box::pin(self.grant_turn(
                (actor, command, fence),
                (spell, intent),
                (journal, &carried),
                &access,
            ))
            .await;
            match turn {
                Turn::Answered(answer, cooldown) => {
                    if let Some(cooldown) = cooldown {
                        cooldown.emit(self.emit, spell, *intent, command_id);
                    }
                    return Some(answer);
                }
                Turn::NotFromMemory => return None,
                Turn::Again => {}
                // The stored route waits for the same save, and it may wait no longer.
                Turn::Frozen => {
                    tokio::time::timeout_at(deadline, journal.thawed(&[saved]))
                        .await
                        .ok()?;
                }
            }
        }
        None
    }

    /// Plan, check, record and install one cast in one turn of the Channel guards.
    pub async fn grant_turn(
        &self,
        (actor, command, fence): (ExactActorRef, CommandRef, CurrentCharacterItemFence),
        (spell, intent): (&SpellDefinition, &SpellCastIntent),
        (journal, carried): (&ChannelJournal, &Arc<ItemUseInventory>),
        access: &Arc<RegisteredSpellAccessOwner>,
    ) -> Turn {
        let session = command.game_session_id();
        // The lock order of a stored cast without its lane: a cast that holds the lane has
        // reserved every actor it changes.
        let (mut runtime, mut states) = self.runtime_with_spell_states().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let (runtime, states, attack) = (&mut *runtime, &mut *states, &mut *attack);
        let cast = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates| SpellCastOutcome {
            refusal_detail: None,
            disposition: SpellCastDisposition::Cast,
            vitals: observe_vitals(runtime, states, actor, session),
        };
        let content = self
            .active_generation
            .and_then(|active| active.native_gameplay());
        let Some(content) = content.filter(|content| {
            current_item_actor(runtime, states, actor, fence)
                && runtime.content_pin().server_artifact_digest() == content.source_digest()
                && states.spell_idle(runtime, actor, session)
                && !states.is_dead(actor)
        }) else {
            return Turn::NotFromMemory;
        };
        let Ok(attacker) = crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
        else {
            return Turn::NotFromMemory;
        };
        match replay(
            runtime,
            states,
            actor,
            attacker,
            fence.character_lease_generation,
            command,
            intent,
        ) {
            Ok(Some(_)) => return Turn::Answered(cast(runtime, states), None),
            Ok(None) => {}
            Err(_) => return Turn::NotFromMemory,
        }
        // The sanctions of the Character were read when the command began.
        if crate::gameplay_transport::actor_spell::fresh_cast_stopped(
            self,
            runtime,
            states,
            (actor, session),
            intent,
            0,
            self.host.owner_now(),
        ) {
            return Turn::Answered(SpellCastOutcome::rejected(), None);
        }
        let planned = self
            .plan_grant(
                (actor, command, fence),
                (spell, intent, content),
                carried,
                access,
                (&mut *runtime, &mut *states, &mut *attack),
                &objects,
            )
            .await;
        let (mut attempt, checked, grant) = match planned {
            Some(Ok(planned)) => *planned,
            Some(Err(refusal)) => {
                self.states.owner_copies.keep_after_command(session);
                return Turn::Answered(
                    SpellCastOutcome {
                        refusal_detail: refusal.detail,
                        disposition: refusal.disposition,
                        vitals: observe_vitals(runtime, states, actor, session),
                    },
                    None,
                );
            }
            None => return Turn::NotFromMemory,
        };
        // An offered item is not taken, and every other change ends the offer.
        let trades = &self.states.player_trades;
        if !grant
            .changed()
            .iter()
            .all(|item| trades.physical(session, Some(*item)))
        {
            release(runtime, states, &attempt);
            return Turn::Answered(SpellCastOutcome::rejected(), None);
        }
        let Some((entry, after)) = grant.entry(self.root, &fence, attempt.request.clone()) else {
            release(runtime, states, &attempt);
            return Turn::NotFromMemory;
        };
        // From here to the installation nothing waits, and only the list can refuse the cast.
        if let Err(reason) = journal.record_item(entry.with_values(), carried, after) {
            release(runtime, states, &attempt);
            return unrecorded(reason);
        }
        attempt.training.install_into(&mut attempt.paid);
        attempt.player.install_rebind_training(attempt.paid);
        let receipt = install_owner_batch(
            runtime,
            states,
            attempt.physical,
            Some(attempt.player),
            checked,
        );
        let mut cooldown = None;
        if receipt.applied {
            states
                .analyser
                .supplies(actor, session, &attempt.request.operations);
            // The live inventory projection shows the made items and the used reagent.
            self.states.tutorial_sessions.inventory_changed(session);
            if let Some(at) = attempt.batch.now_us
                && spell.aggressive
            {
                attack.record_aggressive_spell(runtime, actor, session, at);
            }
            if let Some(presentations) = states.presentations.as_mut() {
                presentations.install_preflighted(
                    attempt.presentation,
                    &receipt,
                    oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                );
            }
            if matches!(spell.execution, Execution::Conjure { .. })
                && let (Some(started), Some(anchor)) = (attempt.batch.now_us, attempt.batch.anchor)
            {
                cooldown = Some(CommittedConjureCooldown {
                    started,
                    deadlines: anchor.cooldown_deadlines,
                    trace: attempt.connection_trace,
                });
            }
        }
        // What lies in a bag is not what the next step, swing or cast reads.
        self.states.owner_copies.keep_after_command(session);
        Turn::Answered(cast(runtime, states), cooldown)
    }

    /// Prepare a cast from the copies, reserve what it installs and make every check of the
    /// stored cast. Absent when the stored route decides; nothing is reserved then.
    pub async fn plan_grant(
        &self,
        (actor, command, fence): (ExactActorRef, CommandRef, CurrentCharacterItemFence),
        (spell, intent, content): (&SpellDefinition, &SpellCastIntent, &NativeGameplayState),
        carried: &ItemUseInventory,
        access: &Arc<RegisteredSpellAccessOwner>,
        (runtime, states, attack): CastGuards<'_>,
        objects: &crate::world_runtime::LocalObjectRuntime,
    ) -> Option<Result<Box<PlannedGrant>, OwnerCastRefusal>> {
        let session = command.game_session_id();
        let active = self.active_generation?;
        let room = self.host.rooms().gate_world_item_cast()?;
        let facts = ground_in_memory(runtime, states, room)?;
        let map = PreparedProjectileMap::new(room, runtime, objects).ok()?;
        let kept = self.states.owner_copies.caster(session)?;
        if *kept.copy.read.fence() != fence {
            return None;
        }
        attack.prepare_shared_experience_record(runtime, actor, session);
        let has_attacked_creature = attack
            .combat_state(actor, session, self.host.owner_now())
            .target
            .is_some();
        if !kept.unskulled
            && !crate::gameplay_transport::pvp_live::skull_permits_spell(
                spell,
                has_attacked_creature,
            )
        {
            return None;
        }
        // The caster of this command: its paid mana trains in the list.
        states
            .get_mut(runtime, actor, session)?
            .train_through_the_list();
        let state = states.get(runtime, actor, session)?;
        let level = state.character_facts().level;
        let quiver = kept.quiver.as_ref().map(|quiver| quiver.as_slice());
        let read = kept.copy.read.for_command(command, level, quiver, active)?;
        let now = self.host.owner_now();
        let owned = qualify_owned_cast_read(
            &read,
            command,
            &fence,
            runtime,
            actor,
            state,
            active,
            access,
            now.get(),
        )
        .ok()?;
        let gameplay_fence = CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: CharacterRevision::new(owned.binding().character_revision)
                .ok()?,
        };
        let authority = items::SpellItemAuthority::without_transaction(
            self.root,
            &fence,
            command,
            content.source_digest(),
        )?;
        // The draws of the stored cast.
        let decision = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(nonce(
            b"oteryn:world-item-draw:v1",
            actor,
            session,
            command.command_id().get(),
            &[],
        ));
        let stream = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
            content.source_digest(),
        );
        let mut ordinal = 0_u64;
        let mut invalid_draw = false;
        let mut draw = |minimum: i64, maximum: i64| {
            let sample = oteryn_simulation_determinism::deterministic_decision_u64(
                &stream,
                decision,
                "spell.cast.draw",
                ordinal,
            );
            if let (Ok(sample), Some(next)) = (sample, ordinal.checked_add(1)) {
                ordinal = next;
                crate::spell::uniform_draw(sample, minimum, maximum)
            } else {
                invalid_draw = true;
                minimum
            }
        };
        let reserved = states.item_uses.reserved_sources(actor, session).to_vec();
        let mut reads = GrantReads::kept((&*facts, map), carried, reserved);
        let prepared = Box::pin(prepare_item_grant(
            &mut reads,
            &authority,
            runtime,
            states,
            room,
            objects,
            content,
            owned,
            spell,
            *intent,
            gameplay_fence,
            command,
            now,
            &mut draw,
        ))
        .await;
        if invalid_draw {
            return None;
        }
        let mut attempt = match prepared {
            Ok(attempt) => attempt,
            Err(refusal) => return is_own_refusal(refusal.disposition).then_some(Err(refusal)),
        };
        let grant = reads.into_grant()?;
        let Some(checked) = reserve(runtime, states, &mut attempt, spell, self.host.owner_now())
        else {
            release(runtime, states, &attempt);
            return None;
        };
        Some(Ok(Box::new((attempt, checked, grant))))
    }
}
