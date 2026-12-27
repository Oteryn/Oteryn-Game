//! The worn items that a quest script changes: one becomes another in its slot, or falls to the
//! ground. Both are durable writes of the server. They never wait for the unsaved play of the
//! player: a write that meets some asks for its save and comes again with the next turn.

use crate::durability::worn_item_exchange::{WornItemExchange, WornItemExchanged};
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::scripts::place_of;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Unsaved;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{
    LoopMove, LoopMoveResult, LoopTarget,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part;
use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

/// Both items are known and go to the same place on the body.
pub fn exchangeable(native: &NativeGameplayState, from: &str, to: &str) -> bool {
    let Some(index) = native.item_index() else {
        return false;
    };
    let (Some(old), Some(new)) = (index.revision(from), index.revision(to)) else {
        return false;
    };
    let (Some(worn), Some(next)) = (
        native.worn_equipment_policy(from, old),
        native.worn_equipment_policy(to, new),
    ) else {
        return false;
    };
    // The store changes the key only.
    old == new
        && worn
            .claims()
            .iter()
            .zip(next.claims())
            .any(|((_, before), (_, after))| before.is_ok() && after.is_ok())
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Whether nothing is left to do. The same command exchanges once, however often it is asked.
    pub async fn exchange_worn(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        (from, to): (&'static str, &'static str),
    ) -> bool {
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .filter(|native| exchangeable(native, from, to))
        else {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=quest_script_exchange_refused reason=item from={from} to={to}"
            ));
            return true;
        };
        if !self.states.player_trades.physical(session, None) {
            return false;
        }
        let fence = match self.current_quest_fence_durable(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return true,
            Err(_) => return false,
        };
        // The copy of the worn items is dropped with this guard, so the next look reads them.
        let Some(writing) = self
            .states
            .server_item_write(session, Part::Worn, Unsaved::RefuseAny)
        else {
            return false;
        };
        let exchanged = self
            .root
            .exchange_worn_item(
                self.character,
                self.holder,
                fence.item_fence(),
                WornItemExchange {
                    command,
                    from: from.to_owned(),
                    to: to.to_owned(),
                    content_digest: native.source_digest(),
                },
            )
            .await;
        drop(writing);
        match exchanged {
            Ok(WornItemExchanged::Exchanged) => {}
            Ok(WornItemExchanged::NotWorn) => return true,
            Ok(WornItemExchanged::Refused) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=quest_script_exchange_refused reason=fence",
                );
                return true;
            }
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=quest_script_exchange_failed reason={error:?}"
                ));
                return false;
            }
        }
        self.states.tutorial_sessions.inventory_changed(session);
        let scripts = quest_scripts::after_exchange(from, to);
        self.run_own_scripts((actor, session), command, scripts)
            .await;
        true
    }

    /// Whether nothing is left to do. The item takes the way of a player who drops it.
    pub async fn drop_worn(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        items: &'static [String],
    ) -> bool {
        let Some(worn) = self.states.owner_copies.worn(session) else {
            return false;
        };
        let Some((item, slot)) = worn
            .equipment()
            .items
            .iter()
            .find(|item| items.contains(&item.definition.production_key))
            .map(|item| (item.item_instance_id, item.slot))
        else {
            return true;
        };
        let Some(at) = place_of(&*self.runtime.lock().await, actor) else {
            return true;
        };
        if !self.states.player_trades.physical(session, Some(item)) {
            return false;
        }
        let fence = match self.current_quest_fence_durable(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return true,
            Err(_) => return false,
        };
        let Some(writing) = self
            .states
            .server_item_write(session, Part::All, Unsaved::RefuseAny)
        else {
            return false;
        };
        let moved = Box::pin(self.host.move_loop_item_with_house_capacity(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: command.command_id().get(),
                item_fence: Some(fence.item_fence()),
            },
            LoopMove {
                item: ItemKey::Instance(item),
                count: None,
                target: LoopTarget::Ground(WorldTilePosition {
                    x: i32::from(at.x),
                    y: i32::from(at.y),
                    floor: i16::from(at.floor),
                }),
                slot: None,
            },
            false,
            None,
            Some(slot),
        ))
        .await;
        drop(writing);
        match moved {
            LoopMoveResult::Committed => {
                self.states.tutorial_sessions.inventory_changed(session);
                true
            }
            LoopMoveResult::Refused(_) | LoopMoveResult::TooFar => true,
            // The receipt of the same command tells the next try what this one did.
            LoopMoveResult::Busy
            | LoopMoveResult::HolderBusy(_)
            | LoopMoveResult::Retry
            | LoopMoveResult::Unknown => false,
        }
    }
}
