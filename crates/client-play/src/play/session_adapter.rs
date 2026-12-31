#[path = "session_adapter/own_actor.rs"]
mod own_actor;
use super::*;

impl<S: SessionStream + Send> Stepper for Session<S> {
    fn poison_registered_exchange(&mut self, error: &SessionError) {
        Session::poison_registered_exchange(self, error);
    }
    fn set_logout_gate(&mut self, gate: oteryn_session::LogoutGate) {
        Session::set_legacy_logout_gate(self, gate);
    }
    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(*self.join_snapshot().game_session_id.as_bytes())
    }

    fn own_identity(&self) -> Option<[u8; 16]> {
        self.world_entities()
            .map(|entities| *entities.own_identity())
    }
    fn hotkey_own_actor(&self) -> Option<WorldSpatialEntity> {
        own_actor::get(self)
    }
    fn refusal_detail(&self) -> Option<oteryn_session::refusal_detail::RefusalDetail> {
        self.last_refusal_detail()
    }
    fn equipment_selected(&self) -> bool {
        self.is_selected(12)
    }
    fn item_count_selected(&self) -> bool {
        self.is_selected(61)
    }
    async fn move_item(
        &mut self,
        request: oteryn_client_runtime::inventory::MoveRequest,
    ) -> Result<Option<oteryn_client_runtime::inventory::MoveResponse>, SessionError> {
        oteryn_client_runtime::inventory::send(self, request).await
    }
    fn open_corpse(&self) -> Option<oteryn_session::OpenContainer> {
        self.open_container().cloned()
    }
    fn container_views(&self) -> Option<oteryn_client_runtime::container_tree::ContainerViews> {
        oteryn_client_runtime::container_tree::initial(self)
    }
    async fn container_view(
        &mut self,
        intent: oteryn_client_runtime::container_tree::ContainerViewIntent,
    ) -> Result<Option<oteryn_client_runtime::container_tree::ContainerViewOutcome>, SessionError>
    {
        oteryn_client_runtime::container_tree::send(self, intent).await
    }
    fn world_position(&self) -> Option<oteryn_session::ActorPosition> {
        Some(self.world_spatial().actor_position)
    }

    fn battle_floor(&self) -> Option<i16> {
        Some(self.world_spatial().actor_position.floor)
    }

    fn battle_state(&self) -> Option<oteryn_session::ActorCombatState> {
        Session::combat_state(self).copied()
    }
    async fn depot_open_container(
        &mut self,
        handle: oteryn_session::ItemHandle,
    ) -> Result<Option<oteryn_client_runtime::depot::ContainerViewOutcome>, SessionError> {
        oteryn_client_runtime::depot::open_container(self, handle).await
    }
    async fn depot_cross_town(
        &mut self,
        request: oteryn_session::DepotRequest,
    ) -> Result<Option<oteryn_session::DepotReply>, SessionError> {
        self.depot_request(request).await
    }
    fn depot_items(&self) -> oteryn_client_runtime::depot::Items {
        oteryn_client_runtime::depot::items(self)
    }
    async fn depot(
        &mut self,
        intent: oteryn_session::DepotIntent,
        slot: Option<u32>,
    ) -> Result<Option<oteryn_session::DepotReply>, SessionError> {
        oteryn_client_runtime::depot::send(self, intent, slot).await
    }

    async fn target_walk(
        &mut self,
        position: oteryn_session::ActorPosition,
    ) -> Result<oteryn_client_runtime::target_move::WalkResponse, SessionError> {
        oteryn_client_runtime::target_move::send(self, position).await
    }

    fn inventory(&self) -> Option<oteryn_session::CharacterInventory> {
        oteryn_client_runtime::inventory::initial(self)
    }
    fn actor_vitals(&self) -> Option<oteryn_session::ActorVitals> {
        Session::actor_vitals(self).copied()
    }
    fn player_typing_selected(&self) -> bool {
        self.is_selected(oteryn_session::player_typing::CAPABILITY_PLAYER_TYPING_V1)
    }
    async fn player_typing(
        &mut self,
        command: &oteryn_client_runtime::player_typing::PlayerTypingCommand,
    ) -> Result<oteryn_client_runtime::player_typing::PlayerTypingResponse, SessionError> {
        oteryn_client_runtime::player_typing::send(self, command).await
    }
    fn animus_selected(&self) -> bool {
        self.is_selected(oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_V1)
    }
    async fn animus(
        &mut self,
        payload: &[u8],
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        self.gated_command(
            oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_V1,
            oteryn_session::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_QUERY,
            payload,
        )
        .await
    }
    fn wheel_selected(&self) -> bool {
        self.is_selected(oteryn_session::wheel::CAPABILITY_WHEEL_ALLOCATION_V1)
    }
    async fn wheel(
        &mut self,
        request: &oteryn_client_runtime::wheel_allocation::WheelCommand,
    ) -> Result<oteryn_client_runtime::wheel_allocation::WheelResponse, SessionError> {
        oteryn_client_runtime::wheel_allocation::send(self, request).await
    }
    async fn wheel_with_refresh(
        &mut self,
        request: &oteryn_client_runtime::wheel_allocation::WheelCommand,
        refresh_allowed: impl Fn() -> bool + Send,
    ) -> Result<oteryn_client_runtime::wheel_allocation::WheelResponse, SessionError> {
        oteryn_client_runtime::wheel_allocation::send_with_refresh(self, request, refresh_allowed)
            .await
    }
    fn exiva_selected(&self) -> bool {
        self.is_selected(147)
    }
    async fn exiva(
        &mut self,
        payload: &[u8],
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        self.gated_command(147, 170, payload).await
    }
    fn loyalty_skills_selected(&self) -> bool {
        self.is_selected(oteryn_session::loyalty_skills::CAPABILITY_LOYALTY_SKILLS_V1)
    }
    async fn loyalty_skills(
        &mut self,
        payload: &[u8],
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        self.gated_command(
            oteryn_session::loyalty_skills::CAPABILITY_LOYALTY_SKILLS_V1,
            oteryn_session::loyalty_skills::COMMAND_TYPE_LOYALTY_SKILLS_QUERY,
            payload,
        )
        .await
    }
    fn quest_state(&self) -> oteryn_client_runtime::quest_log::QuestState {
        super::super::feature_0016_quest_log::protocol::initial(self)
    }
    async fn quest_log(
        &mut self,
        payload: &[u8],
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        super::super::feature_0016_quest_log::protocol::send(self, payload).await
    }
    fn step(
        &mut self,
        direction: StepDirection,
    ) -> impl Future<Output = Result<StepOutcome, SessionError>> + Send {
        self.step_retrying(direction)
    }

    fn serve(
        &mut self,
        duration: Duration,
    ) -> impl Future<Output = Result<(), SessionError>> + Send {
        self.service_liveness(duration)
    }

    fn serve_until_woken(
        &mut self,
        duration: Duration,
        wake: impl Future<Output = ()> + Send,
    ) -> impl Future<Output = Result<(), SessionError>> + Send {
        self.service_liveness_until_woken(duration, wake)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        self.take_events()
    }

    async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
        run_combat(self, &mut SpellFeedback::default(), command).await
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(Session::logout(self).await?.result)
    }

    fn entities_changed(&self, held: &[WorldSpatialEntity]) -> Option<Vec<WorldSpatialEntity>> {
        let entities = self.world_entities()?;
        (!entities.others().eq(held.iter())).then(|| entities.others().copied().collect())
    }
    fn visible_appearances(&self) -> Vec<oteryn_session::VisibleAppearance> {
        Session::visible_appearances(self)
    }
    fn task_board_selected(&self) -> bool {
        self.is_selected(oteryn_session::task_board::CAPABILITY_TASK_BOARD_V1)
    }
    async fn task_board(
        &mut self,
        command: &oteryn_client_runtime::task_board::TaskBoardCommand,
    ) -> Result<oteryn_client_runtime::task_board::TaskBoardResponse, SessionError> {
        oteryn_client_runtime::task_board::send(self, command).await
    }
    fn stash_selected(&self) -> bool {
        self.is_selected(oteryn_session::stash::CAPABILITY_STASH_V1)
    }
    async fn stash(
        &mut self,
        command: &oteryn_client_runtime::stash::StashCommand,
    ) -> Result<oteryn_client_runtime::stash::StashResponse, SessionError> {
        oteryn_client_runtime::stash::send(self, command).await
    }
    async fn npc_talk(
        &mut self,
        intent: &oteryn_session::npc_service::NpcTalkIntent,
    ) -> Result<oteryn_session::NpcIntentDisposition, SessionError> {
        oteryn_client_runtime::npc_dialogue::send_talk(self, intent).await
    }
    async fn npc_resources(
        &mut self,
    ) -> Result<Option<oteryn_client_runtime::npc_shop::resources::ResourceBalances>, SessionError>
    {
        oteryn_client_runtime::npc_shop::balances(self).await
    }
    fn npc_inventory(&self) -> Option<oteryn_session::CharacterInventory> {
        self.inventory().cloned()
    }
    async fn npc_trade(
        &mut self,
        intent: &oteryn_session::npc_service::NpcTradeIntent,
    ) -> Result<oteryn_session::NpcIntentDisposition, SessionError> {
        oteryn_client_runtime::npc_shop::trade(self, intent).await
    }
    fn npc_shop_selected(&self) -> bool {
        self.is_selected(oteryn_session::npc_shop::CAPABILITY_NPC_SHOP_V1)
    }
    async fn npc_shop(
        &mut self,
        command: &oteryn_client_runtime::npc_shop::NpcShopCommand,
    ) -> Result<oteryn_client_runtime::npc_shop::NpcShopResponse, SessionError> {
        oteryn_client_runtime::npc_shop::send(self, command).await
    }
    async fn npc_shop_sell_all(
        &mut self,
        command: &oteryn_client_runtime::npc_shop::NpcShopCommand,
        include_equipped: bool,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_client_runtime::npc_shop::NpcShopResponse, SessionError> {
        use oteryn_client_runtime::npc_shop::{shop_command, shop_reply};
        let command = shop_command(command, include_equipped)?;
        shop_reply(self.feature_exchange(&command, None, progress).await?)
    }
    fn boss_rewards_selected(&self) -> bool {
        self.is_selected(oteryn_session::boss_rewards::CAPABILITY_BOSS_REWARDS_V1)
    }
    async fn boss_rewards(
        &mut self,
        command: &oteryn_client_runtime::boss_rewards::BossRewardsCommand,
    ) -> Result<oteryn_client_runtime::boss_rewards::BossRewardsResponse, SessionError> {
        oteryn_client_runtime::boss_rewards::send(self, command).await
    }
    fn prey_selected(&self) -> bool {
        self.is_selected(oteryn_session::prey::CAPABILITY_PREY_V1)
    }
    async fn prey(
        &mut self,
        command: &oteryn_client_runtime::prey::prey::Request,
    ) -> Result<oteryn_client_runtime::prey::PreyResponse, SessionError> {
        oteryn_client_runtime::prey::send(self, command).await
    }
    fn daily_reward_selected(&self) -> bool {
        self.is_selected(
            oteryn_client_runtime::daily_reward::daily_reward::CAPABILITY_DAILY_REWARD_V2,
        )
    }
    async fn daily_reward(
        &mut self,
        command: &oteryn_client_runtime::daily_reward::DailyRewardCommand,
    ) -> Result<oteryn_client_runtime::daily_reward::DailyRewardResponse, SessionError> {
        oteryn_client_runtime::daily_reward::send(self, command).await
    }
    fn imbue_selected(&self) -> bool {
        self.is_selected(oteryn_session::imbuement::CAPABILITY_IMBUE_V1)
    }
    fn player_trade_items(&self) -> oteryn_client_runtime::player_trade::TradeItems {
        super::super::feature_0060_player_trade::protocol::initial_items(self)
    }
    fn player_trade_selected(&self) -> bool {
        self.is_selected(oteryn_session::player_trade::CAPABILITY_PLAYER_TRADE_V1)
    }
    fn player_trade_state(&self) -> Option<oteryn_session::player_trade::State> {
        oteryn_session::Session::player_trade_state(self)
    }
    async fn player_trade(
        &mut self,
        request: &oteryn_client_runtime::player_trade::PlayerTradeCommand,
    ) -> Result<oteryn_client_runtime::player_trade::PlayerTradeResponse, SessionError> {
        oteryn_client_runtime::player_trade::send(self, request).await
    }
    fn vip_selected(&self) -> bool {
        self.is_selected(oteryn_session::vip::CAPABILITY_VIP_V1)
    }
    async fn vip(
        &mut self,
        request: &oteryn_client_runtime::vip::VipCommand,
    ) -> Result<oteryn_client_runtime::vip::VipResponse, SessionError> {
        oteryn_client_runtime::vip::send(self, request).await
    }
    fn guild_selected(&self) -> bool {
        self.is_selected(oteryn_session::guild::CAPABILITY_GUILD_V1)
    }
    async fn guild(
        &mut self,
        command: &oteryn_client_runtime::guild::GuildCommand,
    ) -> Result<oteryn_client_runtime::guild::GuildReply, SessionError> {
        oteryn_client_runtime::guild::send(self, command).await
    }
    fn party_selected(&self) -> bool {
        self.is_selected(oteryn_client_runtime::party::party::CAPABILITY_PARTY_V1)
    }
    fn hireling_selected(&self) -> bool {
        self.is_selected(oteryn_client_runtime::hireling::hireling::CAPABILITY_HIRELING_V1)
    }
    async fn hireling(
        &mut self,
        request: &oteryn_client_runtime::hireling::HirelingCommand,
    ) -> Result<oteryn_client_runtime::hireling::HirelingResponse, SessionError> {
        oteryn_client_runtime::hireling::send(self, request).await
    }
    fn targeting_source_current(&self, source: oteryn_session::ItemHandle) -> bool {
        oteryn_client_runtime::world_interaction::item_current(self, source)
    }
    async fn world_context(
        &mut self,
        command: &oteryn_client_runtime::world_interaction::Command,
        raw_wire: bool,
    ) -> Result<String, SessionError> {
        oteryn_client_runtime::world_interaction::send_framed(self, command, raw_wire).await
    }
    async fn world_context_response(
        &mut self,
        command: &oteryn_client_runtime::world_interaction::Command,
        raw_wire: bool,
    ) -> Result<oteryn_client_runtime::world_interaction::Response, SessionError> {
        oteryn_client_runtime::world_interaction::send_framed_response(self, command, raw_wire)
            .await
    }
    fn feature_selected(&self, capability: u32) -> bool {
        self.is_selected(capability)
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        oteryn_client_runtime::raw_feature::send(self, command).await
    }
    async fn step_exchange(
        &mut self,
        direction: oteryn_session::StepDirection,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::StepOutcome, SessionError> {
        Session::step_exchange(self, direction, progress).await
    }
    async fn move_item_exchange(
        &mut self,
        request: oteryn_session::item_movement::MoveRequest,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<(u64, oteryn_session::item_movement::MoveResponse), SessionError> {
        Session::move_item_exchange(self, request, progress).await
    }
    async fn account_achievements_exchange(
        &mut self,
        page: u32,
        completion: Option<oteryn_session::account_achievements::AchievementCompletion>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<(u64, oteryn_session::account_achievements::Response), SessionError> {
        Session::account_achievements_exchange(self, page, completion, progress).await
    }
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        stamp: Option<
            crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp,
        >,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        self.gated_exchange_if(
            command.capability,
            command.kind,
            &command.payload,
            Some(move || match stamp {
                Some(stamp) => Some(Some(stamp.acquire()?)),
                None => Some(None),
            }),
            progress,
        )
        .await
    }
    fn actor_cooldown_snapshot(&self) -> Option<oteryn_session::ActorCooldownUpdate> {
        Session::actor_cooldown_snapshot(self).cloned()
    }
    fn next_command_id(&self) -> u64 {
        Session::next_command_id(self)
    }
    fn take_delivered_npc_purchases(&mut self) -> Vec<u64> {
        Session::take_delivered_npc_purchases(self)
    }
    fn next_receipt_key(&self) -> Option<oteryn_session::command_receipt::ReceiptKey> {
        self.next_command_receipt_key().ok()
    }
    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        self.gated_snapshot(domain)
            .map(|snapshot| snapshot.payload.clone())
    }
    fn hotkey_equip_items(&self) -> Vec<u32> {
        let mut items = Vec::new();
        if let Some(inventory) = self.inventory() {
            items.extend(
                inventory
                    .entries
                    .iter()
                    .map(|item| item.item_definition_ref.get()),
            );
            items.extend(
                inventory
                    .equipment
                    .iter()
                    .map(|entry| entry.item.item_definition_ref.get()),
            );
        }
        if let Some(views) = Session::container_views(self) {
            for view in &views.views {
                items.extend(
                    view.entries
                        .iter()
                        .map(|item| item.item_definition_ref.get()),
                );
            }
        }
        items
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        self.is_selected(capability)
    }
    async fn server_mechanic(
        &mut self,
        request: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) -> Result<oteryn_client_runtime::server_mechanic::ServerMechanicResponse, SessionError> {
        use oteryn_client_runtime::world_interaction::world_object as wire;
        if request.capability == wire::CAPABILITY_ITEM_USE_V1
            && request.command_type == wire::COMMAND_TYPE_USE_INTENT
            && self.is_selected(wire::CAPABILITY_ITEM_USE_V1)
        {
            return self.world_context_use(&request.payload).await;
        }
        self.gated_command(request.capability, request.command_type, &request.payload)
            .await
    }
    fn receipt_resume_available(&self, kind: oteryn_session::ResumeReceipt) -> bool {
        oteryn_session::Session::receipt_resume_available(self, kind)
    }
    async fn recover_receipt(
        &mut self,
        kind: oteryn_session::ResumeReceipt,
        key: oteryn_session::command_receipt::ReceiptKey,
    ) -> Result<Option<oteryn_session::GatedCommandResult>, SessionError> {
        oteryn_session::Session::recover_receipt(self, kind, key).await
    }
    fn market_selected(&self) -> bool {
        self.is_selected(oteryn_client_runtime::market::market::CAPABILITY_MARKET_V1)
    }
    async fn market(
        &mut self,
        request: &oteryn_client_runtime::market::MarketCommand,
    ) -> Result<oteryn_client_runtime::market::MarketResponse, SessionError> {
        oteryn_client_runtime::market::send(self, request).await
    }
    fn chat_private_state(&self) -> (bool, Option<oteryn_session::ChatChannelList>) {
        (self.is_selected(80), self.private_channel_list().cloned())
    }
    fn guild_chat_state(&self) -> oteryn_session::GuildRoomState {
        self.chat_log()
            .map_or_else(Default::default, |log| log.guild_room().clone())
    }
    fn chat_public_selected(&self) -> bool {
        self.is_selected(259)
    }
    fn chat_state(&self) -> Option<(oteryn_session::ChatRoomSet, Vec<oteryn_session::ChatLine>)> {
        self.chat_log()
            .map(|log| (log.rooms(), log.lines().cloned().collect()))
    }
    fn chat_stamp(&self) -> Option<(u64, usize)> {
        Session::chat_stamp(self)
    }
    fn chat_clear_oldest(&mut self) {
        self.clear_oldest_chat_line();
    }
    fn chat_extras(&self) -> oteryn_client_ui::chat::ChatExtras {
        use oteryn_client_ui::chat::ChatExtras;
        use oteryn_client_ui::chat_channel_participants::{NoticeKind, NoticeLine};
        use oteryn_session::ChannelNoticeKind;
        let Some(log) = self.chat_log() else {
            return ChatExtras::default();
        };
        let extension = log.channel_extension();
        ChatExtras {
            recipients: self.is_selected(493).then(|| {
                log.line_extras()
                    .map(|x| x.recipient_name.clone())
                    .collect()
            }),
            sequences: self
                .is_selected(496)
                .then(|| log.line_extras().map(|x| x.line_sequence).collect()),
            joined: extension
                .filter(|_| self.is_selected(494))
                .map(|x| x.joined.clone()),
            participants: extension.filter(|_| self.is_selected(495)).map(|x| {
                x.participants
                    .iter()
                    .map(|p| (p.channel_id, p.names.clone()))
                    .collect()
            }),
            notices: self.is_selected(495).then(|| {
                log.channel_notices()
                    .map(|n| NoticeLine {
                        serial: n.serial,
                        channel_id: n.notice.channel_id,
                        kind: match n.notice.kind {
                            ChannelNoticeKind::Joined => NoticeKind::Joined,
                            ChannelNoticeKind::Left => NoticeKind::Left,
                            ChannelNoticeKind::Excluded => NoticeKind::Excluded,
                        },
                        name: n.notice.name.clone(),
                    })
                    .collect()
            }),
        }
    }
    async fn chat_exchange(
        &mut self,
        intent: &oteryn_session::ChatIntent,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::ChatOutcome, SessionError> {
        Session::chat_exchange(self, intent, progress).await
    }
    async fn chat_public(
        &mut self,
        intent: &oteryn_session::ChatIntent,
    ) -> Result<oteryn_session::ChatOutcome, SessionError> {
        self.chat(intent).await
    }
    async fn guild_guest_say(
        &mut self,
        guild: [u8; 16],
        text: &str,
    ) -> Result<oteryn_session::ChatOutcome, SessionError> {
        Session::guild_guest_say(self, guild, text).await
    }
}
