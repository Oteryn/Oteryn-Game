//! Bounded, non-blocking mailbox between the session task and the shell.

#[path = "../features/0154-store/receipt.rs"]
pub(crate) mod store_receipt;

use super::{
    ServerMessageInbox, StepDir, feature_0195_weapon_proficiency::protocol::receipt::Character,
};
use crate::combat_input::{CombatCommand, CombatReport, PlayCommand};
use oteryn_platform_client::native_login::PublicClass;
use oteryn_session::{LogoutResult, SessionEvent, StepOutcome, WorldSpatialEntity};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

mod action_queue;
mod activity_scope;
mod diagonal;
mod end_state;
mod events;
pub(super) mod logout;
pub(in crate::play) mod outcome_notices;
mod own_identity;

/// What the session task reports to the shell.
#[derive(Debug)]
pub enum PlayEvent {
    ActionFeedback(Option<&'static str>),
    Stepped(Box<StepOutcome>),
    /// Deltas pushed outside any step, coalesced since the last poll.
    Pushed(Box<Pushed>),
    /// The server's answer to a combat command.
    Combat(CombatReport),
    /// The server refused a logout (`None`: before its logout authority); play goes on.
    LogoutRefused(Option<LogoutResult>),
    /// The server committed the logout and closed the session.
    LoggedOut,
    /// The session ended; return to login with this public class.
    Ended(PublicClass),
}

/// Most distinct placements held while the shell is not draining; a later new placement is
/// dropped until the next poll, an update of a held one is still kept.
pub(super) const MAX_PUSHED_MARKERS: usize = 1024;

/// Admission inputs shared across activity scopes on this connection.
#[derive(Debug, Default)]
pub(super) struct ConnectionInputs {
    terminal: Option<end_state::TerminalLatch>,
    pub(super) notices: outcome_notices::Journal,
    pub(super) store_receipt_required: bool,
    pub(super) store_receipt: Option<store_receipt::Record>,
    pub(super) recovering_hireling_purchase: bool,
    #[cfg(bevy_shell)]
    session_task: Option<tokio::task::AbortHandle>,
    #[cfg(bevy_shell)]
    pub(super) analyser_dismissals:
        Option<std::sync::Weak<dyn AsRef<std::sync::atomic::AtomicU64> + Send + Sync>>,
    // Captured when the admitted play channel is created.
    pub(super) proficiency_character: Option<Character>,
    pub(super) proficiency_receipts_selected: bool,
    pub(super) marks_poll: super::feature_0451_personal_map_marks::protocol::Poll,
    pub(super) imbue_reservation: Option<logout::ExchangeId>,
    pub(super) move_reservation: Option<logout::ExchangeId>,
    pub(super) channel_character: String,
    pub(super) channel_current: Option<[u8; 16]>,
    pub(super) channel_rows: Vec<oteryn_client_ui::channel_switch::ChannelRow>,
    pub(super) coin_shop: Option<Arc<crate::coin_shop::launcher::Launcher>>,
    pub(super) probe_platform: Option<String>,
}

/// A detail request to a peer that does not implement the read-only mission lookup.
#[derive(Debug)]
pub(super) struct LegacyQuestLookup {
    pub(super) index: u32,
    pub(super) restore: Option<oteryn_client_ui::quest_log::QuestLogQuery>,
    pub(super) restore_refusals: u8,
    pub(super) reply_after: Option<u64>,
    pub(super) detail_complete: bool,
}

/// What the session handed over last. A pass that finds the same publishes nothing: the
/// windows read this state under one lock and the session passes here many times a second.
#[derive(Debug, Default)]
pub(super) struct Published {
    /// The tracker window's choice and the tracker domain.
    pub(super) tracker: Option<(bool, Vec<u8>)>,
    pub(super) battle: Option<(
        super::wire_frame::WireFrame,
        Option<i16>,
        Vec<oteryn_session::WorldSpatialEntity>,
    )>,
    /// The stamp of the chat log, the own name and the private channels.
    pub(super) chat: Option<PublishedChat>,
}
pub(super) type PublishedChat = (
    (u64, usize),
    String,
    Option<oteryn_session::ChatChannelList>,
);

#[derive(Debug, Default)]
pub(super) struct Mailbox {
    pub(super) published: Published,
    pub(super) capture_player_hits: crate::screenshots::PlayerHits,
    /// Armed at enable, with eligibility recorded when a status request is sent.
    pub(super) capture_pvp_reports: Option<crate::screenshots::PvpCaptureReports>,
    pub(super) capture_boss_tracker:
        Option<oteryn_client_runtime::cyclopedia_tracker::TrackerSnapshot>,
    pub(super) combat_capture: crate::screenshots::CombatCaptureFacts,
    pub(super) connection: ConnectionInputs,
    #[cfg(bevy_shell)]
    pub(super) screen_loot: super::feature_local_text_messages::view::LootMessage,
    #[cfg(bevy_shell)]
    pub(super) screen_look: Option<super::feature_local_text_messages::view::LookMessage>,
    #[cfg(bevy_shell)]
    pub(super) look_receipt: u64,
    pub(super) boss_capture: super::screenshot::BossCapture,
    pub(super) capture_observations: super::screenshot::CaptureObservations,
    #[cfg(bevy_shell)]
    pub(super) window_notices:
        std::collections::VecDeque<super::feature_local_text_messages::view::WindowNotice>,
    pub(super) shared_frontend: bool,
    pub(super) subarea: super::subarea::State,
    pub(super) command_latency: Option<(std::time::Instant, std::time::Duration)>,
    pub(super) quiet_reads: super::tick::quiet_reads::QuietReads,
    /// The admitted session's byte counters; `None` before admission.
    pub(super) traffic: Option<std::sync::Arc<crate::traffic::Traffic>>,
    pub(super) hud_resource: super::resource_hud::MailboxState,
    pub(super) local_preferences: crate::play::ReferencePreferences,
    pub(super) ui_sounds: Vec<super::UiSound>,
    pub(super) ui_vip_status: std::collections::BTreeMap<u64, oteryn_session::VipPresenceStatus>,
    pub(super) bar_actions: super::feature_local_spell_action_bar::view::BarActionsState,
    /// The communication-lists form: open, and the player name being edited.
    pub(super) chat_lists: (bool, String),
    pub(super) custom_chat_paste: Option<String>,
    pub(super) custom_hotkeys_ended: bool,
    pub(super) tracked_custom_passive: Option<crate::play::PassiveAbility>,
    pub(super) tracked_custom_ability: Option<u32>,
    pub(super) custom_hotkey_feedback: Option<String>,
    pub(super) battle_lists: super::feature_0017_attack::view::BattleListsState,
    pub(super) diagonal_movement_selected: bool,
    pub(super) own_actor_identity: Option<[u8; 16]>,
    pub(super) activity_scope: Option<oteryn_session::activity_scope::ActivityScopeSnapshot>,
    pub(super) scope_session: Option<[u8; 16]>,
    pub(super) scope_reset_modal: bool,
    pub(super) scope_pending: bool,
    pub(super) scope_initialize: bool,
    pub(super) pending_panel_reads:
        std::collections::VecDeque<super::activity_scope::PendingPanelRead>,
    pub(super) cyclopedia_panel_read_id: u64,
    pub(super) support_pending: std::collections::BTreeSet<std::path::PathBuf>,
    pub(super) support_settlements: Vec<crate::support_delivery::Settlement>,
    pub(super) command_receiver: std::sync::Weak<Mutex<UnboundedReceiver<PlayCommand>>>,
    /// The command that ended an idle wait; it goes before those still in the receiver.
    pub(super) early_command: Option<PlayCommand>,
    pub(super) diagonal_selected: bool,
    pub(super) target_move_selected: bool,
    pub(super) movement_turn: Option<StepDir>,
    pub(super) creature_push_selected: bool,
    pub(super) movement_feedback: Option<&'static str>,
    pub(super) analyser: oteryn_client_ui::analyser::Panel,
    pub(super) arena: oteryn_client_ui::arena::ArenaPanel,
    pub(super) cast_chat: oteryn_client_ui::cast_chat::Panel,
    pub(super) cast_control: oteryn_client_ui::cast_control::Panel,
    pub(super) server_info: oteryn_client_ui::server_info::Panel,
    pub(super) quest_info_revision: Option<u64>,
    pub(super) spellbook_details: super::feature_0287_actor_spell_catalog::view::SpellbookState,
    pub(super) spell_catalog: oteryn_client_ui::spell_catalog::Panel,
    pub(super) spell_bar: oteryn_client_ui::spell_action_bar::ActionBarPanel,
    pub(super) served_channel: Option<oteryn_client_runtime::channel_list::ServedChannel>,
    pub(super) discovery: oteryn_client_ui::quick_loot::Discovery,
    pub(super) properties: super::feature_0115_mail::protocol::Panels,
    #[cfg(bevy_shell)]
    pub(super) managed_move: super::feature_0602_managed_container_move::protocol::State,
    #[cfg(bevy_shell)]
    pub(super) item_rotate: super::feature_0693_generic_item_rotate::protocol::State,
    pub(super) containers: oteryn_client_ui::container_tree::ContainerPanel,
    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub(super) multi_training_offered: bool,
    pub(super) world_context: oteryn_client_ui::world_interaction::menu::State,
    pub(super) inventory: oteryn_client_ui::inventory::InventoryPanel,
    pub(super) inventory_shutdown: bool,
    pub(super) action_queue: action_queue::ActionQueue,
    pub(super) item_movement: oteryn_client_ui::inventory::movement::Movement,
    pub(super) rune_use_selected: bool,
    pub(super) item_count_selected: bool,
    /// Tibia Global's Manual Sort Mode of this session (capability 510).
    pub(super) container_manual_sort: oteryn_client_ui::container_manual_sort::ManualSort,
    pub(super) equipment_selected: bool,
    /// While the player walks, follow and shield are read in turn, one in each gap.
    #[cfg_attr(not(bevy_shell), allow(dead_code))]
    pub(super) live_state_shield_turn: bool,
    pub(super) actor_live_state: oteryn_client_ui::actor_live_state::state::ActorLiveState,
    pub(super) battle: oteryn_client_ui::battle::BattlePanel,
    // Preserve the original translation when a target is removed after an attack reply.
    pub(super) attack_caption: Option<(Option<oteryn_session::EntityRef>, &'static str)>,
    pub(super) expired_attack_caption: Option<&'static str>,
    pub(super) player_status: oteryn_client_ui::player_status::state::PlayerStatusState,
    pub(super) death: super::feature_local_death_respawn::protocol::DeathState,
    pub(super) death_reset_commands: bool,
    pub(super) server_modal: super::feature_0450_server_modal::protocol::SharedModal,
    pub(super) activity_reset_commands: bool,
    pub(super) depot: oteryn_client_ui::depot::DepotPanel,
    pub(super) depot_shutdown: bool,
    pub(super) target_walk: oteryn_client_ui::target_move::WalkState,
    /// An action given after them replaced the walks that wait in the view.
    pub(super) held_walks_replaced: bool,
    /// Counts what the player did instead of the step before it; a late repeat of that step
    /// is not sent any more.
    pub(super) steps_replaced: u64,
    /// The session hands over one state in several parts; the view waits for the last one.
    pub(super) publishing: bool,
    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub(super) achievement_banners: std::collections::VecDeque<String>,
    pub(super) achievement_notices: oteryn_client_ui::achievement_notices::AchievementNoticesPanel,
    pub(super) vitals: Option<oteryn_session::ActorVitals>,
    pub(super) notices: oteryn_client_ui::tutorial_notices::NoticePanel,
    pub(super) boss_encounter: oteryn_client_ui::boss_encounter::BossEncounterPanel,
    pub(super) boss_encounter_shutdown: bool,
    pub(super) map: Option<Box<oteryn_session::world_map::WorldMapViewSnapshot>>,
    pub(super) boss_difficulty: oteryn_client_ui::boss_difficulty::BossDifficultyPanel,
    pub(super) browse_field: oteryn_client_ui::browse_field::BrowseFieldPanel,
    pub(super) chat_party_room: oteryn_client_ui::chat_party_room::ChatPartyRoomPanel,
    pub(super) cyclopedia_active:
        Option<super::feature_0199_cyclopedia_character::input::ActiveRequest>,
    pub(super) cyclopedia_request_id: u64,
    pub(super) cyclopedia_openings: super::feature_0199_cyclopedia_character::input::Openings,
    pub(super) store_inbox_request_opening:
        Option<super::feature_0199_cyclopedia_character::input::Opening>,
    pub(super) store_inbox_query_queued: bool,
    #[cfg(bevy_shell)]
    pub(super) store_inbox_list_revision: u64,
    pub(super) cyclopedia_character:
        oteryn_client_ui::cyclopedia_character::CyclopediaCharacterPanel,
    pub(super) cyclopedia_requests:
        VecDeque<super::feature_0199_cyclopedia_character::input::PendingRequest>,
    pub(super) cyclopedia_commands:
        Option<tokio::sync::mpsc::WeakUnboundedSender<crate::combat_input::PlayCommand>>,
    #[cfg(bevy_shell)]
    pub(super) cyclopedia_visible_tab: Option<oteryn_client_ui::cyclopedia_character::FeedbackTab>,
    pub(super) cyclopedia_character_shutdown: bool,
    pub(super) cyclopedia_tracker: oteryn_client_ui::cyclopedia_tracker::CyclopediaTrackerPanel,
    pub(super) world_event: oteryn_client_ui::world_event::WorldEventPanel,
    pub(super) world_event_shutdown: bool,
    pub(super) daily_boost: oteryn_client_ui::daily_boost::DailyBoostPanel,
    pub(super) highscores: oteryn_client_ui::highscores::HighscoresPanel,
    pub(super) highscores_shutdown: bool,
    pub(super) tutorial_vocation: oteryn_client_ui::tutorial_vocation::VocationPanel,
    pub(super) sanctions: oteryn_client_ui::sanction_record::SanctionsPanel,
    pub(super) depot_search: oteryn_client_ui::depot_search::DepotSearchPanel,
    pub(super) hotkey_equip: oteryn_client_ui::hotkey_equip::HotkeyEquipPanel,
    pub(super) potion_durations: oteryn_client_ui::potion_durations::PotionDurationsPanel,
    pub(super) item_forge: oteryn_client_ui::item_forge::ItemForgePanel,
    pub(super) store: oteryn_client_ui::store::StorePanel,
    pub(super) premium_game: crate::premium::game::Panel,
    pub(super) vip_presence: oteryn_client_ui::vip_presence::VipPresencePanel,
    pub(super) vip_membership_revision: Option<u64>,
    pub(super) vip_presence_confirmed_at: Option<tokio::time::Instant>,
    /// chsw (capability 513): VIP login, logout and Channel-change notices naming the Channel,
    /// numbered so each is shown once.
    pub(super) social_channel_selected: bool,
    pub(super) vip_channel_notices: Vec<(u64, String)>,
    pub(super) vip_channel_notice_serial: u64,
    /// chsw (capability 512): the Change Channel window, and the target once the server
    /// released the session for a switch.
    pub(super) channel_switch: oteryn_client_ui::channel_switch::ChannelSwitchPanel,
    /// client-channel-probe-v1: the active refresh and its measured pings by Channel.
    pub(super) channel_probe_cancel: Option<oteryn_foundation::CancellationToken>,
    pub(super) channel_probe_refreshed: Option<std::time::Instant>,
    pub(super) channel_probe_pings: Vec<([u8; 16], Option<u32>)>,
    pub(super) weapon_proficiency: oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,

    pub(super) achievements: oteryn_client_ui::account_achievements::AchievementsPanel,
    pub(super) animus: oteryn_client_ui::animus_mastery::AnimusPanel,
    pub(super) wheel: oteryn_client_ui::wheel_allocation::WheelPanel,
    pub(super) wheel_shutdown: bool,
    /// Whose presets the Wheel shows; none before the admission named the character.
    pub(super) wheel_character: Option<[u8; 16]>,
    pub(super) wheel_preset_writes:
        Option<VecDeque<super::feature_0148_wheel_allocation::view::presets::PresetWrite>>,
    pub(super) exiva: oteryn_client_ui::exiva_settings::ExivaPanel,
    pub(super) mechanics_status: oteryn_client_ui::mechanics_status::MechanicsStatusPanel,
    pub(super) condition_status: oteryn_client_ui::condition_status::ConditionStatusPanel,
    pub(super) rest_status: oteryn_client_ui::rest_status::RestStatusPanel,
    pub(super) battle_instinct_status:
        oteryn_client_ui::battle_instinct_status::BattleInstinctStatusPanel,
    pub(super) skill_progress_last_request: Option<std::time::Instant>,
    pub(super) skill_progress: oteryn_client_ui::skill_progress::SkillProgressPanel,
    pub(super) party_effects: oteryn_client_ui::party_effects::PartyEffectsPanel,
    pub(super) loyalty_skills: oteryn_client_ui::loyalty_skills::LoyaltySkillsPanel,
    pub(super) skills_layout: super::feature_0274_loyalty_skills::view::SkillsLayoutState,
    pub(super) quest: oteryn_client_ui::quest_log::QuestPanel,
    pub(super) quest_last_reply: Option<std::time::Instant>,
    /// The answer before the last one.
    pub(super) quest_reply_before: Option<std::time::Instant>,
    pub(super) quest_pending: bool,
    pub(super) quest_automatic_pending: bool,
    pub(super) quest_legacy_lookup: Option<LegacyQuestLookup>,
    pub(super) quest_shutdown: bool,
    pub(super) stash: oteryn_client_ui::stash::StashPanel,
    pub(super) stash_previous_order: Option<super::feature_0062_stash::protocol::StashOrder>,
    pub(super) stash_receipt_feedback: Option<String>,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) stash_fixture_response: Option<oteryn_client_runtime::stash::StashResponse>,
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    /// Handle of the inspected row and its confirmed quote, or None while awaiting the server.
    pub(super) stash_price: Option<([u8; 16], Option<String>)>,
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub(super) stash_price_serial: u64,
    pub(super) guild: oteryn_client_ui::guild::GuildPanel,
    /// Last published connection-local presentation, including appearance-only updates.
    pub(super) appearance_state: Vec<oteryn_session::VisibleAppearance>,
    /// The wire frame of domain-1 positions, and the entity list as the server sent it.
    pub(super) wire: super::wire_frame::WireTracker,
    pub(super) entities_wire: Vec<WorldSpatialEntity>,
    pub(super) gone_actors: super::feature_0007_chat::view::combat_log::GoneActors,
    /// Pushes that arrived before `stepped` was stored: older than its outcome.
    before: Pushed,
    stepped: Option<Box<StepOutcome>>,
    pub(super) action_feedback: Option<Option<&'static str>>,
    pub(super) pushed: Pushed,
    /// Combat answers not yet polled; the oldest is dropped past [`MAX_COMBAT_REPORTS`].
    combat: VecDeque<CombatReport>,
    exchanges: logout::ExchangeRegistry,
    /// The latest refused logout not yet polled.
    logout_refused: Option<Option<LogoutResult>>,
    pub(super) task_board: oteryn_client_ui::task_board::TaskBoardPanel,
    pub(super) dialogue: oteryn_client_ui::npc_dialogue::DialoguePanel,
    /// The accepted talk command's conversation delta follows its result on the wire.
    pub(super) npc_reply_expected: Option<oteryn_session::EntityRef>,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) dialogue_pointer: Option<(f64, f64)>,
    pub(super) dialogue_shutdown: bool,
    /// Session-local shared NPC presentation dismissal; server reducers do not reopen it.
    pub(super) npc_dialog_dismissed: bool,
    pub(super) npc_shop: oteryn_client_ui::npc_shop::NpcShopPanel,
    pub(super) prey: oteryn_client_ui::prey::PreyPanel,
    pub(super) prey_shutdown: bool,
    pub(super) imbue: oteryn_client_ui::imbue::ImbuePanel,
    pub(super) imbue_shutdown: bool,
    pub(super) player_trade: oteryn_client_ui::player_trade::PlayerTradePanel,
    pub(super) vip: oteryn_client_ui::vip::VipPanel,
    pub(super) party_summons: std::sync::Arc<
        std::collections::BTreeMap<oteryn_session::EntityRef, oteryn_session::EntityRef>,
    >,
    pub(super) party: oteryn_client_ui::party::PartyPanel,
    pub(super) party_initialized: bool,
    /// The last started reader of the open party window; an older one ends.
    pub(super) party_refresh_run: u64,
    pub(super) party_icon_enrichment: bool,
    /// A Party join or leave notice (capability 576) owes a successful Party query.
    pub(super) party_notice_refresh: oteryn_client_ui::party_membership_notices::Refresh,
    pub(super) hireling: oteryn_client_ui::hireling::HirelingPanel,
    pub(super) hireling_shutdown: bool,
    pub(super) hireling_management: oteryn_client_ui::hireling_management::Panel,
    pub(super) hireling_management_refresh_queued: bool,
    pub(super) hireling_management_refresh_pending: bool,
    /// The banker form waits for the player to click an adjacent summon tile.
    pub(super) hireling_picking: bool,
    /// The shared frontend's reviewed hireling configuration purchase, awaiting its Confirm press.
    pub(super) hireling_review:
        Option<crate::play::feature_0250_hireling_management::input::configuration::Review>,
    pub(super) item_names: crate::play::feature_0132_inspection::input::names::ItemNames,
    pub(super) market: oteryn_client_ui::market::MarketPanel,
    pub(super) market_shortcut: oteryn_client_ui::market::details::OpenBook,
    pub(super) market_shutdown: bool,
    pub(super) lens: oteryn_client_ui::lens_help::LensHelp,
    // CL26s1
    pub(super) chat: oteryn_client_ui::chat::ChatPanel,
    pub(super) chat_public: oteryn_client_ui::chat_public_channels::ChatPanel,
    pub(super) chat_private: oteryn_client_ui::chat_private_channel::ChatPanel,
    /// The shared frontend's private-channel window; the native chat embeds these controls.
    pub(super) chat_private_open: bool,
    pub(super) chat_public_shutdown: bool,
    pub(super) motion_selected: bool,
    pub(super) familiar_appearance: super::feature_0579_familiar_appearance::protocol::Exchange,
    pub(super) mount_pending: Option<super::feature_0502_actor_motion::protocol::PendingMount>,
    // CL26s2: player-typing panel state and native-window shutdown.
    pub(super) player_typing: oteryn_client_ui::player_typing::PlayerTypingPanel,
    pub(super) player_typing_shutdown: bool,
    // CL26s3
    pub(super) daily_reward: oteryn_client_ui::daily_reward::DailyRewardPanel,
    pub(super) reward_reset: Option<(u64, std::time::Instant)>,
    pub(super) daily_reward_shutdown: bool,
    // CL26s4
    pub(super) boss_rewards: oteryn_client_ui::boss_rewards::BossRewardsPanel,
    pub(super) boss_rewards_shutdown: bool,
}

const MAX_COMBAT_REPORTS: usize = 8;
pub(super) type SharedMailbox = Arc<Mutex<Mailbox>>;

impl Mailbox {
    pub(super) fn reset_scope_state(&mut self) {
        if !self.owns_exchange_slot(logout::ExchangeSlot::Modal) {
            self.server_modal.clear();
        }
        let mut destination = Self {
            connection: std::mem::take(&mut self.connection),
            player_typing_shutdown: self.player_typing_shutdown,
            support_settlements: std::mem::take(&mut self.support_settlements),
            server_modal: if self.owns_exchange_slot(logout::ExchangeSlot::Modal) {
                Default::default()
            } else {
                std::mem::take(&mut self.server_modal)
            },
            party_notice_refresh: if self.owns_exchange_slot(logout::ExchangeSlot::Party) {
                Default::default()
            } else {
                std::mem::take(&mut self.party_notice_refresh)
            },
            analyser: self.analyser.take_preferences(),
            cyclopedia_requests: std::mem::take(&mut self.cyclopedia_requests),
            cyclopedia_request_id: self.cyclopedia_request_id,
            cyclopedia_panel_read_id: self.cyclopedia_panel_read_id,
            cyclopedia_openings: std::mem::take(&mut self.cyclopedia_openings),
            cyclopedia_commands: self.cyclopedia_commands.take(),
            #[cfg(bevy_shell)]
            cyclopedia_visible_tab: self.cyclopedia_visible_tab,
            store_inbox_query_queued: self.cyclopedia_character.inbox_items.open,
            #[cfg(bevy_shell)]
            store_inbox_list_revision: self.store_inbox_list_revision.wrapping_add(1),
            ..Default::default()
        };
        // Window openings belong to the shell across activity scopes.
        destination.cyclopedia_character.open = self.cyclopedia_character.open;
        destination.cyclopedia_character.inbox_items.open =
            self.cyclopedia_character.inbox_items.open;
        destination.cyclopedia_character.blessings.open = self.cyclopedia_character.blessings.open;
        destination.properties.appearance.open = self.properties.appearance.open;
        destination.properties.raid_schedule.announcements =
            self.properties.raid_schedule.announcements;
        destination.discovery.inspection.catalogue_open = self.discovery.inspection.catalogue_open;
        destination.market.open = self.market.open;
        destination.market.scope = self.market.scope.wrapping_add(1);
        // The shell saves these as the player's choices: a reset would be saved as an edit.
        destination.quest.tracker_open = self.quest.tracker_open;
        destination.quest.tracker.auto_add = self.quest.tracker.auto_add;
        destination.quest.tracker.auto_remove = self.quest.tracker.auto_remove;
        destination.imbue.tracker_hidden = self.imbue.tracker_hidden;
        // The two creature trackers stay open and read their lists again.
        let trackers = &mut destination.cyclopedia_tracker;
        trackers.bestiary_widget_open = self.cyclopedia_tracker.bestiary_widget_open;
        trackers.bosstiary_widget_open = self.cyclopedia_tracker.bosstiary_widget_open;
        trackers.queued = [
            trackers.bestiary_widget_open,
            trackers.bosstiary_widget_open,
        ]
        .map(|open| {
            open.then(|| {
                (
                    oteryn_client_ui::cyclopedia_tracker::Intent::Read,
                    String::new(),
                )
            })
        });
        // The shell opened the console for this admission and will not open it again.
        destination.chat.open = self.chat.open;
        destination.chat.follow_handoff(
            &self.chat,
            self.dialogue.open && self.dialogue.target.is_some(),
        );
        if self.scope_session.is_none() {
            // An entry made for training opened its window before the first scope arrived.
            destination.properties.training.open = self.properties.training.open;
            destination.properties.training.batch_summary =
                std::mem::take(&mut self.properties.training.batch_summary);
        }
        self.carry_exchanges_to(&mut destination);
        *self = destination;
        #[cfg(bevy_shell)]
        self.bind_analyser_dismissals();
    }

    #[cfg(bevy_shell)]
    pub(super) fn bind_analyser_dismissals(&mut self) {
        if let Some(source) = &self.connection.analyser_dismissals {
            self.analyser
                .pending_drop_alerts
                .bind_dismissals(source.clone());
        }
    }

    pub(super) fn reset_server_message_namespace(&mut self) {
        self.analyser.pending_drop_alerts.clear();
        #[cfg(bevy_shell)]
        self.window_notices.clear();
        self.before.server_messages = ServerMessageInbox::default();
        self.pushed.server_messages = ServerMessageInbox::default();
        self.pushed.scope_changed = true;
    }

    pub(super) fn combat_report(&mut self, report: CombatReport) {
        if let Some(feedback) = report.spell_feedback() {
            self.spell_bar.feedback = oteryn_client_ui::localization::tr(feedback).into();
        }
        if self.combat.len() == MAX_COMBAT_REPORTS {
            self.combat.pop_front();
        }
        self.combat.push_back(report);
    }

    /// A slow shell may not silently lose an announcement or grow an unbounded event queue.
    fn check_server_messages(&mut self) {
        if self.before.server_messages.overflowed()
            || self.pushed.server_messages.overflowed()
            || self.before.server_messages.len() + self.pushed.server_messages.len()
                > oteryn_session::MAX_QUEUED_EVENTS
        {
            self.before.server_messages = ServerMessageInbox::default();
            self.pushed.server_messages = ServerMessageInbox::default();
            self.claim_fault(PublicClass::SessionUnavailable, None);
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
thread_local! {
    static BEFORE_LOCK: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `step` before each `lock` of this thread: the moment another thread can get the mailbox.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub(super) fn before_lock(step: Option<Box<dyn FnMut()>>) {
    BEFORE_LOCK.set(step);
}

pub(super) fn lock(mailbox: &SharedMailbox) -> MutexGuard<'_, Mailbox> {
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    if let Some(mut step) = BEFORE_LOCK.take() {
        step();
        BEFORE_LOCK.set(Some(step));
    }
    mailbox.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The task's end of the mailbox.
#[derive(Debug, Clone)]
pub struct Outbox(pub(super) SharedMailbox);

#[path = "mailbox/operations.rs"]
mod operations;
pub use events::Pushed;
pub use operations::{PlayLink, play_channel};
