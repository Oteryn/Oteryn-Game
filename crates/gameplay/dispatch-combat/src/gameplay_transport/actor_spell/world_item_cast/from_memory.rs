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

use crate::durability::spell_item_transaction as items;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::actor_spell::world_item_cast::CommittedConjureCooldown;
use crate::spell::SpellDefinition;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::{
    CheckedOwnerBatch, check_committed_owner_batch,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, SpellCastOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::NotRecorded;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;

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
