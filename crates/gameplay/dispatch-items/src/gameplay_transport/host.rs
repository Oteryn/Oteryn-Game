//! What the item features use from the rest of the transport.

use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::domain::premium::PremiumGate;
use crate::durability::character_equipment::{EquipmentSnapshot, HotkeyPress};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::command_replay::CommandReceipt;
use crate::durability::consume_transform::{ConsumeTransformRequest, ConsumeTransformResult};
use crate::durability::house_hireling::HirelingLampInput;
use crate::durability::item_loop_move::QuickLootInput;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{CurrentCharacterItemFence, InventoryItem};
use crate::durability::item_use::{ItemUseInventory, ItemUseRequest};
use crate::durability::map_item_mint::{MapItemMintError, MapItemMintRequest};
use crate::durability::quest_state::collect_outcome::{CollectProbe, RecoverableCollectReceipt};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutOutcome, CheckoutResult, DurabilityError};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::atelier::{GemBuildAttempt, GemBuildCommand, GemBuildOutcome};
use crate::gameplay_transport::inspection::InspectionRetry;
use crate::gameplay_transport::item_use::from_memory::{CarriedUse, Turn};
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact;
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::FishingTry;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::enchanting::PendingEnchanting;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{
    EquipmentMove, EquipmentMoveResult, LoopMoveResult,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::StoredItems;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{ItemKey, SessionItemView};
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{
    LaneGroundError, LoopGroundOverlay,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::RotationReply;
use oteryn_gameplay_progression::condition_potions::PotionCondition;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, WorldObjectTarget};
use std::any::Any;
use std::future::Future;
use std::sync::Arc;

/// The owners of one admission as the item features use them.
pub struct ItemsOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for ItemsOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The content of the World, whether the locker is in reach, and the open hireling.
pub type StashAccess<'g> = (Option<&'g NativeGameplayState>, bool, Option<[u8; 16]>);

/// What the item features need from the composed admission. The dispatch implements it.
pub trait ItemsHost: ImbuementHost + Sync {
    fn access(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = Result<StashAccess<'_>, DurabilityError>>;

    fn after_reward(&self, command: UseCommand) -> impl Future<Output = ()>;

    fn after_tool(&self, actor: ExactActorRef, command: UseCommand) -> impl Future<Output = bool>;

    fn callback_content(&self) -> &[Callback];

    fn checkpoint_timed_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = bool>;

    fn collect_probe(&self, command: &UseCommand) -> Option<Arc<CollectProbe>>;

    fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = CombatLockFact>;

    fn commit_gem_build_at(
        &self,
        session: GameSessionId,
        command: GemBuildCommand<'_>,
        at_temple: bool,
        expected: Option<CurrentCharacterItemFence>,
        refusal: Option<RefusalDetail>,
    ) -> impl Future<Output = GemBuildAttempt>;

    fn commit_kooldown_attempt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: ItemUseRequest,
        wire: &[u8],
        permit: SpellLanePermit,
    ) -> impl Future<Output = Result<UseOutcome, ()>>;

    fn committed_equipment_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>>;

    fn committed_loop_move(
        &self,
        command: UseCommand,
    ) -> impl Future<Output = ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>>;

    fn credit_fishing_try(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        attempt: &FishingTry,
    ) -> impl Future<Output = ()>;

    fn drain_due_corpses(&self) -> impl Future<Output = ()>;

    fn drain_quest_timers(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = ()>;

    fn finish_gem_build(
        &self,
        session: GameSessionId,
        result: GemBuildAttempt,
    ) -> impl Future<Output = Result<GemBuildOutcome, CharacterProgressionError>>;

    fn finish_house_clue(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        result: &ConsumeTransformResult,
    ) -> impl Future<Output = Result<(), ()>>;

    fn finish_novelty_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: ConsumeTransformResult,
    ) -> impl Future<Output = Result<UseOutcome, ()>>;

    fn finish_replayed_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        receipt: RecoverableCollectReceipt,
        park_on_busy: bool,
    ) -> impl Future<Output = Result<(), DurabilityError>>;

    fn flush_stamina_for_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = bool>;

    fn home_temple(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Option<MovementLocalPosition>>;

    fn inspected_trade_item(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
        retry: &mut InspectionRetry,
    ) -> impl Future<Output = Option<([u8; 16], TypedDefinitionRef, u32)>>;

    fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> impl Future<Output = Option<()>>;

    fn is_carried_portal(&self, item: &str) -> bool;

    fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> impl Future<Output = Option<Arc<LoopGroundOverlay>>>;

    fn loop_ground_in_lane(
        &self,
        permit: &SpellLanePermit,
        base: &Arc<WorldBase>,
        index: &ItemDefinitionIndex,
    ) -> impl Future<Output = Result<Arc<LoopGroundOverlay>, LaneGroundError>>;

    fn move_hotkey_carried(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: TypedDefinitionRef,
        slot: u8,
        upgrade_tier: Option<u8>,
    ) -> impl Future<Output = EquipmentMoveResult>;

    fn move_hotkey_equipment(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> impl Future<Output = EquipmentMoveResult>;

    fn open_carried_portal(
        &self,
        item: &str,
        index: &ItemDefinitionIndex,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> UseDisposition;

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn park_enchanting(pending: PendingEnchanting) -> Box<dyn Any + Send>;

    fn press_hotkey_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        press: &HotkeyPress,
    ) -> impl Future<Output = Option<LoopMoveResult>>;

    fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<Option<CommandReceipt>, DurabilityError>>;

    fn publish_quest_ground_add(
        &self,
        map: &BundleMap,
        at: TilePos,
        item: Option<&str>,
        subtype: u8,
    );

    fn queued_spell_lane(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;

    fn queued_spell_lane_permit(&self) -> impl Future<Output = Option<SpellLanePermit>>;

    fn quick_loot_from_memory(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: &QuickLootInput<'_>,
        wire: (u32, &[u8]),
        view: Option<&SessionItemView>,
    ) -> impl Future<Output = Option<Vec<u8>>>;

    fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<AdmissionEffects>, ()>>;

    fn read_current_equipment(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Option<EquipmentSnapshot>>;

    fn read_field_removal_receipt(
        &self,
        fence: CurrentCharacterItemFence,
        command: u64,
        tool: [u8; 16],
        binding: [u8; 32],
    ) -> impl Future<Output = Option<bool>>;

    fn reconcile_cask_collision(
        &self,
    ) -> impl Future<Output = CheckoutOutcome<(), MapItemMintError>>;

    fn recover_mint_origin(
        &self,
        fence: CurrentCharacterItemFence,
        mint: &MapItemMintRequest,
    ) -> impl Future<Output = Option<()>>;

    fn recover_quest_session(&self, session: GameSessionId) -> impl Future<Output = ()>;

    fn refresh_cake_world_map(&self) -> impl Future<Output = bool>;

    fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;

    fn refresh_wheel_vitals(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn refuse_stone(&self, session: GameSessionId) -> UseDisposition;

    fn reload_quest_copy(&self, session: GameSessionId) -> impl Future<Output = ()>;

    fn removal_permitted(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn repeats_move_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = bool>;

    fn replay_lamp(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        input: HirelingLampInput,
    ) -> impl Future<Output = Result<Option<UseDisposition>, ()>>;

    fn reshape_hireling_stash(
        &self,
        actor: Option<ExactActorRef>,
        game_session_id: GameSessionId,
        item_fence: Option<CurrentCharacterItemFence>,
    ) -> impl Future<Output = bool>;

    fn resolve_pending_lamp(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn rotate_house_base_decoration(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
        reply: RotationReply,
        generic_wire: Option<&[u8]>,
    ) -> impl Future<Output = Option<UseOutcome>>;

    fn save_before_stored_items(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> impl Future<Output = StoredItems>;

    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]>;

    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;

    fn spawn_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        key: &str,
        position: MovementLocalPosition,
    ) -> Option<ExactActorRef>;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn timed_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
        server_use: bool,
    ) -> impl Future<Output = Option<Vec<u8>>>;

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    >;

    fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> impl Future<Output = Result<UseDisposition, UseDisposition>>;

    fn use_carried_demand(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>>;

    #[allow(clippy::too_many_arguments)]
    fn use_carried_quest_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        corpse: Option<[u8; 16]>,
        views: Option<&SessionItemView>,
        visible_target: bool,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>>;

    fn use_channel_watch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()>;

    #[allow(clippy::too_many_arguments)]
    fn use_condition_potion(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        native: &NativeGameplayState,
        inventory: &ItemUseInventory,
        item: &InventoryItem,
        equipped: bool,
        record: &ItemProfileRecord,
        potion: PotionCondition,
    ) -> impl Future<Output = Result<UseDisposition, UseDisposition>>;

    fn use_lamp(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        lamp: [u8; 16],
        input: HirelingLampInput,
    ) -> impl Future<Output = Option<UseDisposition>>;

    fn use_quest_tool_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>>;

    fn use_shared_callback_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        intent: Option<&oteryn_protocol_oteryn::world_object::UseIntent>,
    ) -> impl Future<Output = Option<UseOutcome>>;

    fn use_turn(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        arg3: (CurrentCharacterItemFence, CarriedUse),
        arg4: (&ChannelJournal, &Arc<ItemUseInventory>),
        admitted: &mut bool,
    ) -> impl Future<Output = Turn>;

    fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Option<EquipmentSnapshot>>;
}
