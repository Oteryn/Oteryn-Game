//! The channel's own copy of the stored values a step or a swing needs.
//!
//! The channel owner keeps, for each online session, the last value it read of the worn
//! equipment, the quiver, the weapon proficiency, the Bounty talisman, the Cyclopedia row, the
//! PvP state and the facts of its Premium access. A copy is used only while
//! [`ComposedFreshAdmission::run_owner_watch`] proves once per second that this node still owns
//! the scope and that the stored revisions still match. Without that proof nothing is copied
//! and every caller reads as before.
//!
//! - The default answer to any change is to drop the copy; the next user reads again.
//! - A writer arms [`OwnerCopies::writing`] before its write. The guard drops the copy on every
//!   way out, so an unknown outcome or a cancelled write never leaves an old value behind.
//! - A reader takes a [`Note`] before it reads. A copy that was dropped while the read ran
//!   refuses the value; the reader repeats.
//! - A new value without a read is taken only from its exact predecessor.
//! - What a cast asks about its caster is read in the background, see [`caster_reads`].
//! - The held swing weapon outlives a dropped copy. [`OwnerCopies::gear_state`] says whether the
//!   worn equipment and the quiver it was taken from have moved.
//! - What a Character wears has one owner here, [`unsaved_worn`]. An equip that memory answered
//!   is worn at once and saved later, so every reader of the stored worn rows of a live
//!   Character settles its read there first.
use super::ComposedFreshAdmission;
#[cfg(test)]
#[allow(unused_imports)]
use super::spell_access_facts::OwnedCastRead;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_cyclopedia::CyclopediaDiscovery;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_equipment::{
    EquippedItem, MovementEquipmentSnapshot, RawLifecycleDurableFacts, WearFacts,
};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_progression::CurrentCharacterGameplayFence;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::imbuement::ImbuementElapsed;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::owner_watch::{OwnerStanding, OwnerWatch, WatchedSession};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::spell_items_abi::{DurableInventoryConsumption, InventoryCustody};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_simulation_determinism::SemanticTimeMicros;
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::GearState;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Writing;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{
    AccessCopy, Note, PvpCopy, PvpLocks, QuiverCopy, TalismanCopy,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{
    CAST_FOR, ENDED_READS, FORGOTTEN_READS, HOLD_AFTER,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{
    DiscoveryCopy, OwnerCopies, Part, Whose,
};

/// One proof read per channel per second.
const READ_EVERY: Duration = Duration::from_secs(1);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Makes one proof read. True when another owner holds the scope.
    pub(super) async fn prove_owner(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
    ) -> Result<bool, DurabilityError> {
        let copies = &self.states.owner_copies;
        let round = copies.begin_round();
        let asked: Vec<GameSessionId> =
            round.sessions.iter().map(|(session, _)| *session).collect();
        let watch = self
            .root
            .read_owner_watch(self.character, self.holder, scope, generation, &asked)
            .await?;
        Ok(copies.settle(&round, &watch))
    }

    /// Proves the Channel's ownership, and beside it keeps the casters read that the proof
    /// allows, the Market, and the Ground that live map polls show. Ends only when another owner
    /// holds the scope; the Channel then takes no further step and must stop.
    pub(super) async fn run_owner_watch(&self) {
        tokio::select! {
            biased;
            () = self.keep_owner_proven() => {}
            () = DurabilityRoot::with_background_holder(self.keep_casters_read()) => {}
            () = DurabilityRoot::with_background_holder(self.keep_market_read()) => {}
            // Players wait for it, so without read connections it takes its turn at the holder.
            () = self.keep_ground_read() => {}
        }
    }

    /// Makes one proof read per second. A failed read changes nothing but the age of the last
    /// proof.
    async fn keep_owner_proven(&self) {
        let (scope, generation) = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            (binding.runtime_scope(), binding.scope_generation())
        };
        if !matches!(scope, RuntimeScopeRefV1::Channel { .. }) {
            return std::future::pending().await;
        }
        let mut failing = false;
        loop {
            let next = Instant::now() + READ_EVERY;
            let read = match self.prove_owner(scope, generation).await {
                Ok(true) => {
                    super::operator_event("event=owner_watch_replaced");
                    self.runtime.lock().await.retire_owner_cycle();
                    return;
                }
                Ok(false) => self.refresh_timer_facts(scope.world_id()).await,
                Err(error) => Err(error),
            };
            match read {
                Ok(()) => failing = false,
                Err(error) => {
                    if !failing {
                        super::operator_event(&format!(
                            "event=owner_watch_unavailable error={error:?}"
                        ));
                    }
                    failing = true;
                }
            }
            self.watch_ordinary_until(next, &mut failing).await;
        }
    }

    /// Keeps the answer of staff enforcement no older than one visibility round between two
    /// proofs. A failed read only sends the players to their own reads.
    async fn watch_ordinary_until(&self, until: Instant, failing: &mut bool) {
        while Instant::now() < until {
            let next = Instant::now() + timer_facts::ORDINARY_EVERY;
            if let Err(error) = self.refresh_ordinary().await
                && !*failing
            {
                super::operator_event(&format!("event=owner_watch_unavailable error={error:?}"));
                *failing = true;
            }
            tokio::time::sleep_until(next.min(until)).await;
        }
    }
}

#[path = "owner_copy/caster_reads.rs"]
mod caster_reads;
#[path = "owner_copy/timer_facts.rs"]
mod timer_facts;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "owner_copy/tests.rs"]
mod tests;
