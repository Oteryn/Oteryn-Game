//! SRVGAP-C1: the existing map-object USE route owns Dawnport's vocation doors.
//! Crystal 201189f8 `data-global/scripts/actions/dawnport/vocation_door.lua:1-45`.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

use oteryn_gameplay_dispatch_core::gameplay_transport::dawnport_departure::Pending;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_dawnport_departure(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_dawnport_departure(actor, command, map, target)
            .await
    }

    /// Movement/logout finish an interrupted commit before they can overwrite its saved landing.
    pub(super) async fn resume_dawnport_departure(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        // A Guild Stone travel with an unknown outcome settles at the same points.
        if !self.resume_guild_stone_move(actor, session).await {
            return false;
        }
        let pending = match self.states.dawnport_departures.records.lock() {
            Ok(records) => records.get(&session).cloned(),
            Err(_) => return false,
        };
        let Some(pending) = pending else {
            return true;
        };
        if pending.actor != actor {
            // A new actor restores the durable landing through ordinary first entry.
            if let Ok(mut records) = self.states.dawnport_departures.records.lock() {
                records.remove(&session);
            }
            return true;
        }
        if self.states.spell_states.lock().await.is_dead(actor) {
            // Death's pending respawn supersedes the landing; its own transaction owns placement.
            if let Ok(mut records) = self.states.dawnport_departures.records.lock() {
                records.remove(&session);
            }
            return true;
        }
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        self.finish_dawnport_departure(pending).await.disposition == UseDisposition::Committed
    }

    async fn finish_dawnport_departure(&self, pending: Pending) -> UseOutcome {
        self.quests().finish_dawnport_departure(pending).await
    }
}
