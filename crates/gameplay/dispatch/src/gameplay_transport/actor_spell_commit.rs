//! One physical Channel transaction and the existing player-vitals owner.
//! The guards are held through each phase: the check phase and the infallible install phase. Every fallible check,
//! clone, allocation and effect application occurs before either owner mutates. A physical
//! receipt replay never charges resources or installs another player successor.

#[cfg(test)]
use super::ChannelSpellStates;
#[cfg(test)]
use crate::foundation::ChannelRuntimeV1;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::StagedSpellBatch;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::spell::cast::PlayerSpellState;
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::combat_batch::OwnerCombatChange;
#[cfg(test)]
use crate::spell::combat_batch::{Error, OwnerCombatBatch};

pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::owner_commit::{
    stage_player_batch, stage_player_batch_with_attack,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::stage_due_player_batch;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::{
    CheckedOwnerBatch, PlayerBatchPreflight, check_committed_owner_batch, check_owner_batch,
    commit_owner_batch, install_owner_batch, stage_player_batch_with_magnitude,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_commit_tests.rs"]
mod tests;
