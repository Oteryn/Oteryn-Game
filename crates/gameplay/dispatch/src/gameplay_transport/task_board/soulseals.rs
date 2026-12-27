//! T114: one-use authorization, authoritative catalogue, and atomic solo entry.
use super::ComposedFreshAdmission;
use super::host::{AdmittedSession, UseCommand};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_transfer::CurrentCharacterItemFence;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_gameplay_dispatch_core::gameplay_transport::task_board::soulseals::Quote;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::task_board::soulseals::Quotes;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_progression::gameplay_transport::task_board::soulseals::SOULPIT_STATIONS;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Publishes the recorded entry of an answered command again.
    pub(in crate::gameplay_transport) async fn replay_soulseal_entry(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Result<(), ()> {
        match self.retry_native_soulpit(admitted, id, payload).await {
            Ok(Some(outcome)) => self.soulpit_result(outcome).map(|_| ()),
            Ok(None) => Ok(()),
            Err(()) => Err(()),
        }
    }

    /// Enters the Soulpit with the fight that the Soulseals pay for.
    pub(in crate::gameplay_transport) async fn enter_soulseal_fight(
        &self,
        actor: crate::foundation::ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        species: String,
    ) -> Result<Option<super::host::UseOutcome>, ()> {
        self.enter_shared_soulpit(super::host::SoulpitEntryIntent {
            actor,
            command,
            encoded_intent: payload.into(),
            selected: Some(super::host::SoulpitSelection::Soulseals { species }),
        })
        .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "soulseal_quotes_tests.rs"]
mod tests;
