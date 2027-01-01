//! Compatibility exports and the shell's chronological command vocabulary.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub use crate::play::feature_0195_weapon_proficiency::input::ProficiencySubmission;
pub use oteryn_client_runtime::combat::{CombatCommand, CombatReport, run_combat};
use oteryn_client_runtime::world_interaction::{Selection, Target};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarFallback {
    pub slot: usize,
    pub next: usize,
    pub scope: u64,
    /// What the slot held at the press; an edit elsewhere on the bar does not cancel the rest.
    pub action: Option<crate::play::BarAction>,
    pub cursor: Option<(Target, Selection)>,
    pub cursor_place: crate::play::CursorPlace,
    /// The chat tab at the press, which takes a text of the action.
    pub tab: Option<oteryn_client_ui::chat::ChannelTab>,
}

/// An NPC shop intent paired with the mailbox request that authorized it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNpcCommand<T> {
    pub request_id: u64,
    pub intent: T,
}

impl<T> std::ops::Deref for PendingNpcCommand<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.intent
    }
}

/// The reply belongs to the command carrying this token, even if the editor reads it later.
#[derive(Debug, Clone, Default)]
pub struct ChatCompletion(std::sync::Arc<std::sync::OnceLock<bool>>);

impl PartialEq for ChatCompletion {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ChatCompletion {}

impl ChatCompletion {
    #[cfg(bevy_shell)]
    pub fn accepted(&self) -> Option<bool> {
        self.0.get().copied()
    }

    pub fn finish(&self, accepted: bool) {
        let _ = self.0.set(accepted);
    }
}

/// What the shell asks of the session task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayCommand {
    HudStamina(u64),
    SkillsCombat(oteryn_client_runtime::cyclopedia_character::CharacterTab),
    /// A depot request and, for a deposit in Manual Sort Mode, its box slot.
    Depot(oteryn_session::DepotIntent, Option<u32>),
    DepotContainer(oteryn_session::ItemHandle),
    Animus(Vec<u8>),
    /// Capability-16 query encoded by its feature controls.
    QuestLog(Vec<u8>),
    Exiva(Vec<u8>),
    Prey(oteryn_client_runtime::prey::prey::Request),
    LoyaltySkills(Vec<u8>),
    Wheel(oteryn_client_runtime::wheel_allocation::WheelCommand),
    Feature(oteryn_client_runtime::raw_feature::FeatureCommand),
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    ProficiencySubmission(ProficiencySubmission),
    ServerMechanic(oteryn_client_runtime::server_mechanic::ServerMechanicCommand),
    /// A shell FIFO position reserved by the exchange registry.
    RegisteredExchange {
        epoch: u64,
        serial: u64,
    },
    TargetWalk(oteryn_session::ActorPosition),
    ContainerView(oteryn_client_runtime::container_tree::ContainerViewIntent),
    WorldContext(oteryn_client_runtime::world_interaction::Command),
    Combat(CombatCommand),
    /// Try the spell, then consult the remaining bar actions if the server reports cooldown.
    BarCast(CombatCommand, Box<BarFallback>),
    /// Stop only the opponent named by a world click or context-menu action.
    StopAttacking(oteryn_session::EntityRef),
    /// Combat command originating from the battle panel.
    Battle(CombatCommand),
    /// Leave the game (capability 21 `LOGOUT_INTENT`).
    Logout,
    TaskBoard(oteryn_client_runtime::task_board::TaskBoardCommand),
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    StashPrices {
        row: [u8; 16],
        serial: u64,
    },
    NpcTalk(oteryn_session::npc_service::NpcTalkIntent),
    NpcTrade(PendingNpcCommand<oteryn_session::npc_service::NpcTradeIntent>),
    NpcShop(PendingNpcCommand<oteryn_client_runtime::npc_shop::NpcShopCommand>),
    PlayerTyping(oteryn_client_runtime::player_typing::PlayerTypingCommand),
    DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand),
    BossRewards(oteryn_client_runtime::boss_rewards::BossRewardsCommand),
    /// Capability-60 direct player-trade intent.
    PlayerTrade(oteryn_client_runtime::player_trade::PlayerTradeCommand),
    Vip(oteryn_client_runtime::vip::VipCommand),
    Guild(oteryn_client_runtime::guild::GuildCommand),
    Hireling(oteryn_client_runtime::hireling::HirelingCommand),
    Market(oteryn_client_runtime::market::MarketCommand),
    /// Dismiss the oldest retained line at the local Session owner, without a wire command.
    ChatClearOldest,
    ChatPublic(oteryn_session::ChatIntent),
    ChatComposer(oteryn_session::ChatIntent, ChatCompletion),
    /// A line in the chat of a guild this session is a guest of (capability 656).
    ChatGuildGuest {
        guild: [u8; 16],
        text: String,
        completion: Option<ChatCompletion>,
    },
    MovementSpeech(oteryn_session::ChatIntent),
}

impl PlayCommand {
    /// The session will never take this command: a chat editor waiting for it gets its line back.
    pub(crate) fn discard(self) {
        if let Self::ChatComposer(_, completion)
        | Self::ChatGuildGuest {
            completion: Some(completion),
            ..
        } = self
        {
            completion.finish(false);
        }
    }
}
