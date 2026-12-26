//! One outstanding reservation can name its durable receipt owner.
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::promotion_scroll::PromotionScrollReceiptKey;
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
