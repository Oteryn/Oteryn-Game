//! One outstanding reservation can name its durable receipt owner.
use super::CommandId;
use super::SessionCommands;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::promotion_scroll::PromotionScrollReceiptKey;
use crate::foundation::GameSessionId;
use crate::foundation::{CommandRef, ExactActorRef};

#[derive(Clone)]
pub enum UseReceipt {
    Appearance(CurrentCharacterItemFence),
    BankTalk,
    NpcCoinExchange(CurrentCharacterItemFence),
    Coin,
    Consumable(std::sync::Arc<super::super::item_use::RetainedConsumable>),
    ConsumeTransform(Vec<u8>),
    Catalyst(crate::durability::character_proficiency::ProficiencyOccurrence),
    Charm(CurrentCharacterItemFence),
    Craft,
    CrystalPackage,
    CrystalOutcome(oteryn_protocol_oteryn::world_object::UseDisposition),
    Dispenser(Vec<u8>),
    Drome,
    Forge(CurrentCharacterItemFence),
    FieldRemoval {
        tool: [u8; 16],
        binding: [u8; 32],
    },
    Harvest,
    House,
    HouseDestroy(std::sync::Arc<crate::durability::house_furniture_destroy::HouseDestroyCommand>),
    HouseCommand(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::use_receipt_recovery::house_command::HouseCommandReceipt>,
    ),
    HousePodiumSet(CurrentCharacterItemFence),
    HouseTransfer {
        fence: CurrentCharacterItemFence,
        transition: u64,
        transfer: [u8; 16],
    },
    Imbuement {
        binding: [u8; 32],
    },
    ImbuementItem {
        binding: [u8; 32],
    },
    ItemMutation(std::sync::Arc<ItemMutationReceipt>),
    MiningPick {
        binding: [u8; 32],
    },
    MagicConverter {
        transaction: [u8; 16],
        converter: [u8; 16],
    },
    Mail(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::mail::receipt::Receipt>,
    ),
    MountTaming(std::sync::Arc<super::super::mount_taming::Receipt>),
    NpcTrade(
        oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        super::super::npc_trade_command::Mode,
    ),
    PackedNpcTrade,
    PartyHunt {
        fence: CurrentCharacterItemFence,
        binding: [u8; 32],
    },
    Planting(Vec<u8>),
    Prey(CurrentCharacterItemFence),
    PromotionScroll(PromotionScrollReceiptKey),
    HouseGuildCommand(
        CurrentCharacterItemFence,
        std::sync::Arc<
            super::super::use_receipt_recovery::house_guild_command::HouseGuildCommandReceipt,
        >,
    ),
    QuickLoot {
        command_type: u32,
    },
    QuestDoor(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::quest_door_uses::Receipt>,
    ),
    Fishing(std::sync::Arc<super::super::item_craft::FishingTry>),
    RewardBag([u8; 16]),
    RewardMint,
    Skinning(Vec<u8>),
    StoreClaim(
        CurrentCharacterItemFence,
        super::super::store::claim::Recovery,
    ),
    StorePurchase(
        CurrentCharacterItemFence,
        super::super::store::purchase_recovery::Recovery,
    ),
    TaskBoard,
    Terrain,
    TimedItem {
        transaction: [u8; 16],
        binding: [u8; 32],
        reply: TimedReply,
    },
    Vip(CurrentCharacterItemFence, u32),
}

impl UseReceipt {
    pub fn owns_targeted_item_use(&self) -> bool {
        matches!(
            self,
            Self::HouseDestroy(_) | Self::Imbuement { .. } | Self::ImbuementItem { .. }
        )
    }
}

#[derive(Clone, Copy)]
pub enum RotationReply {
    WorldUse,
    Generic,
    House,
}

#[derive(Clone, Copy)]
pub enum TimedReply {
    NativeUse,
    Standalone,
}

pub enum ItemMutationReceipt {
    Move,
    RopePull,
    /// The original House move parked before its writer ran.
    UnissuedMove,
    MapPickup {
        mint: crate::durability::map_item_mint::MapItemMintRequest,
        reply: MapPickupReply,
    },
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

#[derive(Clone, Copy)]
pub enum MapPickupReply {
    ItemMove,
    ItemUse,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ItemMoveIdentity {
    pub command_type: u32,
    pub fence: Option<CurrentCharacterItemFence>,
}

pub struct PendingUseReceipt {
    pub command: CommandRef,
    pub wire: Vec<u8>,
    pub receipt: Option<UseReceipt>,
    pub awaiting_receipt: bool,
    pub item_move: Option<ItemMoveIdentity>,
}

#[derive(Clone, Copy)]
pub struct TerrainQuestController {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
}

impl SessionCommands {
    pub fn active_use_receipt_bound(&self, command: CommandRef) -> Option<bool> {
        let commands = self.0.lock().ok()?;
        let entry = commands.get(&command.game_session_id())?;
        let state = entry.lock().ok()?;
        Some(
            state.active
                && state.ingress.outstanding() == 1
                && state
                    .pending_delivery
                    .is_some_and(|pending| pending.command == command.command_id().get())
                && state.pending_use.as_ref().is_some_and(|pending| {
                    pending.command == command
                        && matches!(pending.receipt, Some(UseReceipt::Imbuement { .. }))
                }),
        )
    }

    pub fn condition_potion_use_pending(&self, session: GameSessionId) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands.get(&session).is_some_and(|entry| {
                entry.lock().is_ok_and(|state| {
                    state.pending_delivery.is_some_and(|pending| pending.proven_native.is_none())
                        && state.pending_use.as_ref().is_some_and(|pending| {
                        matches!(&pending.receipt, Some(UseReceipt::Consumable(retained))
                            if matches!(retained.receipt, super::super::item_use::ConsumableReceipt::ConditionPotion))
                    })
                })
            })
        })
    }

    pub fn promotion_scroll_use_pending(&self, session: GameSessionId) -> bool {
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

    pub fn recovered_terrain_quest(&self, session: GameSessionId) -> Option<CommandId> {
        let commands = self.0.lock().ok()?;
        commands
            .get(&session)?
            .lock()
            .ok()?
            .recovered_terrain_quests
            .first()
            .copied()
    }

    pub fn queue_terrain_quest(&self, command: CommandRef, controller: TerrainQuestController) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
        {
            state.recovered_terrain_quests.insert(command.command_id());
            if state.terrain_quest_controller.is_none_or(|old| {
                old.fence.connection_generation <= controller.fence.connection_generation
            }) {
                state.terrain_quest_controller = Some(controller);
            }
        }
    }

    pub fn set_terrain_quest_controller(&self, controller: TerrainQuestController) {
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

    pub fn terrain_quest_controller(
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

    pub fn clear_recovered_terrain_quest(&self, command: CommandRef) {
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

    pub fn remember_use_wire(&self, command: CommandRef, wire: &[u8]) -> Option<()> {
        self.bind_use(command, wire, None, None)
    }

    pub fn bind_use_receipt(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: UseReceipt,
    ) -> Option<()> {
        self.bind_use(command, wire, Some(receipt), None)
    }

    /// Bind the original wire and a recovery owner together before an item writer can run.
    pub fn bind_item_move(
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
            None,
            Some(ItemMoveIdentity {
                command_type: view.command_type,
                fence: admitted.item_fence,
            }),
        )
    }

    pub fn bind_use(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: Option<UseReceipt>,
        item_move: Option<ItemMoveIdentity>,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_delivery?;
        if !state.active || pending.command != command.command_id().get() {
            return None;
        }
        // Autowalk dispatches the same reserved command again after reaching the target.
        if let Some(original) = state.pending_use.as_mut() {
            if original.command != command
                || original.wire != wire
                || original.item_move != item_move
            {
                return None;
            }
            // The transport remembers the wire before dispatch. The selected mechanic
            // subsequently installs (and may refine) the durable recovery owner.
            if receipt.is_some()
                && !original
                    .receipt
                    .as_ref()
                    .is_some_and(UseReceipt::owns_targeted_item_use)
            {
                original.receipt = receipt;
            }
            return Some(());
        }
        state.pending_use = Some(PendingUseReceipt {
            command,
            wire: wire.to_vec(),
            receipt: receipt.or_else(|| {
                item_move.map(|_| {
                    UseReceipt::ItemMutation(std::sync::Arc::new(ItemMutationReceipt::Move))
                })
            }),
            awaiting_receipt: false,
            item_move,
        });
        Some(())
    }

    pub fn store_purchase_owner(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
    ) -> Option<super::super::store::PurchaseRecovery> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_use.as_ref()?;
        let Some(UseReceipt::StorePurchase(original, recovery)) = &pending.receipt else {
            return None;
        };
        (*original == fence && recovery.matches(command, fence, command_type, wire))
            .then(|| recovery.clone())
    }

    /// A parked Store command keeps the first receipt owner and its issuance facts.
    pub fn bind_store_purchase(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
        create: impl FnOnce() -> super::super::store::PurchaseRecovery,
    ) -> Option<super::super::store::PurchaseRecovery> {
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

    /// A refused writer checkout leaves the exact shrine attempt unissued.
    pub fn clear_unissued_imbuement(&self, command: CommandRef, binding: [u8; 32]) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
            && !pending.awaiting_receipt
            && matches!(pending.receipt.as_ref(), Some(UseReceipt::Imbuement { binding: retained }) if *retained == binding)
        {
            pending.receipt = None;
        }
    }

    pub fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
            && !pending
                .receipt
                .as_ref()
                .is_some_and(UseReceipt::owns_targeted_item_use)
        {
            pending.receipt = receipt;
        }
    }

    pub fn wait_for_use_receipt(&self, command: CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
        {
            pending.awaiting_receipt = true;
        }
    }

    pub fn awaiting_use_receipt(&self, command: CommandRef) -> bool {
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
                                Some(
                                    UseReceipt::Consumable(_)
                                    | UseReceipt::ConsumeTransform(_)
                                    | UseReceipt::RewardMint
                                    | UseReceipt::ImbuementItem { .. },
                                ) => state
                                    .pending_delivery
                                    .is_some_and(|delivery| delivery.proven_native.is_none()),
                                _ => pending.awaiting_receipt,
                            }
                        })
                    })
                })
        })
    }

    pub fn crystal_use_pending(&self, session: GameSessionId) -> bool {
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

    pub fn targeted_item_use_pending(&self, session: GameSessionId) -> bool {
        let Ok(commands) = self.0.lock() else {
            return true;
        };
        commands.get(&session).is_some_and(|entry| {
            entry.lock().map_or(true, |state| {
                state.pending_use.as_ref().is_some_and(|pending| {
                    pending
                        .receipt
                        .as_ref()
                        .is_some_and(UseReceipt::owns_targeted_item_use)
                })
            })
        })
    }

    pub fn pending_use_receipt(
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
