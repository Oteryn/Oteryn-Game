//! Scripts that a plain USE starts without a callback row, and tiles that throw a player about.
//! Both live in Channel memory; what a player keeps comes from a row that the script credits.

use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::tile_entries;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
use oteryn_gameplay_quests::quest::use_starts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

/// The number that decides about the fall, and the one that decides about the gasp.
pub const FALL_DIE: u8 = 0;

pub const GASP_DIE: u8 = 1;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// `None` when no row names the object, which leaves the USE to the other mechanics.
    pub async fn start_unowned_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        map: &BundleMap,
        (at, key): (Position, u64),
    ) -> Option<UseOutcome> {
        let shown = tile_entries(map, local(at))?
            .entries
            .into_iter()
            .find(|(entry, _)| *entry == key)?
            .1
            .appearance_id;
        let starts = use_starts::of_object(shown)?;
        Some(self.host.start_use(actor, command, at, starts).await)
    }

    /// The stored values of the player fit none of the rows of this object.
    pub async fn start_missed_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        rows: &[&Callback],
    ) -> UseOutcome {
        match use_starts::of_missed(rows.iter().map(|row| row.key.as_str())) {
            Some(starts) => self.host.start_use(actor, command, at, starts).await,
            None => UseOutcome::rejected(),
        }
    }
}
