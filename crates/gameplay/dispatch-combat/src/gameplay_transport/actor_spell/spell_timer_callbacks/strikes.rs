//! Due strikes use the same committed-cost SQL reader and physical combat owner as chains.

use crate::durability::spell_item_transaction as item_tx;
use crate::foundation::ChannelRuntimeV1;
use crate::spell::delayed_execution::{Error, SavedStrike, TimerPayload};

pub fn validate_numeric(
    runtime: &ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    saved: &SavedStrike,
) -> Result<(), Error> {
    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
    let state = states
        .get(
            runtime,
            saved.binding.caster,
            saved.binding.command.game_session_id(),
        )
        .ok_or(Error::StaleOwner)?;
    resolved
        .magnitude
        .validate_current_with_lookup(
            runtime,
            state,
            resolved.owned.magnitude().ok_or(Error::InvalidPayload)?,
            &|actor| {
                states
                    .actors
                    .iter()
                    .find(|(a, s, _)| *a == actor && states.get(runtime, *a, *s).is_some())
                    .map(|(_, _, s)| s)
            },
        )
        .map_err(|_| Error::StaleOwner)?;
    states
        .presentations
        .as_ref()
        .ok_or(Error::InvalidPayload)?
        .validate_prepared(runtime, &resolved.presentation, &resolved.batch)
        .map_err(|_| Error::StaleOwner)
}

/// Retiring a callback also retires its uncommitted presentation reservation.
pub fn cancel(
    runtime: &ChannelRuntimeV1,
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    command: crate::foundation::CommandRef,
) -> Result<(), Error> {
    let Some(timer) = states.spell_timers.as_mut() else {
        return Ok(());
    };
    let mut found = false;
    let presentations: Vec<_> = timer
        .payloads
        .iter()
        .filter_map(|p| match &p.payload {
            TimerPayload::Strike(saved) if saved.binding.command == command => {
                found = true;
                saved.resolved.as_ref().map(|r| r.presentation.clone())
            }
            _ => None,
        })
        .collect();
    if !found {
        return Ok(());
    }
    timer.cancel_strike(runtime, command)?;
    if let Some(outbox) = states.presentations.as_mut() {
        for presentation in presentations {
            outbox.release_definitely_uncommitted(&presentation);
        }
    }
    Ok(())
}

pub struct StrikeEvidence<'a> {
    pub runtime: &'a ChannelRuntimeV1,
    pub timer: &'a crate::spell::delayed_execution::SpellTimerOwner,
    pub saved: &'a SavedStrike,
    pub now: crate::foundation::owner_timer::SemanticTimeMicros,
    pub lease: u64,
    pub spell: crate::durability::item_mint::TypedDefinitionRef,
}

impl item_tx::due_read_seal::Sealed for StrikeEvidence<'_> {}

impl item_tx::CommittedSpellDueEvidence for StrikeEvidence<'_> {
    fn command(&self) -> crate::foundation::CommandRef {
        self.saved.binding.command
    }
    fn caster_placement_identity(&self) -> [u8; 16] {
        self.saved.binding.caster.placement_identity()
    }
    fn spell(&self) -> &crate::durability::item_mint::TypedDefinitionRef {
        &self.spell
    }
    fn content_digest(&self) -> [u8; 32] {
        self.runtime.content_pin().server_artifact_digest()
    }
    fn verify_current_retained_source(&self) -> Result<(), &'static str> {
        if !self
            .timer
            .contains_due_strike(self.runtime, self.saved, self.now)
        {
            return Err("committed strike missing");
        }
        match self.runtime.retained_spell_batch(
            self.saved.binding.caster,
            self.saved.binding.attacker,
            self.lease,
            self.saved.binding.command,
        ) {
            Ok(Some(receipt)) if receipt.binding == self.saved.binding.parent_binding => Ok(()),
            Err(crate::spell::combat_batch::Error::StaleCommand) => Ok(()),
            _ => Err("strike source receipt conflicts"),
        }
    }
}
