//! The worn items that a quest script changes: one becomes another in its slot, or falls to the
//! ground. Both are durable writes of the server. They never wait for the unsaved play of the
//! player: a write that meets some asks for its save and comes again with the next turn.

use crate::durability::item_loop_move::LoopMoveRefusal;
use crate::durability::worn_item_exchange::{WornItemExchange, WornItemExchanged};
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::scripts::place_of;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Unsaved;
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{
    LoopMove, LoopMoveResult, LoopTarget,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::DebtKey;
use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_protocol_oteryn::item_view::{ItemMoveOutcome, WorldTilePosition};

/// The places on the body that both items may take. None: one never becomes the other.
fn shared_slots(native: &NativeGameplayState, from: &str, to: &str) -> Option<Vec<i16>> {
    let index = native.item_index()?;
    let (old, new) = (index.revision(from)?, index.revision(to)?);
    let worn = native.worn_equipment_policy(from, old)?;
    let next = native.worn_equipment_policy(to, new)?;
    // The store changes the key only.
    if old != new {
        return None;
    }
    let slots: Vec<i16> = worn
        .claims()
        .iter()
        .zip(next.claims())
        .filter(|((_, before), (_, after))| before.is_ok() && after.is_ok())
        .map(|((slot, _), _)| i16::from(*slot))
        .collect();
    (!slots.is_empty()).then_some(slots)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Whether nothing is left to do. The same command exchanges once, however often it is asked.
    pub async fn exchange_worn(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        (from, to): (&'static str, &'static str),
        source: Option<[u8; 16]>,
    ) -> bool {
        let Some((native, slots)) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| Some((native, shared_slots(native, from, to)?)))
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
                    slots,
                    source,
                    content_digest: native.source_digest(),
                },
            )
            .await;
        drop(writing);
        match exchanged {
            Ok(WornItemExchanged::Exchanged) => {}
            Ok(WornItemExchanged::NotWorn) => {
                if source.is_some() {
                    let scripts = quest_scripts::of_uses()
                        .iter()
                        .filter(|(on, _)| on.items.iter().any(|item| item == from))
                        .map(|(_, script)| *script)
                        .collect::<Vec<_>>();
                    self.run_own_scripts((actor, session), command, &scripts)
                        .await;
                }
                return true;
            }
            Ok(WornItemExchanged::Refused) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=quest_script_exchange_refused reason=fence",
                );
                // The next try reads the fence again, or finds that the session has ended.
                return false;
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

    /// Whether nothing is left to do. The item takes the way of a player who drops it. `named`
    /// is the item of an earlier try whose answer may be lost: its receipt decides first, because
    /// the item is worn no more and the player may have moved away.
    pub async fn drop_worn(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        items: &'static [String],
        (debt, named): (DebtKey, Option<[u8; 16]>),
    ) -> bool {
        let fence = match self.current_quest_fence_durable(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return true,
            Err(_) => return false,
        };
        let using = UseCommand {
            game_session_id: session,
            command_id: command.command_id().get(),
            item_fence: Some(fence.item_fence()),
        };
        if named.is_some() {
            match Box::pin(self.host.probe_loop_move_receipt(actor, using)).await {
                Ok(ReceiptOutcome::Committed(ItemMoveOutcome::Moved)) => {
                    self.states.tutorial_sessions.inventory_changed(session);
                    return true;
                }
                // Nothing fell, so the item is still there.
                Ok(ReceiptOutcome::NotIssued | ReceiptOutcome::Committed(_)) => {}
                Ok(ReceiptOutcome::ReceiptReadFailed(_) | ReceiptOutcome::IssuedUnknown(_))
                | Err(_) => return false,
            }
        }
        // The rows are older than the gear until its save.
        if self.states.owes_worn(session) {
            return false;
        }
        let Some(worn) = self.host.worn_equipment(actor, session).await else {
            return false;
        };
        let mut falling = worn
            .items
            .iter()
            .filter(|item| items.contains(&item.definition.production_key))
            .map(|item| (item.item_instance_id, item.slot));
        let first = falling.next();
        let again = first
            .into_iter()
            .chain(falling)
            .find(|(item, _)| Some(*item) == named);
        let Some((item, slot)) = again.or(first) else {
            return true;
        };
        // A player on his way to another owner stands nowhere for a moment.
        let Some(at) = place_of(&*self.runtime.lock().await, actor) else {
            return false;
        };
        if !self.states.player_trades.physical(session, Some(item)) {
            return false;
        }
        let Some(writing) = self
            .states
            .server_item_write(session, Part::All, Unsaved::RefuseAny)
        else {
            return false;
        };
        if !self.name_debt_item(debt, Some(item)) {
            return false;
        }
        let moved = Box::pin(self.host.move_loop_item_with_house_capacity(
            actor,
            using,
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
            // The player or the item changed meanwhile, so the next try looks again.
            LoopMoveResult::Refused(LoopMoveRefusal::Stale | LoopMoveRefusal::Rejected) => {
                self.name_debt_item(debt, None);
                false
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
