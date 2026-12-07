//! One outstanding reservation can name its durable receipt owner.
use super::{CommandId, ExactActorRef, SessionCommands};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::promotion_scroll::PromotionScrollReceiptKey;
use crate::foundation::{CommandRef, GameSessionId};

#[derive(Clone)]
pub(in crate::gameplay_transport) enum UseReceipt {
    StoreClaim(
        CurrentCharacterItemFence,
        super::super::store::claim::Recovery,
    ),
    StorePurchase(
        CurrentCharacterItemFence,
        super::super::store::purchase_recovery::Recovery,
    ),
    Drome,
    Consumable(std::sync::Arc<super::super::item_use::RetainedConsumable>),
    CrystalPackage,
    CrystalOutcome(oteryn_protocol_oteryn::world_object::UseDisposition),
    Craft,
    Forge(CurrentCharacterItemFence),
    RewardBag([u8; 16]),
    Harvest,
    House,
    HousePodiumSet(CurrentCharacterItemFence),
    HouseCommand(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::use_receipt_recovery::HouseCommandReceipt>,
    ),
    HouseTransfer {
        fence: CurrentCharacterItemFence,
        transition: u64,
        transfer: [u8; 16],
    },
    MountTaming,
    PackedNpcTrade,
    Terrain,
    Coin,
    PromotionScroll(PromotionScrollReceiptKey),
    ItemMutation(std::sync::Arc<ItemMutationReceipt>),
    BankTalk,
    NpcTrade(
        oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        super::super::npc_trade_command::Mode,
    ),
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) enum RotationReply {
    WorldUse,
    Generic,
    House,
}

pub(in crate::gameplay_transport) enum ItemMutationReceipt {
    Move,
    /// The original House move parked before its writer ran.
    UnissuedMove,
    MapPickup(crate::durability::map_item_mint::MapItemMintRequest),
    HouseMove(crate::durability::consume_transform::HouseReceiptContext),
    HouseWrap {
        house: crate::durability::house_scope_handoff::HouseId,
        fence: CurrentCharacterItemFence,
        request: oteryn_protocol_oteryn::house_wrap::Request,
    },
    MailboxPost {
        item: [u8; 16],
        mailbox: u64,
    },
    ChannelRotation {
        map: bool,
        intent: Vec<u8>,
        reply: RotationReply,
    },
    HouseItemRotation {
        house: crate::durability::house_scope_handoff::HouseId,
        request: crate::durability::consume_transform::ConsumeTransformRequest,
        reply: RotationReply,
    },
    HouseBaseDecoration {
        house: crate::durability::house_scope_handoff::HouseId,
        bundle: [u8; 32],
        intent: Vec<u8>,
        reply: RotationReply,
    },
    InboxWithdrawal([u8; 16]),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ItemMoveIdentity {
    command_type: u32,
    fence: Option<CurrentCharacterItemFence>,
}

pub(in crate::gameplay_transport) struct PendingUseReceipt {
    pub command: CommandRef,
    pub wire: Vec<u8>,
    pub receipt: Option<UseReceipt>,
    pub awaiting_receipt: bool,
    item_move: Option<ItemMoveIdentity>,
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) struct TerrainQuestController {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
}

impl SessionCommands {
    pub(in crate::gameplay_transport) fn promotion_scroll_use_pending(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands.get(&session).is_some_and(|entry| {
                entry.lock().is_ok_and(|state| {
                    state.active
                        && state
                            .pending_delivery
                            .is_some_and(|pending| pending.proven_native.is_none())
                        && state.pending_use.as_ref().is_some_and(|pending| {
                            matches!(pending.receipt, Some(UseReceipt::PromotionScroll(_)))
                        })
                })
            })
        })
    }

    pub(in crate::gameplay_transport) fn recovered_terrain_quest(
        &self,
        session: GameSessionId,
    ) -> Option<CommandId> {
        let commands = self.0.lock().ok()?;
        commands
            .get(&session)?
            .lock()
            .ok()?
            .recovered_terrain_quests
            .first()
            .copied()
    }

    pub(in crate::gameplay_transport) fn set_terrain_quest_controller(
        &self,
        controller: TerrainQuestController,
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&controller.fence.game_session_id)
            && let Ok(mut state) = entry.lock()
            && !state.recovered_terrain_quests.is_empty()
            && state.terrain_quest_controller.is_none_or(|old| {
                old.fence.connection_generation <= controller.fence.connection_generation
            })
        {
            state.terrain_quest_controller = Some(controller);
        }
    }

    pub(in crate::gameplay_transport) fn terrain_quest_controller(
        &self,
        session: GameSessionId,
    ) -> Option<TerrainQuestController> {
        let commands = self.0.lock().ok()?;
        commands
            .get(&session)?
            .lock()
            .ok()?
            .terrain_quest_controller
    }

    pub(in crate::gameplay_transport) fn clear_recovered_terrain_quest(&self, command: CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
        {
            state.recovered_terrain_quests.remove(&command.command_id());
            if state.recovered_terrain_quests.is_empty() {
                state.terrain_quest_controller = None;
            }
        }
    }

    pub(in crate::gameplay_transport) fn remember_use_wire(
        &self,
        command: CommandRef,
        wire: &[u8],
    ) -> Option<()> {
        self.bind_use(command, wire, None)
    }

    /// Bind the original wire and a recovery owner together before an item writer can run.
    pub(in crate::gameplay_transport) fn bind_item_move(
        &self,
        admitted: &super::AdmittedSession,
        view: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Option<()> {
        self.bind_use(
            CommandRef::new(
                admitted.game_session_id,
                CommandId::new(view.command_id).ok()?,
            ),
            view.payload,
            Some(ItemMoveIdentity {
                command_type: view.command_type,
                fence: admitted.item_fence,
            }),
        )
    }

    fn bind_use(
        &self,
        command: CommandRef,
        wire: &[u8],
        item_move: Option<ItemMoveIdentity>,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_delivery?;
        if !state.active || pending.command != command.command_id().get() {
            return None;
        }
        // Autowalk dispatches the same reserved command again after reaching the target.
        if let Some(original) = &state.pending_use {
            return (original.command == command
                && original.wire == wire
                && original.item_move == item_move)
                .then_some(());
        }
        state.pending_use = Some(PendingUseReceipt {
            command,
            wire: wire.to_vec(),
            receipt: item_move
                .map(|_| UseReceipt::ItemMutation(std::sync::Arc::new(ItemMutationReceipt::Move))),
            awaiting_receipt: false,
            item_move,
        });
        Some(())
    }

    /// A parked Store command keeps the first receipt owner and its issuance facts.
    pub(in crate::gameplay_transport) fn bind_store_purchase(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
        create: impl FnOnce() -> super::super::store::purchase_recovery::Recovery,
    ) -> Option<super::super::store::purchase_recovery::Recovery> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        if !state.active || state.pending_delivery?.command != command.command_id().get() {
            return None;
        }
        let pending = state.pending_use.get_or_insert_with(|| PendingUseReceipt {
            command,
            wire: wire.to_vec(),
            receipt: None,
            awaiting_receipt: false,
            item_move: None,
        });
        if pending.command != command || pending.wire != wire || pending.item_move.is_some() {
            return None;
        }
        match &pending.receipt {
            Some(UseReceipt::StorePurchase(original, owner))
                if *original == fence && owner.matches(command, fence, command_type, wire) =>
            {
                Some(owner.clone())
            }
            None => {
                let owner = create();
                if !owner.matches(command, fence, command_type, wire) {
                    return None;
                }
                pending.receipt = Some(UseReceipt::StorePurchase(fence, owner.clone()));
                Some(owner)
            }
            _ => None,
        }
    }

    pub(in crate::gameplay_transport) fn set_use_receipt(
        &self,
        command: CommandRef,
        receipt: Option<UseReceipt>,
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
        {
            pending.receipt = receipt;
        }
    }

    pub(in crate::gameplay_transport) fn wait_for_use_receipt(&self, command: CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
        {
            pending.awaiting_receipt = true;
        }
    }

    pub(in crate::gameplay_transport) fn awaiting_use_receipt(&self, command: CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        state.pending_use.as_ref().is_some_and(|pending| {
                            if pending.command != command {
                                return false;
                            }
                            match &pending.receipt {
                                Some(UseReceipt::Consumable(_)) => state
                                    .pending_delivery
                                    .is_some_and(|delivery| delivery.proven_native.is_none()),
                                _ => pending.awaiting_receipt,
                            }
                        })
                    })
                })
        })
    }

    pub(in crate::gameplay_transport) fn crystal_use_pending(
        &self,
        session: GameSessionId,
    ) -> bool {
        let Ok(commands) = self.0.lock() else {
            return true;
        };
        commands.get(&session).is_some_and(|entry| {
            entry.lock().map_or(true, |state| {
                state.pending_use.as_ref().is_some_and(|pending| {
                    matches!(pending.receipt, Some(UseReceipt::CrystalPackage))
                })
            })
        })
    }

    pub(in crate::gameplay_transport) fn pending_use_receipt(
        &self,
        session: GameSessionId,
        original_fence: Option<CurrentCharacterItemFence>,
    ) -> Option<Option<(CommandRef, Vec<u8>, UseReceipt)>> {
        let commands = self.0.lock().ok()?;
        let Some(entry) = commands.get(&session) else {
            return Some(None);
        };
        let state = entry.lock().ok()?;
        let Some(pending) = &state.pending_use else {
            return Some(None);
        };
        let Some(receipt) = pending.receipt.clone() else {
            return Some(None);
        };
        let id = CommandId::new(state.pending_delivery?.command).ok()?;
        if state.active
            || state.ingress.outstanding() != 1
            || pending.command != CommandRef::new(session, id)
            || pending.item_move.is_some_and(|item_move| {
                original_fence.is_none() || item_move.fence != original_fence
            })
        {
            return None;
        }
        Some(Some((pending.command, pending.wire.clone(), receipt)))
    }
}
