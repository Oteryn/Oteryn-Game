//! Play in memory, one save per Channel (channel memory save design, DUR-02 section 6.1).
//!
//! What happens in a Channel or Instance is shown at once and put into one ordered list, the
//! journal. About every five seconds the list is folded and written by one transaction in the
//! background, so no player and no monster waits for PostgreSQL. A crash loses the end of the
//! list and never the middle: whatever two Characters gave each other is durable for both or for
//! neither.
//!
//! The list carries experience from ordinary kills, skill and magic tries with the hunting
//! stamina, position with HP and mana, and conditions with cooldowns.
//!
//! An item action enters the list as one entry that is one of the ordinary item transactions
//! with all its proofs ([`QueuedItem`]). The saver commits these one after the other, in the order
//! of the list. What a Character carries is kept here as well ([`ChannelJournal::carried`]),
//! because it must change in the same moment as the list: the next action is planned from it and
//! never from the database, which is behind while an entry waits.
//!
//! Everything else still commits by itself. Such a commit-first action calls
//! [`ChannelJournal::commit_first`] with every Character it reads or changes: their waiting play
//! is saved before it, and nothing of them changes until it has ended. The caller must not hold
//! a `RevisionSlot` while it waits there, because the save takes the slots itself.
//!
//! It is on by default (owner decision 2026-12-24). `background_save = false` in the `[database]`
//! section of the node turns it off. Then the node makes no list, and the caller writes at once as
//! it always did; a list that is off answers [`NotRecorded::Off`].
mod figures;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::held;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::list;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::saver;

pub use figures::{Figures, Spread};
pub use list::AgedCorpses;
pub use saver::{ChannelOwner, RunEnd, SaveReport, SavedAll};

#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::CharacterId;
use crate::durability::channel_batch::ExperienceRules;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::channel_batch::{
    ConditionValue, ExperiencePoint, KillFacts, PositionValue, SaveSession, TrainingChange,
};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_progression::ExperienceRewardOccurrence;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::experience_gate::ExperienceGate;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_loop_move::LoopGroundItem;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_mint::queued::CorpseStage;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_queue::{NewCorpse, QueuedItem};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_use::ItemUseInventory;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(test)]
#[allow(unused_imports)]
use std::time::Duration;
#[cfg(test)]
#[allow(unused_imports)]
use tokio::time::Instant;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::KeptFreeze;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::new_id;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    CarriedRead, CarriedWrite, ChannelJournal, CommitFirst, CorpseRead, CorpseWrite, Corpses,
    Ended, ExperienceStep, Kinds, NotReady, NotRecorded, Play, SavedCredits, Timing, Unsaved,
};

#[cfg(test)]
pub(in crate::gameplay_transport) mod tests;
