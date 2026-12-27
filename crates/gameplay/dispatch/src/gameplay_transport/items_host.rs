//! Gives `oteryn-gameplay-dispatch-items` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use super::quest_callbacks::temporary_portal::CARRIED_PORTALS;
use crate::content::item_ref::ItemDefinitionIndex;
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
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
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
use oteryn_gameplay_dispatch_items::gameplay_transport::atelier::{
    GemBuildAttempt, GemBuildCommand, GemBuildOutcome,
};
use oteryn_gameplay_dispatch_items::gameplay_transport::host::{
    ItemsHost, ItemsOwner, StashAccess,
};
use oteryn_gameplay_dispatch_items::gameplay_transport::inspection::InspectionRetry;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::from_memory::{CarriedUse, Turn};
use oteryn_gameplay_progression::condition_potions::PotionCondition;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, WorldObjectTarget};
use std::any::Any;
use std::sync::Arc;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn items(&self) -> ItemsOwner<'_, 'a, 'f, 's, Self> {
        ItemsOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl ItemsHost for ComposedFreshAdmission<'_, '_, '_> {
    async fn access(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Result<StashAccess<'_>, DurabilityError> {
        super::stash::access(self, actor, command).await
    }

    async fn after_reward(&self, command: UseCommand) {
        super::quest_collections::after_reward(self, command).await;
    }

    async fn after_tool(&self, actor: ExactActorRef, command: UseCommand) -> bool {
        super::quest_terrain_uses::after_tool(self, actor, command).await
    }

    fn callback_content(&self) -> &[Callback] {
        ComposedFreshAdmission::callback_content(self)
    }

    async fn checkpoint_timed_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        ComposedFreshAdmission::checkpoint_timed_equipment(self, actor, session, force).await
    }

    fn collect_probe(&self, command: &UseCommand) -> Option<Arc<CollectProbe>> {
        super::quest_collections::collect_probe(self, command)
    }

    async fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> CombatLockFact {
        ComposedFreshAdmission::combat_lock_fact(self, actor, session).await
    }

    async fn commit_gem_build_at(
        &self,
        session: GameSessionId,
        command: GemBuildCommand<'_>,
        at_temple: bool,
        expected: Option<CurrentCharacterItemFence>,
        refusal: Option<RefusalDetail>,
    ) -> GemBuildAttempt {
        ComposedFreshAdmission::commit_gem_build_at(
            self, session, command, at_temple, expected, refusal,
        )
        .await
    }

    async fn commit_kooldown_attempt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: ItemUseRequest,
        wire: &[u8],
        permit: SpellLanePermit,
    ) -> Result<UseOutcome, ()> {
        ComposedFreshAdmission::commit_kooldown_attempt(self, actor, command, request, wire, permit)
            .await
    }

    async fn committed_equipment_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
        super::equipment_move::committed_equipment_move(self, actor, command).await
    }

    async fn committed_loop_move(
        &self,
        command: UseCommand,
    ) -> ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
        super::loop_move::committed_loop_move(self, command).await
    }

    async fn credit_fishing_try(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        attempt: &FishingTry,
    ) {
        ComposedFreshAdmission::credit_fishing_try(self, actor, session, attempt).await;
    }

    async fn drain_due_corpses(&self) {
        ComposedFreshAdmission::drain_due_corpses(self).await;
    }

    async fn drain_quest_timers(&self, actor: ExactActorRef, session: GameSessionId) {
        ComposedFreshAdmission::drain_quest_timers(self, actor, session).await;
    }

    async fn finish_gem_build(
        &self,
        session: GameSessionId,
        result: GemBuildAttempt,
    ) -> Result<GemBuildOutcome, CharacterProgressionError> {
        ComposedFreshAdmission::finish_gem_build(self, session, result).await
    }

    async fn finish_house_clue(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        result: &ConsumeTransformResult,
    ) -> Result<(), ()> {
        ComposedFreshAdmission::finish_house_clue(self, actor, request, result).await
    }

    async fn finish_novelty_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: ConsumeTransformResult,
    ) -> Result<UseOutcome, ()> {
        ComposedFreshAdmission::finish_novelty_item(self, actor, request, receipt).await
    }

    async fn finish_replayed_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        receipt: RecoverableCollectReceipt,
        park_on_busy: bool,
    ) -> Result<(), DurabilityError> {
        super::quest_collections::finish_replayed_move(self, actor, command, receipt, park_on_busy)
            .await
    }

    async fn flush_stamina_for_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        permit: &SpellLanePermit,
    ) -> bool {
        ComposedFreshAdmission::flush_stamina_for_extension(self, actor, session, permit).await
    }

    async fn home_temple(&self, session: GameSessionId) -> Option<MovementLocalPosition> {
        ComposedFreshAdmission::home_temple(self, session).await
    }

    async fn inspected_trade_item(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
        retry: &mut InspectionRetry,
    ) -> Option<([u8; 16], TypedDefinitionRef, u32)> {
        super::inspection::trade_item_observation(
            self.inspection_trade_item_once(admitted, id, counter, index)
                .await,
            retry,
        )
    }

    async fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        ComposedFreshAdmission::install_admission_suppressions(
            self, runtime, actor, session, effects,
        )
        .await
    }

    fn is_carried_portal(&self, item: &str) -> bool {
        CARRIED_PORTALS.iter().any(|rule| rule.item == item)
    }

    async fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> Option<Arc<LoopGroundOverlay>> {
        super::loop_move::loop_ground(self, base, index).await
    }

    async fn loop_ground_in_lane(
        &self,
        permit: &SpellLanePermit,
        base: &Arc<WorldBase>,
        index: &ItemDefinitionIndex,
    ) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
        super::loop_move::loop_ground_in_lane(self, permit, base, index).await
    }

    async fn move_hotkey_carried(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: TypedDefinitionRef,
        slot: u8,
        upgrade_tier: Option<u8>,
    ) -> EquipmentMoveResult {
        super::equipment_move::move_hotkey_carried(
            self,
            actor,
            command,
            definition,
            slot,
            upgrade_tier,
        )
        .await
    }

    async fn move_hotkey_equipment(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> EquipmentMoveResult {
        super::equipment_move::move_hotkey_equipment(self, actor, command, request).await
    }

    fn open_carried_portal(
        &self,
        item: &str,
        index: &ItemDefinitionIndex,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> UseDisposition {
        CARRIED_PORTALS
            .iter()
            .find(|rule| rule.item == item)
            .map_or(UseDisposition::NothingToUse, |rule| {
                rule.open(&self.quests(), index, session, at)
            })
    }

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        ComposedFreshAdmission::optional_spell_lane_permit(self)
    }

    fn park_enchanting(pending: PendingEnchanting) -> Box<dyn Any + Send> {
        super::item_craft::enchanting::park(pending)
    }

    async fn press_hotkey_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        press: &HotkeyPress,
    ) -> Option<LoopMoveResult> {
        ComposedFreshAdmission::press_hotkey_from_memory(self, actor, command, press).await
    }

    async fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        ComposedFreshAdmission::probe_owner_receipt(self, reference, command_type, payload, fence)
            .await
    }

    fn publish_quest_ground_add(
        &self,
        map: &BundleMap,
        at: TilePos,
        item: Option<&str>,
        subtype: u8,
    ) {
        ComposedFreshAdmission::publish_quest_ground_add(self, map, at, item, subtype);
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    async fn queued_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::queued_spell_lane_permit(self).await
    }

    async fn quick_loot_from_memory(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: &QuickLootInput<'_>,
        wire: (u32, &[u8]),
        view: Option<&SessionItemView>,
    ) -> Option<Vec<u8>> {
        ComposedFreshAdmission::quick_loot_from_memory(self, admitted, command, input, wire, view)
            .await
    }

    async fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        ComposedFreshAdmission::read_admission_effects(self, session).await
    }

    async fn read_current_equipment(&self, session: GameSessionId) -> Option<EquipmentSnapshot> {
        super::equipment_move::read_current_equipment(self, session).await
    }

    async fn read_field_removal_receipt(
        &self,
        fence: CurrentCharacterItemFence,
        command: u64,
        tool: [u8; 16],
        binding: [u8; 32],
    ) -> Option<bool> {
        ComposedFreshAdmission::read_field_removal_receipt(self, fence, command, tool, binding)
            .await
    }

    async fn reconcile_cask_collision(&self) -> CheckoutOutcome<(), MapItemMintError> {
        super::loop_move::reconcile_cask_collision(self).await
    }

    async fn recover_mint_origin(
        &self,
        fence: CurrentCharacterItemFence,
        mint: &MapItemMintRequest,
    ) -> Option<()> {
        super::loop_move::map_pickup::recover_mint_origin(self, fence, mint).await
    }

    async fn recover_quest_session(&self, session: GameSessionId) {
        ComposedFreshAdmission::recover_quest_session(self, session).await;
    }

    async fn refresh_cake_world_map(&self) -> bool {
        ComposedFreshAdmission::refresh_cake_world_map(self).await
    }

    async fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::refresh_pvp_locks_for_use(self, actor, session).await
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    async fn refresh_wheel_vitals(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        ComposedFreshAdmission::refresh_wheel_vitals(self, actor, session).await
    }

    fn refuse_stone(&self, session: GameSessionId) -> UseDisposition {
        ComposedFreshAdmission::refuse_stone(self, session)
    }

    async fn reload_quest_copy(&self, session: GameSessionId) {
        ComposedFreshAdmission::reload_quest_copy(self, session).await;
    }

    async fn removal_permitted(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        super::wheel_allocation::removal_permitted(self, actor, session).await
    }

    async fn repeats_move_from_memory(&self, actor: ExactActorRef, command: UseCommand) -> bool {
        ComposedFreshAdmission::repeats_move_from_memory(self, actor, command).await
    }

    async fn replay_lamp(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        input: HirelingLampInput,
    ) -> Result<Option<UseDisposition>, ()> {
        super::hireling::replay_lamp(self, actor, command, input).await
    }

    async fn reshape_hireling_stash(
        &self,
        actor: Option<ExactActorRef>,
        game_session_id: GameSessionId,
        item_fence: Option<CurrentCharacterItemFence>,
    ) -> bool {
        ComposedFreshAdmission::reshape_hireling_stash(self, actor, game_session_id, item_fence)
            .await
    }

    async fn resolve_pending_lamp(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        super::hireling::resolve_pending_lamp(self, actor, session).await
    }

    async fn rotate_house_base_decoration(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
        reply: RotationReply,
        generic_wire: Option<&[u8]>,
    ) -> Option<UseOutcome> {
        ComposedFreshAdmission::rotate_house_base_decoration(
            self,
            actor,
            command,
            target,
            reply,
            generic_wire,
        )
        .await
    }

    async fn save_before_stored_items(&self, fence: &CurrentCharacterItemFence) -> StoredItems {
        ComposedFreshAdmission::save_before_stored_items(self, fence).await
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        ComposedFreshAdmission::session_account(self, session)
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn spawn_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        key: &str,
        position: MovementLocalPosition,
    ) -> Option<ExactActorRef> {
        super::primal_menace::spawn_creature(self, runtime, key, position)
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }

    async fn timed_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
        server_use: bool,
    ) -> Option<Vec<u8>> {
        ComposedFreshAdmission::timed_command(self, actor, command, payload, target, server_use)
            .await
    }

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    > {
        ComposedFreshAdmission::try_spell_lane_permit(self)
    }

    async fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> Result<UseDisposition, UseDisposition> {
        ComposedFreshAdmission::use_adventurers_stone(self, actor, command, fence, item).await
    }

    async fn use_carried_demand(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        ComposedFreshAdmission::use_carried_demand(self, actor, command, intent, source, target)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn use_carried_quest_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        corpse: Option<[u8; 16]>,
        views: Option<&SessionItemView>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        ComposedFreshAdmission::use_carried_quest_item(
            self,
            actor,
            command,
            intent,
            source,
            corpse,
            views,
            visible_target,
        )
        .await
    }

    fn use_channel_watch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        ComposedFreshAdmission::use_channel_watch(self, runtime, actor, command, fence, intent)
    }

    async fn use_condition_potion(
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
    ) -> Result<UseDisposition, UseDisposition> {
        ComposedFreshAdmission::use_condition_potion(
            self, permit, actor, command, fence, native, inventory, item, equipped, record, potion,
        )
        .await
    }

    async fn use_lamp(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        lamp: [u8; 16],
        input: HirelingLampInput,
    ) -> Option<UseDisposition> {
        super::hireling::use_lamp(self, actor, command, lamp, input).await
    }

    async fn use_quest_tool_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        ComposedFreshAdmission::use_quest_tool_object(
            self,
            actor,
            command,
            intent,
            source,
            item_target,
        )
        .await
    }

    async fn use_shared_callback_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        intent: Option<&oteryn_protocol_oteryn::world_object::UseIntent>,
    ) -> Option<UseOutcome> {
        ComposedFreshAdmission::use_shared_callback_handle(
            self, actor, command, source, target, intent,
        )
        .await
    }

    async fn use_turn(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        arg3: (CurrentCharacterItemFence, CarriedUse),
        arg4: (&ChannelJournal, &Arc<ItemUseInventory>),
        admitted: &mut bool,
    ) -> Turn {
        ComposedFreshAdmission::use_turn(self, actor, command, arg3, arg4, admitted).await
    }

    async fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<EquipmentSnapshot> {
        ComposedFreshAdmission::worn_equipment(self, actor, session).await
    }
}
