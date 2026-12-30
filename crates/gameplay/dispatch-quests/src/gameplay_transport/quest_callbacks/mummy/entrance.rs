//! An ordinary bundle teleport must not bypass the World admission owner.
use super::*;
use crate::durability::npc_travel::TravelOccurrence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use crate::map::{floor, overlay::TilePos, view::placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, last_position::AdmissionPosition, npc_trade_command::derived,
    pvp_live::locks::pz_blocked,
};
use oteryn_gameplay_world_change::counter::ordered_use::entry_route;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub(in crate::gameplay_transport::quest_callbacks) async fn step_world_change_entry(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(at) = native(entered.position()) else {
            return entered;
        };
        let Some(route) = entry_route((at.x, at.y, at.floor)) else {
            return entered;
        };
        let (x, y, floor) = route.to;
        let to = TilePos { x, y, floor };
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let Some(key) = placement_key(at, route.ordinal) else {
            return entered;
        };
        let matches = || {
            map.facts
                .quest_callback_native_teleport(key, route.appearance, to)
        };
        if !matches() {
            return entered;
        }
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return entered;
        };
        {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                return entered;
            };
            let blocked = pz_blocked(&states, actor, session, self.owner_now());
            let target = MovementLocalPosition {
                x: x.into(),
                y: y.into(),
                floor: -i16::from(floor),
            };
            if states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical(session, None)
                || floor::prepare_quest_callback_teleport(
                    &runtime,
                    &self.movement_cells,
                    actor,
                    session,
                    entered,
                    target,
                    blocked,
                    &floor::BundleDoors(&map.facts),
                )
                .is_err()
            {
                return entered;
            }
        }
        let Some(command) =
            super::super::step_command(actor, session, entered.revision(), self.reset_epoch)
        else {
            return entered;
        };
        let Ok(occurrence) = TravelOccurrence::from_bytes(derived(
            b"world-change-entry",
            session,
            command.command_id().get(),
        )) else {
            return entered;
        };
        let Ok(Some(arrival)) = self
            .root
            .commit_world_change_entry(
                self.character,
                self.holder,
                fence,
                self.reset_epoch,
                route.from,
                occurrence,
            )
            .await
        else {
            return entered;
        };
        let after = self
            .commit_callback_portal(permit, actor, session, entered, (at, to), None, matches)
            .await;
        // If the live landing raced another actor, leave the obligation for admission.
        if native(after.position()) == Some(to) {
            let budget = AdmissionRetryBudget::for_command(self.root);
            let decided = AdmissionPosition::Arrival(arrival, None, None);
            self.consume_admitted_newhaven_arrival(&budget, session, actor, Some(&decided))
                .await;
        }
        after
    }
}
