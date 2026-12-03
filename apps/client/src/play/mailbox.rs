//! Bounded, non-blocking mailbox between the session task and the shell.

use super::{ServerMessageInbox, StepDir};
use crate::combat_input::{CombatCommand, CombatReport, PlayCommand};
use oteryn_platform_client::native_login::PublicClass;
use oteryn_session::{
    ActorPosition, LogoutResult, SessionEvent, StepOutcome, WorldObjectOverlayEntry,
    WorldSpatialEntity,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

mod activity_scope;
mod diagonal;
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

/// Pushed deltas coalesced to latest state, so an undrained shell holds a bounded amount.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pushed {
    /// A committed activity switch invalidates the source view's queued actions.
    pub scope_changed: bool,
    pub scope_session: Option<[u8; 16]>,
    pub activity_scope: Option<oteryn_session::activity_scope::ActivityScopeSnapshot>,
    pub served_channel: Option<Option<oteryn_client_runtime::channel_list::ServedChannel>>,
    pub world_weather: Option<oteryn_session::world_weather::WorldWeather>,
    pub personal_map_marks: Option<oteryn_client_ui::personal_map_marks::PersonalMapMarks>,
    pub world_clock: Option<oteryn_session::world_clock::WorldClock>,
    pub achievements: Vec<oteryn_client_ui::achievement_notices::AchievementEarned>,
    pub sounds: Vec<super::SoundCue>,
    pub visuals: Vec<oteryn_session::PresentationEventKind>,
    pub notices: Box<oteryn_client_ui::tutorial_notices::NoticePanel>,
    /// Latest complete live map window, reduced before publication.
    pub map: Option<Box<oteryn_session::world_map::WorldMapViewSnapshot>>,
    /// Transient domain-16 updates, reduced before publication to the shell.
    pub quests: Vec<oteryn_client_runtime::quest_log::QuestUpdate>,
    /// Transient domain-57 messages retained in order; they are never coalesced to one value.
    pub server_messages: ServerMessageInbox,
    /// The latest own-actor position pushed by domain 1.
    pub own: Option<ActorPosition>,
    /// The current own actor identity, replaced across activity handoffs.
    pub own_identity: Option<[u8; 16]>,
    /// The latest full list of the other visible entities, when it changed.
    pub entities: Option<Vec<WorldSpatialEntity>>,
    pub appearances: Option<Vec<oteryn_session::VisibleAppearance>>,
    /// The latest domain-2 entry per placement, in first-pushed order of placement.
    pub markers: Vec<WorldObjectOverlayEntry>,
    pub markers_reset: bool,
    pub motion_reset: bool,
    pub chat_reset: bool,
    pub chat_lines: Vec<oteryn_session::ChatLine>,
    pub chat_rooms: Option<oteryn_session::ChatRoomSet>,
    pub vip_presence: Option<oteryn_session::VipPresenceBatch>,
    /// N006: the own character took a hit from an attacker while attacking a target.
    pub own_hit_flash: bool,
    /// The latest guild emblem list under capability 509.
    pub guild_emblems: Option<Vec<oteryn_session::guild_emblem::GuildEmblem>>,
}

impl Pushed {
    /// Folds `newer` over `self`: its position and entries win.
    fn absorb(&mut self, newer: Self) {
        if newer.activity_scope.is_some() {
            *self = Self::default();
        }
        if newer.scope_changed {
            self.personal_map_marks = None;
        }
        self.scope_changed |= newer.scope_changed;
        self.scope_session = newer.scope_session.or(self.scope_session);
        self.activity_scope = newer.activity_scope.or(self.activity_scope.take());
        self.motion_reset |= newer.motion_reset;
        super::feature_0023_presentation::protocol::absorb_visuals(
            &mut self.visuals,
            newer.visuals,
        );
        super::feature_0023_presentation::protocol::absorb_sounds(&mut self.sounds, newer.sounds);
        for text in newer.notices.tutorial {
            self.notices
                .apply(oteryn_client_runtime::tutorial_notices::Notice::Tutorial(
                    text,
                ));
        }
        self.notices.save_minutes = newer.notices.save_minutes.or(self.notices.save_minutes);
        self.served_channel = newer.served_channel.or(self.served_channel);
        self.world_clock = newer.world_clock.or(self.world_clock);
        self.world_weather = newer.world_weather.or(self.world_weather);
        self.personal_map_marks = newer.personal_map_marks.or(self.personal_map_marks.take());
        self.map = newer.map.or(self.map.take());
        self.own = newer.own.or(self.own);
        self.own_identity = newer.own_identity.or(self.own_identity);
        self.entities = newer.entities.or(self.entities.take());
        self.appearances = newer.appearances.or(self.appearances.take());
        self.server_messages.append(newer.server_messages);
        self.achievements.extend(newer.achievements);
        if newer.chat_reset {
            self.chat_lines.clear();
            self.chat_reset = true;
        }
        self.chat_lines.extend(newer.chat_lines);
        self.chat_rooms = newer.chat_rooms.or(self.chat_rooms);
        self.vip_presence = newer.vip_presence.or(self.vip_presence.take());
        self.own_hit_flash |= newer.own_hit_flash;
        self.guild_emblems = newer.guild_emblems.or(self.guild_emblems.take());
        if newer.markers_reset {
            self.markers.clear();
            self.markers_reset = true;
        }
        self.quests.extend(newer.quests);
        for entry in newer.markers {
            self.set_marker(entry);
        }
    }
}

/// Most distinct placements held while the shell is not draining; a later new placement is
/// dropped until the next poll, an update of a held one is still kept.
pub(super) const MAX_PUSHED_MARKERS: usize = 1024;

/// Admission inputs shared across activity scopes on this connection.
#[derive(Debug, Default)]
pub(super) struct ConnectionInputs {
    #[cfg(bevy_shell)]
    session_task: Option<tokio::task::AbortHandle>,
    #[cfg(bevy_shell)]
    pub(super) analyser_dismissals:
        Option<std::sync::Weak<dyn AsRef<std::sync::atomic::AtomicU64> + Send + Sync>>,
    pub(super) channel_character: String,
    pub(super) channel_current: Option<[u8; 16]>,
    pub(super) channel_rows: Vec<oteryn_client_ui::channel_switch::ChannelRow>,
    pub(super) coin_shop: Option<Arc<crate::coin_shop::launcher::Launcher>>,
    pub(super) probe_platform: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Mailbox {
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
    pub(super) command_latency: Option<(std::time::Instant, std::time::Duration)>,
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
    pub(super) command_receiver: std::sync::Weak<Mutex<UnboundedReceiver<PlayCommand>>>,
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
    pub(super) containers: oteryn_client_ui::container_tree::ContainerPanel,
    pub(super) world_context: oteryn_client_ui::world_interaction::menu::State,
    pub(super) use_with_pending: bool,
    pub(super) inventory: oteryn_client_ui::inventory::InventoryPanel,
    pub(super) inventory_shutdown: bool,
    pub(super) item_movement: oteryn_client_ui::inventory::movement::Movement,
    pub(super) rune_use_selected: bool,
    pub(super) item_count_selected: bool,
    /// Tibia Global's Manual Sort Mode of this session (capability 510).
    pub(super) container_manual_sort: oteryn_client_ui::container_manual_sort::ManualSort,
    pub(super) equipment_selected: bool,
    pub(super) actor_live_state: oteryn_client_ui::actor_live_state::state::ActorLiveState,
    pub(super) battle: oteryn_client_ui::battle::BattlePanel,
    pub(super) player_status: oteryn_client_ui::player_status::state::PlayerStatusState,
    pub(super) death: super::feature_local_death_respawn::protocol::DeathState,
    pub(super) death_reset_commands: bool,
    pub(super) server_modal: super::feature_0450_server_modal::protocol::SharedModal,
    pub(super) activity_reset_commands: bool,
    pub(super) depot: oteryn_client_ui::depot::DepotPanel,
    pub(super) depot_shutdown: bool,
    pub(super) target_walk: oteryn_client_ui::target_move::WalkState,
    #[cfg(bevy_shell)]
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
    pub(super) store_inbox_refresh_pending: bool,
    pub(super) store_inbox_query_queued: bool,
    pub(super) cyclopedia_character:
        oteryn_client_ui::cyclopedia_character::CyclopediaCharacterPanel,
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
    pub(super) channel_switch_target: Option<[u8; 16]>,
    /// client-channel-probe-v1: the active refresh and its measured pings by Channel.
    pub(super) channel_probe_cancel: Option<oteryn_foundation::CancellationToken>,
    pub(super) channel_probe_refreshed: Option<std::time::Instant>,
    pub(super) channel_probe_pings: Vec<([u8; 16], Option<u32>)>,
    pub(super) weapon_proficiency: oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,

    pub(super) achievements: oteryn_client_ui::account_achievements::AchievementsPanel,
    pub(super) animus: oteryn_client_ui::animus_mastery::AnimusPanel,
    pub(super) wheel: oteryn_client_ui::wheel_allocation::WheelPanel,
    pub(super) wheel_shutdown: bool,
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
    pub(super) quest_pending: bool,
    pub(super) quest_shutdown: bool,
    pub(super) stash: oteryn_client_ui::stash::StashPanel,
    #[cfg(any(test, bevy_shell))]
    /// Handle of the inspected row and its confirmed quote, or None while awaiting the server.
    pub(super) stash_price: Option<([u8; 16], Option<String>)>,
    #[cfg(any(test, bevy_shell))]
    pub(super) stash_price_serial: u64,
    pub(super) guild: oteryn_client_ui::guild::GuildPanel,
    /// Last published connection-local presentation, including appearance-only updates.
    pub(super) appearance_state: Vec<oteryn_session::VisibleAppearance>,
    /// The wire frame of domain-1 positions, and the entity list as the server sent it.
    pub(super) wire: super::wire_frame::WireTracker,
    pub(super) entities_wire: Vec<WorldSpatialEntity>,
    /// Pushes that arrived before `stepped` was stored: older than its outcome.
    before: Pushed,
    stepped: Option<Box<StepOutcome>>,
    pub(super) action_feedback: Option<Option<&'static str>>,
    pub(super) pushed: Pushed,
    /// Combat answers not yet polled; the oldest is dropped past [`MAX_COMBAT_REPORTS`].
    combat: VecDeque<CombatReport>,
    /// The latest refused logout not yet polled.
    logout_requested: Option<std::time::Instant>,
    logout_refused: Option<Option<LogoutResult>>,
    ended: Option<PlayEvent>,
    pub(super) task_board: oteryn_client_ui::task_board::TaskBoardPanel,
    pub(super) dialogue: oteryn_client_ui::npc_dialogue::DialoguePanel,
    #[cfg(test)]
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
    /// A Party join or leave notice (capability 576) owes a successful Party query.
    pub(super) party_notice_refresh: oteryn_client_ui::party_membership_notices::Refresh,
    pub(super) hireling: oteryn_client_ui::hireling::HirelingPanel,
    pub(super) hireling_shutdown: bool,
    pub(super) hireling_management: oteryn_client_ui::hireling_management::Panel,
    /// The banker form waits for the player to click an adjacent summon tile.
    pub(super) hireling_picking: bool,
    /// The shared frontend's reviewed hireling configuration purchase, awaiting its Confirm press.
    pub(super) hireling_review:
        Option<crate::play::feature_0250_hireling_management::input::configuration::Review>,
    pub(super) market: oteryn_client_ui::market::MarketPanel,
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
        self.server_modal.clear();
        *self = Self {
            connection: std::mem::take(&mut self.connection),
            player_typing_shutdown: self.player_typing_shutdown,
            server_modal: std::mem::take(&mut self.server_modal),
            party_notice_refresh: std::mem::take(&mut self.party_notice_refresh),
            ..Default::default()
        };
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
        if let CombatReport::Cast(disposition) = &report {
            self.spell_bar.feedback = oteryn_client_ui::localization::tr(
                oteryn_client_runtime::spell::feedback_text(*disposition),
            )
            .into();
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
            self.ended
                .get_or_insert(PlayEvent::Ended(PublicClass::SessionUnavailable));
        }
    }
}

pub(super) fn lock(mailbox: &SharedMailbox) -> MutexGuard<'_, Mailbox> {
    mailbox.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The task's end of the mailbox.
#[derive(Debug, Clone)]
pub struct Outbox(pub(super) SharedMailbox);

#[path = "mailbox/operations.rs"]
mod operations;
pub use operations::{PlayLink, play_channel};
