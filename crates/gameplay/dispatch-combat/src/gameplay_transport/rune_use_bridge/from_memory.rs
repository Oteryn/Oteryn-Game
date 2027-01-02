//! A rune answered from memory (channel memory save design 8.4).
//!
//! The rune comes from the copy of what the Character carries, the target from the live Channel,
//! and the cast is the one of a spell without items. The used charge is one entry of the list,
//! recorded after the last check of the cast and before its effect, under the same guards: the
//! player sees either both or nothing, and nothing is awaited but the copy.
//!
//! A worn rune, the Tibiadrome (where no charge is used up), a rune that changes the ground or a
//! creature's owner, a hit on a player and a hit that a quest counts stay with
//! [`ComposedFreshAdmission::use_legacy_rune`] and its transaction.

use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::actor_spell::native_combat_cast::from_memory::{
    CarriedRune, casts_from_the_bag,
};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::gameplay_transport::rune_use_bridge::{
    caster_refusal, is_plain, needs_field_runes, outcome, rune_of, spell_disposition,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, NotRecorded,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::{
    PLANS, SAVED_WITHIN, entry_of,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_items::hotkey_search::HotkeyRefusal;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use std::num::NonZeroU32;
use std::sync::Arc;
use tokio::time::Instant;

/// The rune a USE takes, as the route resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarriedRuneSource {
    /// The item that a handle names.
    Item([u8; 16]),
    /// The first one of a kind.
    Definition(NonZeroU32),
}

/// The row revision that a rune of the copy states. The copy holds none, and the entry of the
/// list compares the definition and the quantity instead; the wire form asks for a positive one.
pub const COPIED_REVISION: u64 = 1;

/// One look at a rune.
pub enum Turn {
    Answered(UseOutcome),
    /// The stored route decides. Nothing has happened.
    NotFromMemory,
    /// The carried items moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

pub fn turned(disposition: UseDisposition) -> Turn {
    Turn::Answered(outcome(disposition))
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// One rune out of a carried bag, answered from memory. `None` leaves it to
    /// [`Self::use_legacy_rune`]; nothing has happened then.
    pub async fn use_carried_rune(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: CarriedRuneSource,
        visible: bool,
        field_runes: bool,
    ) -> Option<UseOutcome> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let (journal, saved) = self.journal_of(&fence)?;
        let intent = self.with_runtime_floor(intent.clone());
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            // A repeated command is answered without the copy: its rune may be used up.
            if let Some((disposition, _)) = self.repeated_use(actor, command).await {
                return Some(outcome(disposition));
            }
            if !self.may_use_rune_from_memory(session) {
                return None;
            }
            let copy = self.carried_copy(journal, saved, fence).await?;
            // The access is known, so nothing is read for it.
            let budget = AdmissionRetryBudget::for_command(self.root);
            let access = self
                .refresh_and_apply_spell_access_with_budget(actor, session, Some(&budget))
                .await;
            drop(budget);
            let turn = Box::pin(self.rune_turn(
                actor,
                command,
                (fence, source),
                (journal, &copy),
                (&intent, visible, field_runes),
                &access,
            ))
            .await;
            match turn {
                Turn::Answered(answer) => return Some(answer),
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

    /// Check, plan, record and cast one rune, in one turn of the Channel guards.
    pub async fn rune_turn(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        (fence, source): (CurrentCharacterItemFence, CarriedRuneSource),
        (journal, carried): (&ChannelJournal, &Arc<ItemUseInventory>),
        (intent, visible, field_runes): (&UseIntent, bool, bool),
        access: &Arc<RegisteredSpellAccessOwner>,
    ) -> Turn {
        let session = command.game_session_id;
        let Ok(reference) =
            CommandId::new(command.command_id).map(|id| CommandRef::new(session, id))
        else {
            return Turn::NotFromMemory;
        };
        let Some(native) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return Turn::NotFromMemory;
        };
        // The lock order of a stored cast without its lane: a cast that holds the lane has
        // reserved every actor it changes.
        let (mut runtime, mut states) = self.runtime_with_spell_states().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let (runtime, states, attack) = (&mut *runtime, &mut *states, &mut *attack);
        let Some(index) =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                runtime,
                self.active_generation,
            )
        else {
            return Turn::NotFromMemory;
        };
        if !oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor(runtime, states, actor, fence)
            || states.is_dead(actor)
            || !states.spell_idle(runtime, actor, session)
            || runtime.is_tibiadrome(actor)
        {
            return Turn::NotFromMemory;
        }
        let reserved = states.item_uses.reserved_sources(actor, session);
        let item = match source {
            CarriedRuneSource::Item(instance) if !reserved.contains(&instance) => {
                entry_of(carried, instance)
            }
            CarriedRuneSource::Item(_) => None,
            CarriedRuneSource::Definition(wanted) => {
                let Some((key, revision)) = index.definition_at(wanted) else {
                    return Turn::NotFromMemory;
                };
                let definition = TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: revision.into(),
                };
                match carried.first_use_source(&definition, reserved) {
                    Ok((item, equipped)) => (!equipped).then_some(item),
                    // The copy is all that the Character carries, so the last one is gone.
                    Err(HotkeyRefusal::NothingFound) => {
                        return turned(UseDisposition::NothingToUse);
                    }
                    Err(_) => None,
                }
            }
        };
        let Some(item) = item else {
            return Turn::NotFromMemory;
        };
        let Some(spell) = rune_of(self.spells, native, &item.definition, is_plain(intent))
            .filter(|spell| casts_from_the_bag(spell))
            .filter(|spell| field_runes || !needs_field_runes(spell))
        else {
            return Turn::NotFromMemory;
        };
        let (Some(number), Some(state)) =
            (self.rune_index(spell), states.get(runtime, actor, session))
        else {
            return Turn::NotFromMemory;
        };
        if !self
            .states
            .player_trades
            .physical(session, Some(item.item_instance_id))
        {
            return turned(UseDisposition::Rejected);
        }
        if let Some(refused) =
            caster_refusal(runtime, actor, session, state, spell, self.owner_now())
        {
            return turned(refused);
        }
        if !visible {
            return turned(UseDisposition::TargetIllegal);
        }
        let (target, legacy) =
            match self.rune_target(runtime, states, actor, spell, intent.clone(), fence) {
                Ok(found) => found,
                Err(refusal) => {
                    return Turn::Answered(UseOutcome {
                        refusal_detail: refusal.detail,
                        ..outcome(refusal.disposition)
                    });
                }
            };
        let Ok((entry, after)) = self.host.rune_charge(command, &fence, carried, item) else {
            return Turn::NotFromMemory;
        };
        let mut entry = Some((entry, after));
        let mut not_recorded = None;
        let mut pay = || {
            let Some((entry, after)) = entry.take() else {
                return false;
            };
            not_recorded = journal
                .record_item(entry.with_values(), carried, after)
                .err();
            not_recorded.is_none()
        };
        let cast = self
            .cast_carried_rune(
                (actor, reference, spell),
                access,
                (&mut *runtime, &mut *states, &mut *attack),
                &objects,
                CarriedRune {
                    intent: ItemSpellCastIntent {
                        intent: SpellCastIntent {
                            spell: number,
                            target,
                            aim_at_target: false,
                        },
                        rune_item_instance: item.item_instance_id,
                        expected_state_revision: COPIED_REVISION,
                        target_item: None,
                    },
                    legacy,
                    pay: &mut pay,
                },
            )
            .await;
        match cast {
            Some(Ok(())) => {}
            Some(Err((disposition, _))) => return turned(spell_disposition(disposition)),
            None => {
                return match not_recorded {
                    None | Some(NotRecorded::Off) => Turn::NotFromMemory,
                    Some(NotRecorded::Differs) => Turn::Again,
                    Some(NotRecorded::Frozen) => Turn::Frozen,
                    // As a potion that the list does not take.
                    Some(
                        NotRecorded::Brake
                        | NotRecorded::Held
                        | NotRecorded::Full
                        | NotRecorded::Ended
                        | NotRecorded::Closed,
                    ) => turned(UseDisposition::Rejected),
                };
            }
        }
        states
            .item_uses
            .rune_used(runtime, (actor, session), command.command_id);
        states.analyser.supply(actor, session, &item.definition, 1);
        self.states.note_rune_cast(session);
        // A rune out of a bag is not what the next step, swing or cast reads.
        self.states.owner_copies.keep_after_command(session);
        turned(UseDisposition::Committed)
    }
}
