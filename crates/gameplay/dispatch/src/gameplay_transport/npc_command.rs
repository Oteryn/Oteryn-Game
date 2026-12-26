//! `NPC_TALK_INTENT` (command 7) and domain 7 `NPC_CONVERSATION` (NPC-CMD-1a, NPC-0 §4).
//!
//! The conversation rule is [`super::npc_talk::talk`], shared with the chat path. This module adds
//! what the command needs around it: the NPC is named by its spatial reference (a stale generation
//! or a vanished NPC is `STALE`), the speaker must be within the talk range, each GameSession is
//! limited to `NPC0-RL-04` intents per second, and the reply goes to the speaker alone as a whole
//! domain 7 payload. Domain 8 is a read-only trade window (NPC-CMD-1b-read): a talk intent that asks
//! to `trade` of a conversation with an NPC that has offers opens it for the speaker alone, and it
//! closes with the conversation. A trade intent (command 8, NPC-TRADE-2) names an offer of the
//! window open on the NPC of the session's conversation; [`NpcConversations::trade_in`] resolves it
//! against the server catalogue and the connection commits it as one durable NPC trade
//! (NPC-TRADE-1). Nothing here is durable.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/npcs/conversation-actors.json"),
    a_sweaty_cyclops: Key,
    ambassador_manop: Key,
    captain_tiberius: Key,
    captain_waverider: Key,
    cledwyn: Key,
    enpa_deia_pema: Key,
    gnome_trooper: Key,
    jorge: Key,
    lucius: Key,
    orockle: Key,
    rapanaio_boat: Key,
    rapanaio_isle_of_evil: Key,
    rascalio: Key,
    viola: Key,
    default_backpack: Key,
    viola_item: Key,
);
pub(super) const A_SWEATY_CYCLOPS: &str = PROFILE.a_sweaty_cyclops;
pub(super) const AMBASSADOR_MANOP: &str = PROFILE.ambassador_manop;
pub(super) const CAPTAIN_TIBERIUS: &str = PROFILE.captain_tiberius;
pub(super) const CAPTAIN_WAVERIDER: &str = PROFILE.captain_waverider;
pub(super) const CLEDWYN: &str = PROFILE.cledwyn;
pub(super) const ENPA_DEIA_PEMA: &str = PROFILE.enpa_deia_pema;
pub(super) const GNOME_TROOPER: &str = PROFILE.gnome_trooper;
pub(super) const JORGE: &str = PROFILE.jorge;
pub(super) const LUCIUS: &str = PROFILE.lucius;
pub(super) const OROCKLE: &str = PROFILE.orockle;
pub(super) const RAPANAIO_BOAT: &str = PROFILE.rapanaio_boat;
pub(super) const RAPANAIO_ISLE_OF_EVIL: &str = PROFILE.rapanaio_isle_of_evil;
pub(super) const RASCALIO: &str = PROFILE.rascalio;
pub(super) const VIOLA: &str = PROFILE.viola;
pub(super) const DEFAULT_BACKPACK: &str = PROFILE.default_backpack;
pub(super) const VIOLA_ITEM: &str = PROFILE.viola_item;

use crate::gameplay_transport::npc_command::dialogue::services::TEXT as LINES;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use oteryn_gameplay_entities::rashid_schedule::RASHID_NPC_KEY;
use oteryn_gameplay_npc::npc_talk::asks_to_trade_for;
use oteryn_protocol_oteryn::npc_service::{
    NpcConversation, NpcConversationState, NpcIntentDisposition, NpcTalkIntent, NpcTradeIntent,
    NpcTradeWindow, TALK_RANGE_TILES,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;

use super::bank_npc::{
    BankConfirmation, BankDialogueContext, BankNpcOperation, BankNpcOperationDurability,
};
use super::chat_intent::ChatRuntime;
use super::npc_talk::{TalkNpc, asks_to_trade, talk};
use crate::chat::{ChatPosition, ChatText};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::bank::BankCoinFacts;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};

pub use oteryn_gameplay_npc::npc_command::{NpcContinuity, NpcTalkOutcome, NpcUpdate};

pub(super) fn travel_failure_kind(
    error: &crate::durability::npc_travel::TravelStoreError,
) -> &'static str {
    use crate::durability::npc_travel::TravelStoreError;
    match error {
        TravelStoreError::Storage(error) => super::logout::durability_failure_kind(error),
        TravelStoreError::Fence(error) => progression_read_error(error)
            .map(super::logout::durability_failure_kind)
            .unwrap_or("authority"),
        TravelStoreError::AuthorityRejected => "authority",
        _ => "invalid_state",
    }
}

pub(super) fn npc_read_attempt<T, E>(
    result: Result<T, E>,
    durability: impl FnOnce(&E) -> Option<&crate::durability::DurabilityError>,
) -> Result<Result<T, E>, crate::durability::DurabilityError> {
    use crate::durability::DurabilityError;
    match result.as_ref().err().and_then(durability) {
        Some(DurabilityError::HolderBusy(busy)) => Err(DurabilityError::HolderBusy(*busy)),
        Some(DurabilityError::RootNotReady) => Err(DurabilityError::RootNotReady),
        Some(DurabilityError::RootPassDeadlineExceeded) => {
            Err(DurabilityError::RootPassDeadlineExceeded)
        }
        _ => Ok(result),
    }
}

pub(super) fn progression_read_error(
    error: &crate::durability::character_progression::CharacterProgressionError,
) -> Option<&crate::durability::DurabilityError> {
    match error {
        crate::durability::character_progression::CharacterProgressionError::Unavailable(error) => {
            Some(error)
        }
        _ => None,
    }
}

#[derive(Debug)]
pub(super) enum NpcReadRefusal {
    Stale,
    Unavailable,
    Durability(crate::durability::DurabilityError),
}

impl NpcReadRefusal {
    pub(super) fn reply(
        self,
        intent: &NpcTalkIntent,
        _command: super::connection::UseCommand,
        stage: &'static str,
    ) -> NpcTalkOutcome {
        use crate::durability::DurabilityError;
        if let Self::Durability(ref error) = self {
            super::operator_event(&format!(
                "event=session_durability_failed stage={stage} kind={}",
                super::logout::durability_failure_kind(error)
            ));
        }
        let (disposition, line) = match self {
            Self::Durability(ref error)
                if error.is_holder_unavailable()
                    || matches!(error, DurabilityError::RootPassDeadlineExceeded) =>
            {
                (
                    NpcIntentDisposition::RateLimited,
                    "I cannot check your request right now. Please try again.",
                )
            }
            Self::Stale | Self::Durability(DurabilityError::CommitRejected) => (
                NpcIntentDisposition::Stale,
                "Your request is no longer current. Please ask again.",
            ),
            Self::Unavailable | Self::Durability(_) => (
                NpcIntentDisposition::Rejected,
                "I could not verify your request.",
            ),
        };
        NpcTalkOutcome {
            disposition,
            ..NpcConversations::bank_reply(intent, line.into())
        }
    }
}

/// The holder was refused, so this talk sent nothing. `restore` puts back what the attempt
/// took from the conversation, and the player may say the same word again.
fn busy(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    command: super::connection::UseCommand,
    intent: &NpcTalkIntent,
    error: crate::durability::DurabilityError,
    stage: &'static str,
    restore: impl FnOnce(&mut SessionNpc),
) -> NpcTalkOutcome {
    if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&command.game_session_id)
    {
        restore(state);
    }
    NpcReadRefusal::Durability(error).reply(intent, command, stage)
}

/// The facts a conversation answers from, each as of one snapshot and beside the Channel's shared
/// holder when the root has read connections. They decide nothing: a purchase or a hand-in proves
/// the session, the revision and the backpack again under its own locks.
pub(super) async fn read_npc_quest_fence(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    command: super::connection::UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<crate::durability::character_progression::CurrentCharacterGameplayFence, NpcReadRefusal>
{
    budget
        .retry_command_guard(async || {
            admission
                .observed_quest_fence(command.game_session_id)
                .await
        })
        .await
        .map_err(NpcReadRefusal::Durability)?
        .ok_or(NpcReadRefusal::Stale)
}

pub(super) async fn observe_npc_backpack(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    character: crate::domain::CharacterId,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<Option<crate::durability::item_transfer::CharacterBackpack>, NpcReadRefusal> {
    npc_backpack(budget, async || {
        admission
            .root
            .observe_character_backpack(admission.character, character)
            .await
    })
    .await
}

async fn npc_backpack(
    budget: &super::AdmissionRetryBudget<'_>,
    read: impl AsyncFn() -> Result<
        Option<crate::durability::item_transfer::CharacterBackpack>,
        crate::durability::item_transfer::ItemTransferError,
    >,
) -> Result<Option<crate::durability::item_transfer::CharacterBackpack>, NpcReadRefusal> {
    use crate::durability::{DurabilityError, item_transfer::ItemTransferError};
    budget
        .retry_command_guard(async || {
            // This reader already waits for readiness. Keep that wait within the
            // command window instead of inheriting the longer root recovery window.
            let result = tokio::time::timeout_at(budget.deadline, read())
                .await
                .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
            npc_read_attempt(result, |error| match error {
                ItemTransferError::Unavailable(error) => Some(error),
                _ => None,
            })
        })
        .await
        .map_err(NpcReadRefusal::Durability)?
        .map_err(|error| match error {
            ItemTransferError::AuthorityRejected => NpcReadRefusal::Stale,
            ItemTransferError::Unavailable(error) => NpcReadRefusal::Durability(error),
            _ => NpcReadRefusal::Unavailable,
        })
}

pub(super) async fn read_npc_progression(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    character: crate::domain::CharacterId,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<crate::durability::character_progression::CharacterProgressionState, NpcReadRefusal> {
    budget.retry_command_guard(async || {
        npc_read_attempt(admission.root.read_character_progression(admission.character, character).await,
            progression_read_error)
    }).await.map_err(NpcReadRefusal::Durability)?
        .map_err(|error| match error {
            crate::durability::character_progression::CharacterProgressionError::AuthorityRejected => NpcReadRefusal::Stale,
            crate::durability::character_progression::CharacterProgressionError::Unavailable(error) => NpcReadRefusal::Durability(error),
            _ => NpcReadRefusal::Unavailable,
        })?
        .ok_or(NpcReadRefusal::Unavailable)
}

#[test]
fn npc_confirmation_distinguishes_busy_from_rejected() {
    use crate::durability::DurabilityError;
    let attempt = |error| npc_read_attempt::<(), _>(Err(error), |error| Some(error));
    assert!(matches!(
        attempt(DurabilityError::RootNotReady),
        Err(DurabilityError::RootNotReady)
    ));
    assert!(matches!(
        attempt(DurabilityError::RootPassDeadlineExceeded),
        Err(DurabilityError::RootPassDeadlineExceeded)
    ));
    assert!(matches!(
        attempt(DurabilityError::CommitRejected),
        Ok(Err(DurabilityError::CommitRejected))
    ));
}

/// The instants of the talk intents of the last second of one session.
type RecentIntents = VecDeque<u64>;
mod bank_balance;
mod bank_dialogue;
mod bank_robbery;
#[path = "benevola.rs"]
mod benevola;
mod cake_brutus;
mod carried_demand;
pub(super) mod catalogue;
mod catalogue_track_mutation;
mod classic_quests;
mod coin_exchange;
pub(super) use coin_exchange::resume as resume_coin_exchange;
mod dark_trails;
mod dialogue_snapshot;
mod endgame;
mod fire_feathered;
mod greeting_encounter;
mod grizzly;
mod grizzly_shop;
mod guild_bank;
mod healing;
mod hero_of_bounac;
#[path = "hireling_services.rs"]
pub(super) mod hireling_services;
mod hive_shared;
mod isle_of_evil;
pub(super) mod jimmy;
mod liquid_black;
mod magic_effects;
mod marriage;
mod monk;
mod mordecai_shop;
mod npc_item_exchanges;
mod planegazer_finale;
mod premium_purchase;
mod quest_dialogue;
mod quest_shop;
mod rathleton;
pub(super) mod reward_callbacks;
#[path = "npc_command/vintage.rs"]
mod vintage;
pub use reward_callbacks::validate_quest_reward_offers;
mod reward_facts;
mod seasonal;
pub(super) mod service_context;
mod session_transfer;
mod shared_seasons;
mod stag_beaks;
mod threatened_dreams;
mod viola;
mod world_contributions;
mod wrath_sleeping_dragon;
#[path = "yeo.rs"]
mod yeo;
pub(super) use premium_purchase::resume_npc_talk;

#[derive(Clone, Copy)]
enum TradeWindowSelection {
    Ordinary,
    Mordecai(&'static mordecai_shop::Category),
}

fn shop_opening_reply(npc: &str, line: &str, player_name: &str) -> Option<String> {
    const CATEGORIES: &str = "<GetFormattedShopCategoryNames()>";
    let expanded = if line.contains(CATEGORIES) {
        Some(line.replace(CATEGORIES, &mordecai_shop::formatted_category_names(npc)?))
    } else {
        None
    };
    let line = expanded.as_deref().unwrap_or(line);
    // Source records can retain Lua expressions with no native dialogue binding.
    (!line.contains("<Get"))
        .then(|| oteryn_gameplay_npc::quest_greetings::render_player_name(line, player_name))
}

/// What the server holds of one session's NPC state.
#[derive(Default)]
struct SessionNpc {
    recent: RecentIntents,
    healing_command: Option<u64>,
    /// The NPC and shop selection shown to the session (domain 8).
    window: Option<(EntityRef, TradeWindowSelection)>,
    window_npc_key: String,
    /// The exact bounded offer list shown in this window, including its rank filter.
    window_offers: Vec<crate::content::ProjectV2ServiceOffer>,
    /// Display cache only; the NPC trade writer independently checks quest points.
    grizzly_shop_points: Option<i64>,
    grizzly_shop_items: std::collections::BTreeSet<String>,
    quest_shop_offers: std::collections::BTreeSet<(
        String,
        String,
        crate::content::ProjectV2ServiceOfferDirection,
    )>,
    // D1103: confirmation and retained receipt intent use this existing session owner.
    vocation: Option<super::vocation_choice::NpcVocationConversation>,
    bank: Option<PendingBank>,
    guild_bank: Option<guild_bank::Pending>,
    bank_amount: Option<bank_dialogue::AmountPrompt>,
    robbery: Option<crate::durability::world_event::bank_robbery::RecognizedBag>,
    #[cfg(test)]
    interrupt_robbery_after_commit: Option<u64>,
    exchange: Option<coin_exchange::Pending>,
    benevola: Option<benevola::Pending>,
    yeo: Option<yeo::Pending>,
    #[cfg(test)]
    yeo_last_request: Option<crate::durability::npc_trade::NpcTradeRequest>,
    grizzly: grizzly::Conversation,
    premium: Option<premium_purchase::PendingPurchase>,
    marriage: Option<marriage::Pending>,
    monk: Option<monk::Pending>,
    viola: Option<viola::Pending>,
    seasonal: Option<seasonal::Pending>,
    world_contribution: Option<world_contributions::Pending>,
    carried_demand: Option<carried_demand::Pending>,
    quest_dialogue: quest_dialogue::State,
    catalogue: Option<catalogue::Pending>,
    delayed_end: Option<catalogue::DelayedEnd>,
    endgame: Option<endgame::Pending>,
    classic: Option<classic_quests::Pending>,
    liquid_black: Option<liquid_black::State>,
    threatened_dreams: Option<threatened_dreams::Pending>,
    hireling: Option<hireling_services::State>,
}

pub struct PendingBank {
    pub confirmation: BankConfirmation,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub node_id: [u8; 16],
    pub node_revision: u64,
    pub catalogue_revision: u64,
    pub coins: Option<BankCoinFacts>,
}

/// The NPC conversations of the admitted sessions of one Channel. The lock is never held across
/// an await and is taken after the runtime lock.
#[derive(Default)]
pub struct NpcConversations {
    jimmy_assassins: Mutex<Vec<ExactActorRef>>,
    sessions: Mutex<HashMap<GameSessionId, SessionNpc>>,
    #[cfg(test)]
    fixture_callback_rows:
        std::sync::OnceLock<Vec<oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback>>,
    #[cfg(test)]
    fixture_offer_rows: std::sync::OnceLock<Vec<reward_callbacks::Offer>>,
    #[cfg(test)]
    pub(super) test_rashid_utc_ms: std::sync::atomic::AtomicI64,
}

#[cfg(test)]
use oteryn_gameplay_npc::npc_command::project_offers;
use oteryn_gameplay_npc::npc_command::projected;
pub use oteryn_gameplay_npc::npc_command::{NpcTradeOffer, NpcTradeRefusal};

use oteryn_gameplay_economy::npc_trade::NPC_TRADE_QUANTITY_MAX as MAX_TRADE_QUANTITY;

impl NpcConversations {
    pub(super) fn schedule_now(&self) -> Option<i64> {
        #[cfg(test)]
        {
            let fixed = self
                .test_rashid_utc_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            if fixed != 0 {
                return Some(fixed);
            }
        }
        crate::world_clock::now_utc_ms().and_then(|now| i64::try_from(now).ok())
    }

    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller must retrieve the retained confirmed choice; preserve this authored port until D1173 integration."
    )]
    pub fn dawnport_choice(
        &self,
        session: GameSessionId,
    ) -> Option<super::vocation_choice::ConfirmedNpcVocation> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)?
            .vocation
            .as_ref()?
            .confirmed()
    }
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller retains the exact durable request across unknown commits; D1173 integration is pending."
    )]
    pub fn retain_dawnport_choice(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
        request: super::vocation_choice::RetainedNpcVocation,
    ) -> bool {
        self.sessions
            .lock()
            .ok()
            .and_then(|mut sessions| {
                sessions
                    .get_mut(&session)?
                    .vocation
                    .as_mut()
                    .map(|topic| topic.retain(occurrence, request))
            })
            .unwrap_or(false)
    }
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller clears only the rolled-back retained request; D1173 integration is pending."
    )]
    pub fn rollback_dawnport_request(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(topic) = sessions
                .get_mut(&session)
                .and_then(|state| state.vocation.as_mut())
        {
            topic.rollback_request(occurrence);
        }
    }
    /// Releases the confirmed choice that a refusal before retention leaves behind.
    pub fn cancel_dawnport_choice(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(topic) = sessions
                .get_mut(&session)
                .and_then(|state| state.vocation.as_mut())
        {
            topic.cancel_unretained(occurrence);
        }
    }
    /// An unavailable database refused nothing: the quoted vocation waits for the next `yes`.
    pub fn ask_dawnport_choice_again(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(topic) = sessions
                .get_mut(&session)
                .and_then(|state| state.vocation.as_mut())
        {
            topic.ask_again_unretained(occurrence);
        }
    }
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC caller clears the confirmed topic after actual durable completion; D1173 integration is pending."
    )]
    pub fn complete_dawnport_choice(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
            && state
                .vocation
                .as_ref()
                .and_then(|topic| topic.confirmed())
                .is_some_and(|choice| choice.occurrence == occurrence)
        {
            state.vocation = None;
        }
    }
    pub(super) fn quest_dialogue_pending(&self, session: GameSessionId) -> Option<bool> {
        Some(
            self.sessions
                .lock()
                .ok()?
                .get(&session)
                .is_some_and(|state| state.quest_dialogue.has_pending_value()),
        )
    }

    pub fn cancel_bank(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.bank = None;
            state.guild_bank = None;
            state.bank_amount = None;
            state.exchange = None;
        }
    }

    pub fn take_bank(&self, session: GameSessionId) -> Option<PendingBank> {
        self.sessions.lock().ok()?.get_mut(&session)?.bank.take()
    }

    pub fn prompt_bank(&self, session: GameSessionId, pending: PendingBank) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        sessions.entry(session).or_default().bank = Some(pending);
        true
    }

    pub fn current_bank(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
    ) -> Option<(u64, u64, String)> {
        let context = self.current_npc(chat, runtime, actor, session, intent)?;
        let book = chat.npc_talk()?;
        (book.get(&context.2).is_some_and(|entry| entry.bank())
            || context.2.starts_with("oteryn:npc.hireling-bank:")
            || hireling_services::bank_selected(self, session, &context))
        .then_some(context)
    }

    pub fn bank_reply(intent: &NpcTalkIntent, line: String) -> NpcTalkOutcome {
        Self::reply_with_state(intent, line, NpcConversationState::Open)
    }

    pub(super) fn reply_with_state(
        intent: &NpcTalkIntent,
        line: String,
        state: NpcConversationState,
    ) -> NpcTalkOutcome {
        NpcTalkOutcome {
            unknown: false,
            inventory_changed: false,
            disposition: NpcIntentDisposition::Ok,
            conversation: Some(NpcConversation {
                open: Some((intent.npc_actor, state)),
                lines: vec![line],
            }),
            window: None,
        }
    }

    /// The session is retired: its rate window goes with it. The conversation itself lives in
    /// the chat state of the session, shared with the chat path.
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(&session);
        }
    }

    /// The domain 7 payload when the conversation of `session` differs from `shown`, the NPC the
    /// connection last showed: a conversation the chat path opened, or one a move closed or whose
    /// NPC is gone or out of `NPC0-RL-07` range, which ends here with the NPC's walk-away line
    /// (NPC-0 section 4.1, NPC-BEHAVIOUR-0 section 7). The range check runs on every committed
    /// step, relocation and respawn ([`ChatRuntime::close_out_of_range`]); here it also catches an
    /// NPC that moved or left.
    pub fn follow(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        shown: Option<EntityRef>,
    ) -> Option<NpcUpdate> {
        catalogue::follow_end(self, chat, session);
        chat.close_out_of_range(runtime, session);
        let current = chat.engaged(session).and_then(|npc_ref| {
            if let Some((viewer, named)) = self.sessions.lock().ok().and_then(|sessions| {
                sessions
                    .get(&session)?
                    .hireling
                    .as_ref()
                    .map(|state| (state.viewer, state.npc))
            }) && let Some(npc) = service_context::live_npc(runtime, viewer, session, named)
                && npc.actor == npc_ref
            {
                return Some(named);
            }
            let visible = runtime.visible_players_and_npcs();
            let npc = visible.npcs.iter().find(|npc| npc.actor == npc_ref)?;
            Some(EntityRef {
                identity: npc.actor.placement_identity(),
                generation: npc.generation,
            })
        });
        let farewells = chat.take_walked_away(session);
        let window = self.close_window(session, current.map(|npc| npc.identity));
        NpcUpdate::follow(current, shown, farewells, window)
    }

    /// The closed window to send when the session was shown one for an NPC it no longer talks to.
    pub(super) fn close_window(
        &self,
        session: GameSessionId,
        talking_to: Option<[u8; 16]>,
    ) -> Option<NpcTradeWindow> {
        let mut sessions = self.sessions.lock().ok()?;
        let state = sessions.get_mut(&session)?;
        let (shown, _) = state.window?;
        talking_to
            .is_none_or(|identity| identity != shown.identity)
            .then(|| {
                state.window = None;
                state.window_offers.clear();
                NpcTradeWindow::default()
            })
    }

    fn rate_refusal(
        &self,
        chat: &ChatRuntime,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<NpcTalkOutcome> {
        let disposition = match self.sessions.lock() {
            Ok(mut sessions) => {
                let recent = &mut sessions.entry(session).or_default().recent;
                if oteryn_gameplay_npc::npc_command::admit_talk(recent, now) {
                    return None;
                }
                NpcIntentDisposition::RateLimited
            }
            Err(_) => NpcIntentDisposition::Rejected,
        };
        Some(NpcTalkOutcome {
            window: self.close_window(
                session,
                chat.engaged(session).map(|npc| npc.placement_identity()),
            ),
            ..NpcTalkOutcome::only(disposition)
        })
    }

    /// One talk intent of the admitted `actor`, under the runtime lock the caller holds. `items`
    /// is the pinned Item index of the Channel's generation; without it no window opens.
    #[allow(
        clippy::too_many_arguments,
        reason = "the intent's whole context under one runtime lock"
    )]
    pub fn talk_in(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        now: SemanticTimeMicros,
        items: Option<&ItemDefinitionIndex>,
    ) -> NpcTalkOutcome {
        if let Some(refusal) = self.rate_refusal(chat, session, now) {
            return refusal;
        }
        self.talk_admitted(chat, runtime, actor, session, intent, items, || false)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the shop entitlement is checked while qualifying the focused NPC request"
    )]
    fn talk_admitted(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        items: Option<&ItemDefinitionIndex>,
        rashid_trade_allowed: impl FnOnce() -> bool,
    ) -> NpcTalkOutcome {
        let prior_focus = chat.engaged(session);
        let mut outcome = self.converse(chat, runtime, actor, session, intent);
        let talking_to = chat.engaged(session);
        if prior_focus.is_some()
            && prior_focus != talking_to
            && let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.quest_dialogue.restart_topic();
            state.carried_demand = None;
        }
        let opened = (outcome.disposition == NpcIntentDisposition::Ok
            && talking_to.is_some_and(|npc| npc.placement_identity() == intent.npc_actor.identity))
        .then(|| {
            let npc = service_context::live_npc(runtime, actor, session, intent.npc_actor)?;
            let focused = prior_focus == Some(npc.actor);
            let category = focused
                .then(|| mordecai_shop::Category::for_message(&npc.key, &intent.text))
                .flatten();
            let text = ChatText::parse(&intent.text).ok()?;
            let silver_trade =
                focused && reward_callbacks::cledwyn_silver_trade(&npc.key, text.as_str());
            if category.is_none() && !silver_trade && !asks_to_trade_for(&npc.key, text.as_str()) {
                return None;
            }
            let entry = chat.npc_talk().and_then(|book| book.get(&npc.key));
            if focused
                && !silver_trade
                && entry.is_some_and(|entry| {
                    entry.dialogue_keyword_preempts_trade(&npc.key, text.as_str())
                })
            {
                return None;
            }
            if npc.key == RASHID_NPC_KEY && !rashid_trade_allowed() {
                outcome = Self::bank_reply(intent, LINES.npc_command_rashid.into());
                return self.close_window(session, None);
            }
            let selection = if let Some(category) = category {
                outcome.conversation = Some(NpcConversation {
                    open: Some((intent.npc_actor, NpcConversationState::Open)),
                    lines: vec![category.reply()],
                });
                TradeWindowSelection::Mordecai(category)
            } else {
                TradeWindowSelection::Ordinary
            };
            let window =
                self.open_window(chat, runtime, session, intent.npc_actor, items, selection)?;
            // A donor category callback sends its own reply and opens the window directly.
            if window.open.is_some()
                && matches!(selection, TradeWindowSelection::Ordinary)
                && let Some(entry) = entry
                && !entry.send_trade().is_empty()
                && let Some(name) = chat.speaker_name(session)
            {
                let used_lines = outcome
                    .conversation
                    .as_ref()
                    .map_or(0, |reply| reply.lines.len());
                let remaining =
                    oteryn_protocol_oteryn::npc_service::MAX_REPLY_LINES.saturating_sub(used_lines);
                let mut lines = entry
                    .send_trade()
                    .iter()
                    .filter_map(|line| shop_opening_reply(&npc.key, line, &name))
                    .take(remaining);
                if let Some(first) = lines.next() {
                    let conversation =
                        outcome.conversation.get_or_insert_with(|| NpcConversation {
                            open: Some((intent.npc_actor, NpcConversationState::Open)),
                            lines: Vec::new(),
                        });
                    conversation.lines.push(first);
                    conversation.lines.extend(lines);
                }
            }
            Some(window)
        })
        .flatten();
        outcome.window = match opened {
            Some(window) => Some(window),
            None => self.close_window(session, talking_to.map(|npc| npc.placement_identity())),
        };
        outcome
    }

    /// One trade intent of the admitted `actor`, under the runtime lock the caller holds (NPC-0
    /// §5.1). The named NPC must be the visible one of this generation (else `STALE`), the one the
    /// session's conversation is held with (else `NO_CONVERSATION`) and within the talk range
    /// (else `NOT_IN_RANGE`). The window must be open on it and the quantity within 1..=100 (else
    /// `REJECTED`). The catalogue revision, the offer index, the side and the unit price must be
    /// the server's at that revision: any mismatch is `STALE` and re-projects the window. Charged,
    /// fluid and non-gold offers are outside the trade commit and `REJECTED`.
    pub fn trade_in(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTradeIntent,
        items: Option<&ItemDefinitionIndex>,
    ) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
        self.trade_in_with_maximum(
            chat,
            runtime,
            actor,
            session,
            intent,
            items,
            MAX_TRADE_QUANTITY,
        )
    }

    /// Match metadata to this session's active native hireling window.
    pub(super) fn hireling_quote(&self, session: GameSessionId, npc: EntityRef) -> bool {
        self.sessions.lock().ok().is_some_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|state| state.hireling.as_ref())
                .is_some_and(|hireling| hireling.npc == npc)
        })
    }

    /// Which shown offers a packed purchase caps at one unit: an annual single
    /// purchase. Each shown offer that matches the projected offer at its
    /// position maps to `Some(capped)`; any other shown offer maps to `None`, so one
    /// mismatch leaves the other offers' packed quotes intact. The outer `None` means the
    /// shown window is not the session's window.
    pub(super) fn packed_quote_limits(
        &self,
        session: GameSessionId,
        window: &NpcTradeWindow,
        items: &ItemDefinitionIndex,
    ) -> Option<Vec<Option<bool>>> {
        let sessions = self.sessions.lock().ok()?;
        let state = sessions.get(&session)?;
        let (npc, _) = state.window?;
        if window.open?.0 != npc {
            return None;
        }
        let mut offers = projected(&state.window_offers, items);
        Some(
            window
                .offers
                .iter()
                .map(|shown| {
                    let (offer, source) = offers.next()?;
                    (offer == *shown).then(|| {
                        oteryn_gameplay_economy::npc_trade::annual_single_purchase(
                            &state.window_npc_key,
                            &source.item.key,
                        )
                    })
                })
                .collect(),
        )
    }

    /// The negotiated shop extension uses the same range, catalogue and session owner.
    pub fn trade_in_extended(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTradeIntent,
        items: Option<&ItemDefinitionIndex>,
    ) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
        self.trade_in_with_maximum(
            chat,
            runtime,
            actor,
            session,
            intent,
            items,
            oteryn_gameplay_economy::npc_trade::NPC_TRADE_BULK_QUANTITY_MAX,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the exact current NPC context and negotiated quantity ceiling"
    )]
    fn trade_in_with_maximum(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTradeIntent,
        items: Option<&ItemDefinitionIndex>,
        maximum: u32,
    ) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
        use NpcIntentDisposition as Disposition;
        let Some(speaker) = service_context::speaker_position(runtime, actor, session) else {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::Rejected)));
        };
        let Some(npc) = service_context::live_npc(runtime, actor, session, intent.npc_actor) else {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::Stale)));
        };
        if chat.engaged(session) != Some(npc.actor) {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::NoConversation)));
        }
        if speaker.floor != npc.position.floor
            || speaker.x.abs_diff(npc.position.x) > TALK_RANGE_TILES
            || speaker.y.abs_diff(npc.position.y) > TALK_RANGE_TILES
        {
            return Err(Box::new(NpcTradeRefusal::only(Disposition::NotInRange)));
        }
        let (shown, shown_offers) = self
            .sessions
            .lock()
            .ok()
            .and_then(|sessions| {
                sessions
                    .get(&session)
                    .map(|state| (state.window, state.window_offers.clone()))
            })
            .unwrap_or_default();
        let Some((_, selection)) = shown.filter(|(npc, _)| *npc == intent.npc_actor) else {
            // No window is open on this NPC: there is nothing to re-project.
            return Err(Box::new(NpcTradeRefusal::only(Disposition::Rejected)));
        };
        // NPC-0 §5.1: the client's revision, offer and price are only stale checks; a mismatch
        // is STALE and re-projects the window.
        let stale = || {
            let window = self
                .open_window(chat, runtime, session, intent.npc_actor, items, selection)
                .unwrap_or_default();
            if window.open.is_none()
                && let Ok(mut sessions) = self.sessions.lock()
                && let Some(state) = sessions.get_mut(&session)
            {
                state.window = None;
                state.window_offers.clear();
            }
            NpcTradeRefusal {
                disposition: Disposition::Stale,
                update: NpcUpdate {
                    conversation: None,
                    window: Some(window),
                },
            }
        };
        let rejected = || NpcTradeRefusal::only(Disposition::Rejected);
        let (Some(book), Some(items), Some(npc_key)) =
            (chat.npc_talk(), items, Some(npc.key.as_str()))
        else {
            return Err(Box::new(rejected()));
        };
        if crate::durability::house_hireling::npc_identity(npc_key).is_some() {
            return hireling_services::resolve_trade(
                self, session, npc_key, intent, items, maximum,
            );
        }
        let Some(entry) = book.get(npc_key) else {
            return Err(Box::new(rejected()));
        };
        if !(1..=maximum).contains(&intent.quantity) {
            return Err(Box::new(rejected()));
        }
        if intent.catalogue_revision != book.catalogue_revision() {
            return Err(Box::new(stale()));
        }
        let Some(source) = usize::try_from(intent.offer_index)
            .ok()
            .and_then(|index| shown_offers.get(index))
        else {
            return Err(Box::new(stale()));
        };
        if source.currency.is_some() || !entry.offers().contains(source) {
            return Err(Box::new(rejected()));
        }
        let Some((offer, _)) = projected(std::slice::from_ref(source), items).next() else {
            return Err(Box::new(stale()));
        };
        if offer.side != intent.side || offer.unit_price != intent.expected_unit_price {
            return Err(Box::new(stale()));
        }
        Ok(NpcTradeOffer {
            sub_type: source.sub_type,
            npc_key: npc_key.to_owned(),
            catalogue_revision: intent.catalogue_revision,
            offer_index: intent.offer_index,
            side: offer.side,
            quantity: intent.quantity,
            count: offer.count,
            unit_price: offer.unit_price,
            item_key: source.item.key.clone(),
            item_revision: source.item.revision.clone(),
        })
    }

    /// A talk intent with no pinned Item index, so no window.
    #[cfg(test)]
    fn talk(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        now: SemanticTimeMicros,
    ) -> NpcTalkOutcome {
        self.talk_in(chat, runtime, actor, session, intent, now, None)
    }

    fn converse(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
    ) -> NpcTalkOutcome {
        use NpcIntentDisposition as Disposition;

        let (Some(book), Ok(text)) = (chat.npc_talk(), ChatText::parse(&intent.text)) else {
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let Some(speaker) = service_context::speaker_position(runtime, actor, session) else {
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let Some(npc) = service_context::live_npc(runtime, actor, session, intent.npc_actor) else {
            return NpcTalkOutcome {
                unknown: false,
                inventory_changed: false,
                disposition: Disposition::Stale,
                conversation: end(chat, session, intent),
                window: None,
            };
        };
        let (Ok(speaker_floor), Ok(npc_floor)) = (
            u8::try_from(speaker.floor),
            u8::try_from(npc.position.floor),
        ) else {
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let at = ChatPosition {
            x: speaker.x,
            y: speaker.y,
            floor: speaker_floor,
        };
        let there = ChatPosition {
            x: npc.position.x,
            y: npc.position.y,
            floor: npc_floor,
        };
        if Some(npc.key.as_str()) == Some(super::vocation_choice::DAWNPORT_CHOICE_NPC) {
            if runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return NpcTalkOutcome::only(Disposition::Rejected);
            }
            if at
                .distance(there)
                .is_none_or(|distance| distance > TALK_RANGE_TILES)
            {
                return NpcTalkOutcome {
                    unknown: false,
                    inventory_changed: false,
                    disposition: Disposition::NotInRange,
                    conversation: end(chat, session, intent),
                    window: None,
                };
            }
            // Dialogue-backed Oressa does not need a generated-reply book entry.
            // Rate, exact generation, present actor and range were checked by this owner.
            let Ok(mut sessions) = self.sessions.lock() else {
                return NpcTalkOutcome::only(Disposition::Rejected);
            };
            return super::vocation_choice::dawnport_choice_dialogue(
                &mut sessions.entry(session).or_default().vocation,
                chat,
                actor,
                session,
                intent.npc_actor,
                npc.actor,
                text.as_str(),
            );
        }
        let hireling_bank = super::npc_talk::hireling_bank_entry();
        let Some(entry) = Some(npc.key.as_str()).and_then(|key| {
            book.get(key).or_else(|| {
                (key.starts_with("oteryn:npc.hireling-bank:")
                    || crate::durability::house_hireling::npc_identity(key).is_some())
                .then_some(&hireling_bank)
            })
        }) else {
            // A placed NPC without an admitted talk entry is silent.
            return NpcTalkOutcome::only(Disposition::NoConversation);
        };
        if at
            .distance(there)
            .is_none_or(|distance| distance > TALK_RANGE_TILES)
        {
            return NpcTalkOutcome {
                unknown: false,
                inventory_changed: false,
                disposition: Disposition::NotInRange,
                window: None,
                // The walk-away closes the conversation here, so its line is sent now: the
                // follow tick sees nothing left to close (NPC-0 section 4.1).
                conversation: end(chat, session, intent).map(|mut closed| {
                    let line = oteryn_gameplay_npc::quest_greetings::walkaway(&npc.key)
                        .unwrap_or(entry.walkaway());
                    if !line.is_empty()
                        && let Some(name) = chat.speaker_name(session)
                    {
                        closed.lines.push(
                            oteryn_gameplay_npc::quest_greetings::render_player_name(line, &name),
                        );
                    }
                    closed
                }),
            };
        }
        let npcs = [TalkNpc {
            id: npc.actor,
            position: there,
            entry,
        }];
        let female = chat.female_npc_speaker(session);
        let Some((reply, had, engaged)) = chat.converse(session, |engaged| {
            let prior = *engaged;
            let had = prior.is_some();
            let reply = talk(at, &text, &npcs, engaged, female);
            if reply.is_none() {
                // Only the NPC this command names was offered to the rule, so a command it does not
                // answer must not end a conversation held with another NPC.
                *engaged = prior;
            }
            (reply, had, engaged.is_some())
        }) else {
            // An unknown session, or an NPC already serving `NPC0-RL-05` customers.
            return NpcTalkOutcome::only(Disposition::Rejected);
        };
        let Some(reply) = reply else {
            // Nothing recognised: without a conversation there is nobody to answer.
            return NpcTalkOutcome::only(if had {
                Disposition::Ok
            } else {
                Disposition::NoConversation
            });
        };
        let open = engaged.then_some((intent.npc_actor, NpcConversationState::Open));
        NpcTalkOutcome {
            unknown: false,
            inventory_changed: false,
            disposition: Disposition::Ok,
            conversation: Some(NpcConversation {
                open,
                lines: reply.into_lines().collect(),
            }),
            window: None,
        }
    }
}
#[cfg(test)]
tokio::task_local! {
    pub(super) static BANK_CONFIRMATION_ENQUEUE: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub(super) static BANK_CONFIRMATION_SETTLE: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub(super) static ROBBERY_DIALOGUE_OBSERVED: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub(super) static PREMIUM_PURCHASE_READS: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static PREMIUM_PURCHASE_COMMIT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static VIOLA_CONFIRMATION_FENCE: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static BANK_ENQUEUE_ACK_LOST: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

/// Whether the serve loop reserved this talk and dispatches it for the first time.
fn first_dispatch(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    command: super::connection::UseCommand,
) -> bool {
    crate::foundation::CommandId::new(command.command_id).is_ok_and(|id| {
        admission
            .states
            .command_ingress
            .first_dispatch(CommandRef::new(command.game_session_id, id))
    })
}

/// The level the Channel holds for this live Character. `None` sends the caller to the row.
fn held_level(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<u32> {
    admission
        .states
        .spell_states
        .try_lock()
        .ok()?
        .get(runtime, actor, session)
        .map(|state| state.character_facts().level)
}

/// Command 7 Bank integration: native retained command first, then the current NPC owner's
/// conversation, and finally the native settlement owner.
pub(super) async fn npc_bank_talk(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::connection::UseCommand,
    intent: NpcTalkIntent,
    received_at: SemanticTimeMicros,
) -> NpcTalkOutcome {
    use super::bank_npc::{self, BankNpcError, BankNpcIntent};
    use crate::durability::bank::{BankError, BankNpcSource};
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_npc::bank_npc::BankAmountKind;
    async fn retry_bank_holder<T>(
        retry: &super::AdmissionRetryBudget<'_>,
        mut step: impl AsyncFnMut() -> Result<T, BankError>,
    ) -> Result<T, BankError> {
        loop {
            match crate::durability::with_holder_deadline(retry.deadline, step()).await {
                Err(BankError::Unavailable(error)) if holder_refused(&error) => {
                    if !retry
                        .retries_unavailable(super::AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(BankError::Unavailable(error));
                    }
                }
                result => return result,
            }
        }
    }
    // The receipts below answer a command that ran before. A first dispatch has none.
    let first_dispatch = first_dispatch(admission, command);
    if !first_dispatch
        && let Some(outcome) = marriage::replay(admission, command, Some(&intent)).await
    {
        return outcome;
    }
    if let Some(outcome) = yeo::resume(admission, actor, command, &intent).await {
        return outcome;
    }
    if let Some(outcome) = benevola::resume(admission, actor, command, &intent).await {
        return outcome;
    }
    if let Some(outcome) = npc_item_exchanges::talk(admission, actor, command, &intent).await {
        return outcome;
    }
    if !first_dispatch
        && let Some(outcome) = hireling_services::resume(admission, command, &intent).await
    {
        return outcome;
    }
    if !first_dispatch
        && let Some(outcome) = bank_robbery::replay(admission, actor, command, Some(&intent)).await
    {
        return outcome;
    }
    let session = command.game_session_id;
    let conversations = &admission.states.npc_conversations;
    // Reconciliation has precedence. Fresh talk spends its allowance at receipt time,
    // before any advisory inventory or appearance read.
    if let Some(refusal) = conversations.rate_refusal(&admission.states.chat, session, received_at)
    {
        conversations.cancel_bank(session);
        bank_robbery::clear(admission, session);
        return refusal;
    }
    let amount_prompt = conversations.take_bank_amount(session);
    let yes = intent.text.trim_matches(' ').eq_ignore_ascii_case("yes");
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
    };
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let reply = |text| NpcConversations::bank_reply(&intent, text);
    let reference = CommandId::new(command.command_id)
        .ok()
        .map(|id| CommandRef::new(session, id));
    let mut _trade_permit = if intent.text.to_ascii_lowercase().contains("yes") {
        let Some(permit) = admission.optional_spell_lane_permit().await else {
            // The lane's retained work belongs to an earlier operation. This NPC
            // command has attempted no mutation and has no retained invocation yet.
            return rejected();
        };
        if !admission.states.player_trades.physical_service(session) {
            return rejected();
        }
        Some(permit)
    } else {
        None
    };
    let stag_beaks = match stag_beaks::preview(admission, actor, command, &intent).await {
        Ok(proof) => proof,
        Err(error) => {
            return NpcReadRefusal::Durability(error).reply(&intent, command, "stag_beak_preview");
        }
    };
    let source_discovery = catalogue::discovery(admission, actor, command, &intent).await;
    let source_appearance = catalogue::appearance(admission, actor, command, &intent).await;
    let source_inventory = catalogue::inventory(admission, actor, command, &intent).await;
    let blank_scroll_available =
        quest_shop::blank_scroll_available(admission, actor, command, &intent).await;
    let hive_scent_open = hive_shared::scent_offer_open(admission, actor, command, &intent).await;
    let mut runtime = admission.runtime.lock().await;
    let points = admission
        .states
        .quest_sessions
        .lock()
        .ok()
        .and_then(|sessions| {
            sessions
                .get(&session)
                .and_then(|entry| entry.copy.as_ref())
                .map(|copy| {
                    oteryn_gameplay_quests::quest::grizzly_adams::storage_value(
                        copy.tracks(),
                        oteryn_gameplay_quests::quest::grizzly_adams::POINTS_STORAGE,
                    )
                })
        });
    let native = admission
        .active_generation
        .filter(|active| {
            runtime.content_pin().server_artifact_digest()
                == active.identity().server_artifact_digest()
        })
        .and_then(|active| active.native_gameplay());
    admission
        .states
        .npc_conversations
        .refresh_grizzly_shop_context(session, points, grizzly_shop::admitted_items(native));
    admission
        .states
        .npc_conversations
        .refresh_quest_shop_context(
            session,
            quest_shop::eligible_items(admission, session, native, blank_scroll_available),
        );
    use oteryn_gameplay_quests::quest::reward_callbacks as rewards;
    let parcel_site =
        service_context::npc_in_talk_range(&runtime, actor, session, intent.npc_actor)
            .filter(|npc| {
                npc.key == GNOME_TROOPER
                    && admission.states.chat.engaged(session) != Some(npc.actor)
                    && admission
                        .states
                        .chat
                        .npc_talk()
                        .and_then(|book| book.get(&npc.key))
                        .is_some_and(|entry| entry.matches_greeting(&intent.text))
            })
            .and_then(|npc| {
                rewards::parcel_outpost(npc.position.x, npc.position.y, npc.position.floor)
            });
    if let Some(site) = parcel_site {
        let eligible = admission
            .states
            .quest_sessions
            .lock()
            .ok()
            .is_some_and(|sessions| {
                sessions
                    .get(&session)
                    .and_then(|s| s.copy.as_ref())
                    .is_some_and(|copy| rewards::accepts_parcel(site, copy.tracks()))
            });
        if !eligible {
            return rejected();
        }
    }
    let mut ordinary = conversations.talk_admitted(
        &admission.states.chat,
        &runtime,
        actor,
        session,
        &intent,
        super::item_ref_admission::pinned_index(&runtime, admission.active_generation),
        || {
            let Ok(Some(rule)) = crate::content::npc_catalogue::quest_access::rule(RASHID_NPC_KEY)
            else {
                return false;
            };
            admission
                .states
                .quest_sessions
                .lock()
                .ok()
                .is_some_and(|sessions| {
                    sessions
                        .get(&session)
                        .and_then(|state| state.copy.as_ref())
                        .is_some_and(|copy| {
                            copy.tracks()
                                .get(&rule.track)
                                .is_some_and(|value| (rule.minimum..=rule.maximum).contains(value))
                                && copy
                                    .states()
                                    .get(&rule.quest)
                                    .is_some_and(|state| state.completed)
                        })
                })
        },
    );
    if ordinary.disposition != NpcIntentDisposition::Ok {
        admission.states.npc_conversations.cancel_bank(session);
        return ordinary;
    }
    if oteryn_gameplay_npc::greeting::words(&intent.text)
        .iter()
        .any(|word| matches!(word.as_str(), "hi" | "hello" | "hail"))
        && let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.quest_dialogue.restart_topic();
    }
    if parcel_site.is_some()
        && let Some(conversation) = &mut ordinary.conversation
        && conversation.open == Some((intent.npc_actor, NpcConversationState::Open))
    {
        conversation.lines = vec![rewards::PARCEL_GREETING.into()];
        return ordinary;
    }
    if let Some(context) = conversations
        .current_npc(&admission.states.chat, &runtime, actor, session, &intent)
        .filter(|context| bank_robbery::interested(&context.2))
    {
        drop(runtime);
        let robbery = bank_robbery::talk(
            admission,
            command,
            &intent,
            context.clone(),
            _trade_permit.as_ref(),
            native,
        )
        .await;
        #[cfg(test)]
        if robbery.is_some()
            && let Ok((observed, displaced)) = ROBBERY_DIALOGUE_OBSERVED.try_with(Clone::clone)
        {
            observed.notify_one();
            displaced.notified().await;
        }
        runtime = admission.runtime.lock().await;
        // The robbery lookup ran without the runtime lock. Qualify the reply
        // again before publishing its Open state.
        if conversations.current_npc(&admission.states.chat, &runtime, actor, session, &intent)
            != Some(context)
        {
            bank_robbery::clear(admission, session);
            if let Some(mut outcome) = robbery
                && (outcome.unknown || outcome.inventory_changed)
            {
                if let Some(conversation) = outcome.conversation.as_mut() {
                    conversation.open = None;
                }
                return outcome;
            }
            return rejected();
        }
        if let Some(outcome) = robbery {
            return outcome;
        }
    } else {
        bank_robbery::clear(admission, session);
    }
    // A live route quote owns its answer before any quest adapter runs.
    // The paid owner repeats this exact scope and expiry check.
    if admission
        .states
        .npc_conversations
        .current_npc(&admission.states.chat, &runtime, actor, session, &intent)
        .is_some_and(|context| {
            admission.has_pending_paid_confirmation(command, &intent, &context, received_at)
                || reward_callbacks::cledwyn_silver_trade(&context.2, &intent.text)
                || admission.has_pending_paid_decline(command, &intent, &context, received_at)
        })
    {
        return ordinary;
    }
    if let Some(step) = marriage::prepare(admission, actor, command, &intent, &runtime) {
        if matches!(step, marriage::Step::Ordinary) {
            return ordinary;
        }
        drop(runtime);
        drop(_trade_permit.take());
        return marriage::apply(admission, actor, command, intent, step).await;
    }
    if let Some(context) = admission
        .states
        .npc_conversations
        .current_npc(&admission.states.chat, &runtime, actor, session, &intent)
        .filter(|context| crate::durability::house_hireling::npc_identity(&context.2).is_some())
    {
        drop(runtime);
        drop(_trade_permit.take());
        if let Some(outcome) =
            hireling_services::talk(admission, actor, command, &intent, context).await
        {
            return outcome;
        }
        if yes {
            let Some(permit) = admission.optional_spell_lane_permit().await else {
                // As above: a busy lane has attempted nothing for this command.
                return rejected();
            };
            _trade_permit = Some(permit);
        }
        runtime = admission.runtime.lock().await;
    }
    if let Some(outcome) = healing::apply(admission, &mut runtime, actor, command, &intent) {
        return outcome;
    }
    if let Some(order) = vintage::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit.take());
        return vintage::apply(admission, actor, command, intent, order).await;
    }
    if let Some(step) = yeo::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit.take());
        return yeo::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = benevola::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit.take());
        return benevola::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = coin_exchange::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        return coin_exchange::apply(
            admission,
            actor,
            command,
            intent,
            step,
            _trade_permit.as_ref(),
        )
        .await;
    }
    // Eligible reward callbacks own their exact keyword before dedicated NPC
    // dialogue; ineligible stages remain with that dialogue's native owner.
    let context =
        conversations.current_npc(&admission.states.chat, &runtime, actor, session, &intent);
    if let Some((_, _, npc)) = &context
        && npc == A_SWEATY_CYCLOPS
        && reward_callbacks::Offer::cyclops_service_message(&intent.text)
        && admission
            .states
            .chat
            .npc_talk()
            .and_then(|book| book.get(npc))
            .is_some_and(|entry| {
                entry.matches_greeting(&intent.text)
                    || entry.dialogue_keyword_preempts_trade(npc, &intent.text)
            })
    {
        return ordinary;
    }
    let needs_inventory =
        reward_callbacks::needs_facts(admission, actor, command, &intent, &runtime);
    if context
        .as_ref()
        .is_some_and(|context| context.2 == jimmy::npc())
        && admission
            .states
            .chat
            .npc_talk()
            .and_then(|book| book.get(jimmy::npc()))
            .is_some_and(|entry| entry.matches_greeting(&intent.text))
    {
        drop(runtime);
        let states;
        (runtime, states) = super::lock_runtime_and_spell_states(
            &admission.runtime,
            &admission.states.spell_states,
        )
        .await;
        if states.is_dead(actor)
            || conversations.current_npc(&admission.states.chat, &runtime, actor, session, &intent)
                != context
        {
            return NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
        }
        if let Some(remaining) = admission
            .states
            .quest_sessions
            .lock()
            .ok()
            .and_then(|sessions| jimmy::remaining(sessions.get(&session)?.copy.as_ref()?.tracks()))
        {
            return match jimmy::greet(admission, &mut runtime, remaining) {
                Ok(line) => NpcConversations::bank_reply(&intent, line.into()),
                Err(disposition) => NpcTalkOutcome::only(disposition),
            };
        }
    }
    let alternate_opening = context
        .as_ref()
        .zip(admission.quest_catalogue.as_deref())
        .and_then(|(context, catalogue)| {
            reward_callbacks::alternate_opening(
                catalogue,
                &context.2,
                &intent.text.trim().to_ascii_lowercase(),
            )
        });
    let needs_clock = context.as_ref().is_some_and(|context| {
        reward_callbacks::needs_quest_clock(admission, command, &context.2, &intent.text)
    });
    let needs_quest_quote = context.as_ref().is_some_and(|context| {
        premium_purchase::quest_callback(admission, &context.2, &intent.text).is_some()
    });
    let needs_read = needs_inventory || alternate_opening.is_some() || needs_clock;
    let held_level = needs_quest_quote
        .then(|| held_level(admission, &runtime, actor, session))
        .flatten();
    // The held level needs no pass, so a quote alone keeps the owner it already proved.
    let needs_read = needs_read || (needs_quest_quote && held_level.is_none());
    let (inventory, skip_opening, quest_now, quest_level) = if needs_read {
        drop(runtime);
        let quest_now = if needs_clock {
            match super::AdmissionRetryBudget::for_command(admission.root)
                .retry_command_guard(async || admission.root.read_quest_clock().await)
                .await
            {
                Ok(now) => Some(now),
                Err(error) => {
                    return NpcReadRefusal::Durability(error).reply(
                        &intent,
                        command,
                        "quest_clock",
                    );
                }
            }
        } else {
            None
        };
        let inventory = if needs_inventory {
            match reward_facts::read(admission, command).await {
                Ok(facts) => Some(facts),
                Err(error) => return error.reply(&intent, command, "npc_reward_facts"),
            }
        } else {
            None
        };
        let quest_level = if held_level.is_none() && needs_quest_quote {
            let Some(fence) = command.item_fence else {
                return rejected();
            };
            admission
                .root
                .read_character_progression(admission.character, fence.character_id)
                .await
                .ok()
                .flatten()
                .map(|state| state.level)
        } else {
            held_level
        };
        // The Premium shortcuts and Crystal's confirmation sequences share
        // their opening keywords. The chosen callback still proves its gate in the writer.
        let skip_opening = if alternate_opening.is_some()
            && reward_callbacks::prefer_source_start(admission, session).await
        {
            alternate_opening
        } else {
            None
        };
        runtime = admission.runtime.lock().await;
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || admission
                .states
                .spell_states
                .try_lock()
                .map_or(true, |states| states.is_dead(actor))
        {
            return rejected();
        }
        if admission.states.npc_conversations.current_npc(
            &admission.states.chat,
            &runtime,
            actor,
            session,
            &intent,
        ) != context
        {
            return rejected();
        }
        (inventory, skip_opening, quest_now, quest_level)
    } else {
        (None, None, None, held_level)
    };
    if let Some(step) = reward_callbacks::prepare(
        admission,
        actor,
        command,
        &intent,
        &runtime,
        reward_callbacks::RewardObservation {
            inventory: inventory.as_ref(),
            quest_now,
        },
        reward_callbacks::Phase::Rewards { skip_opening },
    ) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(context) = grizzly::context(admission, &runtime, actor, session, &intent) {
        if ChatText::parse(&intent.text).is_ok_and(|text| asks_to_trade(&text))
            && ordinary.window.is_some()
        {
            return ordinary;
        }
        drop(runtime);
        drop(_trade_permit);
        return grizzly::talk(admission, actor, command, intent, context).await;
    }
    if let Some(step) = fire_feathered::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = quest_dialogue::prepare(
        admission,
        actor,
        command,
        &intent,
        &runtime,
        |context, _, _, _| {
            if context.2 != LUCIUS {
                return None;
            }
            let reply = match intent.text.trim().to_ascii_lowercase().as_str() {
                "event" | "mission" | "torch" => LINES.npc_command_torch,
                "location" | "locations" => LINES.npc_command_locations,
                "reward" | "lightbearer" => LINES.npc_command_reward,
                _ => return None,
            };
            Some(quest_dialogue::Choice {
                transition: None,
                next_topic: None,
                reply: vec![reply.into()],
            })
        },
    ) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = hive_shared::prepare(
        admission,
        actor,
        command,
        &intent,
        &runtime,
        hive_scent_open,
    ) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = dark_trails::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    let civic_results = if intent.text.trim().eq_ignore_ascii_case("results")
        && oteryn_gameplay_world_change::owner::civic::rathleton().is_some_and(|election| {
            admission
                .states
                .npc_conversations
                .current_npc(&admission.states.chat, &runtime, actor, session, &intent)
                .is_some_and(|context| context.2 == election.npc)
        }) {
        drop(runtime);
        let lines = rathleton::results(admission, command).await;
        runtime = admission.runtime.lock().await;
        Some(lines)
    } else {
        None
    };
    if let Some(step) =
        rathleton::prepare(admission, actor, command, &intent, &runtime, civic_results)
    {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = isle_of_evil::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = endgame::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        return endgame::apply(
            admission,
            actor,
            command,
            intent,
            step,
            _trade_permit.as_ref(),
        )
        .await;
    }
    if let Some(contact) = carried_demand::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return carried_demand::apply(admission, actor, command, intent, contact).await;
    }
    if let Some(context) = cake_brutus::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return cake_brutus::apply(admission, actor, command, intent, context).await;
    }
    if let Some(step) = world_contributions::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return world_contributions::apply(admission, actor, command, intent, step).await;
    }
    if let Some(context) = shared_seasons::prepare(admission, &runtime, actor, session, &intent) {
        drop(runtime);
        drop(_trade_permit);
        return shared_seasons::apply(admission, actor, command, &intent, context).await;
    }
    if let Some(context) = seasonal::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return seasonal::apply(admission, actor, command, intent, context).await;
    }
    if let Some(step) = monk::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        return monk::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = hero_of_bounac::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return hero_of_bounac::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = catalogue::prepare(
        admission,
        actor,
        command,
        &intent,
        &runtime,
        &ordinary,
        stag_beaks.as_ref(),
        source_appearance.as_ref().ok().and_then(Option::as_ref),
        source_inventory.as_ref().ok().and_then(Option::as_ref),
        source_discovery,
    ) {
        // Only the catalogue step that refused for a missing snapshot reports
        // why its read failed; other handlers never consume these reads.
        if matches!(step, catalogue::Step::Refused) {
            if let Err(error) = source_appearance {
                return error.reply(&intent, command, "npc_appearance");
            }
            if let Err(error) = source_inventory {
                return error.reply(&intent, command, "npc_inventory");
            }
        }
        drop(runtime);
        drop(_trade_permit);
        return catalogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = reward_callbacks::prepare(
        admission,
        actor,
        command,
        &intent,
        &runtime,
        reward_callbacks::RewardObservation {
            inventory: inventory.as_ref(),
            quest_now,
        },
        reward_callbacks::Phase::Offers,
    ) {
        drop(runtime);
        drop(_trade_permit);
        return quest_dialogue::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = viola::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        return viola::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = classic_quests::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return classic_quests::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) =
        liquid_black::prepare(admission, actor, command, &intent, &runtime, &ordinary)
    {
        drop(runtime);
        drop(_trade_permit);
        return liquid_black::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = threatened_dreams::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return threatened_dreams::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) =
        wrath_sleeping_dragon::prepare(admission, actor, command, &intent, &runtime, &ordinary)
    {
        drop(runtime);
        drop(_trade_permit);
        return wrath_sleeping_dragon::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) = planegazer_finale::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return planegazer_finale::apply(admission, actor, command, intent, step).await;
    }
    if let Some(step) =
        premium_purchase::prepare(admission, actor, command, &intent, &runtime, quest_level)
    {
        drop(runtime);
        return premium_purchase::apply(admission, actor, command, intent, step, _trade_permit)
            .await;
    }
    let Some((catalogue_revision, conversation_generation, npc_key)) = admission
        .states
        .npc_conversations
        .current_bank(&admission.states.chat, &runtime, actor, session, &intent)
    else {
        admission.states.npc_conversations.cancel_bank(session);
        if reward_callbacks::unhandled_confirmation(
            admission,
            actor,
            command,
            &intent,
            &runtime,
            received_at,
        ) {
            return rejected();
        }
        return ordinary;
    };
    let (Some(fence), Some(reference)) = (command.item_fence, reference) else {
        return rejected();
    };
    let guild_conversation = guild_bank::Conversation {
        intent: &intent,
        command: reference,
        fence,
        catalogue_revision,
        conversation_generation,
        npc_key: &npc_key,
    };
    if let Some(step) = guild_bank::prepare(admission, guild_conversation) {
        return match step {
            guild_bank::TalkStep::Reply(outcome) => outcome,
            guild_bank::TalkStep::Confirm { amount, recipient } => {
                if _trade_permit.is_none()
                    || !admission.states.player_trades.physical_service(session)
                {
                    return rejected();
                }
                drop(runtime);
                guild_bank::commit(admission, guild_conversation, amount, recipient).await
            }
        };
    }
    let world_id = fence.runtime_scope.world_id();
    let Ok(world) = crate::domain::WorldId::from_bytes(*world_id.as_bytes()) else {
        return rejected();
    };
    let context = BankDialogueContext {
        session,
        character: fence.character_id,
        world,
        npc: intent.npc_actor,
        conversation_revision: conversation_generation,
    };
    let pending = admission.states.npc_conversations.take_bank(session);
    if yes {
        let Some(pending) = pending else {
            return ordinary;
        };
        if pending.catalogue_revision != catalogue_revision
            || pending.fence != fence
            || pending.node_id != *admission.holder.fact().node_id().as_bytes()
            || pending.node_revision != admission.holder.fact().registration_revision()
        {
            return ordinary;
        }
        let Some(operation) = pending.confirmation.respond(
            Some(&context),
            &intent.text,
            admission.owner_now().get() / 1000,
        ) else {
            return ordinary;
        };
        let recipient_name = match &operation {
            BankNpcOperation::Transfer { name, .. } => Some(name.clone()),
            _ => None,
        };
        let Some(request) = bank_request(&operation, pending.coins, session, command.command_id)
        else {
            return rejected();
        };
        let source = BankNpcSource {
            command: reference,
            npc_identity: intent.npc_actor.identity,
            npc_key: npc_key.clone(),
            npc_generation: intent.npc_actor.generation,
            catalogue_revision,
            prompt_generation: conversation_generation,
            recipient_name,
        };
        // Consuming the matched confirmation reserves this command under the current NPC,
        // catalogue and session fence. Enqueue owns those facts and rechecks durable authority.
        drop(runtime);
        let ingress = &admission.states.command_ingress;
        admission.mark_house_command(
            reference,
            fence,
            super::use_receipt_recovery::HouseCommandReceipt::Bank,
        );
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            ingress.set_use_receipt(
                reference,
                Some(super::session_ingress::UseReceipt::BankTalk),
            );
        }
        #[cfg(test)]
        if let Ok((entered, resume)) = BANK_CONFIRMATION_ENQUEUE.try_with(Clone::clone) {
            entered.notify_one();
            resume.notified().await;
        }
        let enqueue_retry = super::AdmissionRetryBudget::for_command(admission.root);
        // Only a refused holder checkout proves that an enqueue attempt sent nothing.
        let maybe_sent = std::sync::atomic::AtomicBool::new(false);
        let (bank_permit, unanswered) = match retry_bank_holder(&enqueue_retry, async || {
            let permit = match _trade_permit.take() {
                Some(permit) => permit,
                None => admission.queued_spell_lane().await?,
            };
            if !admission.states.player_trades.physical_service(session) {
                return Err(BankError::AuthorityRejected);
            }
            let enqueue = admission.root.enqueue_npc_bank(
                admission.character,
                admission.holder,
                fence,
                source.clone(),
                request.clone(),
            );
            #[cfg(test)]
            let enqueue = async {
                if let Ok(reached) = BANK_ENQUEUE_ACK_LOST.try_with(Clone::clone) {
                    let (result, stalled) =
                        crate::durability::with_stalled_commit_response(enqueue).await;
                    reached.store(stalled, std::sync::atomic::Ordering::Release);
                    result
                } else {
                    enqueue.await
                }
            };
            let accepted = enqueue.await;
            if let Err(BankError::Unavailable(error)) = &accepted
                && !error.is_holder_unavailable()
            {
                maybe_sent.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            accepted?;
            Ok(permit)
        })
        .await
        {
            Ok(permit) => {
                ingress.record_write(reference, super::session_ingress::WriteState::IssuedUnknown);
                (Some(permit), None)
            }
            Err(BankError::Unavailable(error))
                if error.is_holder_unavailable()
                    && !maybe_sent.load(std::sync::atomic::Ordering::Relaxed) =>
            {
                return NpcReadRefusal::Durability(error).reply(&intent, command, "bank_enqueue");
            }
            // An earlier attempt ended without an answer and the holder stayed busy. The
            // settlement below reads whether that attempt accepted the confirmation.
            Err(BankError::Unavailable(error)) if holder_refused(&error) => {
                ingress.record_write(reference, super::session_ingress::WriteState::IssuedUnknown);
                (None, Some(error))
            }
            Err(BankError::Unavailable(error)) => {
                if matches!(
                    error,
                    crate::durability::DurabilityError::CommitOutcomeUnknown
                ) {
                    ingress
                        .record_write(reference, super::session_ingress::WriteState::IssuedUnknown);
                }
                return unknown();
            }
            Err(BankError::Suspended) => {
                let runtime = admission.runtime.lock().await;
                if conversations.current_bank(
                    &admission.states.chat,
                    &runtime,
                    actor,
                    session,
                    &intent,
                ) != Some((catalogue_revision, conversation_generation, npc_key.clone()))
                {
                    return rejected();
                }
                return reply(bank_robbery::clue(&npc_key).into());
            }
            Err(_) => return rejected(),
        };
        drop(enqueue_retry);
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            // A returned enqueue can also be the replay of an accepted confirmation.
            super::record_unresolved();
        }
        #[cfg(test)]
        if let Ok((entered, resume)) = BANK_CONFIRMATION_SETTLE.try_with(Clone::clone) {
            entered.notify_one();
            resume.notified().await;
        }
        // The accepted confirmation owns the operation. Keep its lane through settlement
        // and give the settlement pass its own checkout budget.
        let settlement = async || {
            let settle_retry = super::AdmissionRetryBudget::for_command(admission.root);
            retry_bank_holder(&settle_retry, async || {
                admission
                    .root
                    .resume_npc_bank(admission.character, admission.holder, fence, reference)
                    .await
            })
            .await
        };
        let mut settled = if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            super::with_fresh_command_window(settlement()).await
        } else {
            settlement().await
        };
        if matches!(&settled, Err(BankError::Unavailable(error)) if holder_refused(error)) {
            // Only the holder is missing, so the session does not have to end. Wait as long as
            // a reconnect would, without the Channel's lane, which a reconnect does not take.
            drop(bank_permit);
            settled =
                super::with_fresh_window(crate::durability::ROOT_RECOVERY_WINDOW, settlement())
                    .await;
        }
        if matches!(&settled, Ok(None))
            && let Some(error) = unanswered
        {
            return NpcReadRefusal::Durability(error).reply(&intent, command, "bank_enqueue");
        }
        return match settled {
            Ok(Some(completion)) => {
                completed_bank_talk(
                    admission,
                    actor,
                    session,
                    &intent,
                    &completion.request,
                    &completion.outcome,
                    completion.recipient_name,
                )
                .await
            }
            Err(BankError::SuspendedConfirmation { npc_key, .. }) => {
                reply(bank_robbery::clue(&npc_key).into())
            }
            _ => unknown(),
        };
    }
    // Any other response cancels the one pending invocation. A new valid operation can open
    // the next prompt, but can never confirm the old one.
    let parsed = match bank_dialogue::input(
        &intent,
        &context,
        catalogue_revision,
        admission.owner_now().get() / 1000,
        amount_prompt,
    ) {
        Ok(parsed) => parsed,
        Err((BankNpcError::AmountOutOfRange, amount_prompt)) => {
            let Some(kind) = amount_prompt
                .as_ref()
                .map(|prompt| prompt.kind)
                .or_else(|| bank_dialogue::inline_coin_amount_kind(&intent.text))
            else {
                return ordinary;
            };
            // Keep a still-current amount prompt available for a corrected amount.
            if let Some(prompt) = amount_prompt
                && let Ok(mut sessions) = conversations.sessions.lock()
                && let Some(state) = sessions.get_mut(&session)
                && state.bank_amount.is_none()
            {
                state.bank_amount = Some(prompt);
            }
            return reply(match kind {
                BankAmountKind::Deposit => LINES.npc_command_deposit_gold.into(),
                BankAmountKind::Withdraw => LINES.npc_command_withdraw_gold.into(),
            });
        }
        Err(_) => return ordinary,
    };
    // Only deposit and withdraw move item custody; balance and transfer never read backpack facts.
    let coins = if parsed.uses_coin_custody() {
        bank_coin_definitions(admission, &runtime)
    } else {
        None
    };
    drop(runtime);
    // Both reads precede the confirmation prompt, so a busy holder refuses the request and
    // leaves nothing to recover.
    let read_retry = super::AdmissionRetryBudget::for_command(admission.root);
    let coins = if let Some((gold, platinum, crystal)) = coins {
        let Some(native) = admission
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return rejected();
        };
        // The confirmed operation proves the backpack again under its own locks.
        match observe_npc_backpack(admission, fence.character_id, &read_retry).await {
            Ok(Some(current)) => match super::item_ref_admission::generation_item_facts(
                native,
                &current.backpack.definition,
            ) {
                Ok(backpack) => Some(BankCoinFacts {
                    gold,
                    platinum,
                    crystal,
                    backpack,
                }),
                Err(_) => return rejected(),
            },
            Ok(None) => None,
            Err(error) => return error.reply(&intent, command, "bank_backpack"),
        }
    } else {
        None
    };
    let recipient = match &parsed {
        BankNpcIntent::Transfer { name, .. } => Some(name.clone()),
        _ => None,
    };
    let hireling = crate::durability::house_hireling::npc_identity(&npc_key).is_some();
    let preview_result = retry_bank_holder(&read_retry, async || {
        if hireling {
            admission
                .root
                .preview_hireling_bank(
                    admission.character,
                    admission.holder,
                    fence,
                    coins.clone(),
                    recipient.clone(),
                    npc_key.clone(),
                )
                .await
        } else {
            admission
                .root
                .preview_named_npc_bank(
                    admission.character,
                    admission.holder,
                    fence,
                    coins.clone(),
                    recipient.clone(),
                    npc_key.clone(),
                )
                .await
        }
    })
    .await;
    let preview = match preview_result {
        Ok(preview) => preview,
        Err(BankError::Unavailable(error)) => {
            return NpcReadRefusal::Durability(error).reply(&intent, command, "bank_preview");
        }
        Err(BankError::Suspended) => return reply(bank_robbery::clue(&npc_key).into()),
        Err(_) => return rejected(),
    };
    runtime = admission.runtime.lock().await;
    if admission.states.npc_conversations.current_bank(
        &admission.states.chat,
        &runtime,
        actor,
        session,
        &intent,
    ) != Some((catalogue_revision, conversation_generation, npc_key.clone()))
    {
        return rejected();
    }
    if matches!(parsed, BankNpcIntent::Balance) {
        return bank_balance::reply(&intent, preview.balance, preview.house_reserved);
    }
    if preview.junior {
        return reply(LINES.npc_command_island.into());
    }
    if let BankNpcIntent::Transfer { amount, .. } = &parsed
        && *amount > preview.balance
    {
        return reply(LINES.npc_command_withdraw_gold.into());
    }
    if let Some(refusal) = preview.recipient_refusal {
        return reply(bank_npc::refusal_reply(refusal).into());
    }
    let operation = match parsed {
        BankNpcIntent::Balance => return rejected(),
        BankNpcIntent::AskAmount(kind) => {
            return conversations.ask_bank_amount(
                &intent,
                bank_dialogue::AmountPrompt {
                    kind,
                    context,
                    catalogue_revision,
                    opened_ms: admission.owner_now().get() / 1000,
                },
            );
        }
        BankNpcIntent::Deposit(amount) => BankNpcOperation::Deposit(amount),
        BankNpcIntent::DepositAll if preview.eligible_coins > 0 => {
            BankNpcOperation::Deposit(preview.eligible_coins)
        }
        BankNpcIntent::DepositAll => {
            return reply(LINES.npc_command_backpack_gold.into());
        }
        BankNpcIntent::Withdraw(amount) => BankNpcOperation::Withdraw(amount),
        BankNpcIntent::Transfer { amount, .. } => {
            let Some((recipient, name)) = preview.recipient else {
                return reply(LINES.npc_command_player_missing.into());
            };
            BankNpcOperation::Transfer {
                amount,
                recipient,
                name,
            }
        }
    };
    if !matches!(operation, BankNpcOperation::Transfer { .. }) && coins.is_none() {
        return reply(LINES.npc_command_backpack_room.into());
    }
    let line = operation.prompt();
    let Ok(confirmation) =
        BankConfirmation::new(operation, context, admission.owner_now().get() / 1000)
    else {
        return rejected();
    };
    if !admission.states.npc_conversations.prompt_bank(
        session,
        PendingBank {
            confirmation,
            fence,
            node_id: *admission.holder.fact().node_id().as_bytes(),
            node_revision: admission.holder.fact().registration_revision(),
            catalogue_revision,
            coins,
        },
    ) {
        return rejected();
    }
    reply(line)
}
#[derive(Clone, Copy)]
enum QuestNpcRecovery {
    Monk,
    Catalogue,
    LiquidBlack,
    ThreatenedDreams,
}

impl QuestNpcRecovery {
    fn cause(self, state: &SessionNpc) -> Option<crate::durability::quest_state::QuestCause> {
        use crate::durability::quest_state::QuestCause;
        match self {
            Self::Monk => state.monk.as_ref().map(|pending| pending.request.cause),
            Self::Catalogue => match &state.catalogue {
                Some(catalogue::Pending::Commit { request, .. }) => {
                    Some(QuestCause::Command(request.command))
                }
                _ => None,
            },
            Self::LiquidBlack => match &state.liquid_black {
                Some(liquid_black::State::Commit { request, .. }) => Some(request.cause),
                _ => None,
            },
            Self::ThreatenedDreams => match &state.threatened_dreams {
                Some(threatened_dreams::Pending::Commit { request, .. }) => Some(request.cause),
                _ => None,
            },
        }
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn prepare_quest_npc_resume(
        &self,
        admitted: &super::connection::AdmittedSession,
    ) -> bool {
        use crate::durability::quest_state::QuestCause;
        let pending = match self.states.npc_conversations.sessions.lock() {
            Ok(sessions) => sessions.get(&admitted.game_session_id).and_then(|state| {
                [
                    QuestNpcRecovery::Monk,
                    QuestNpcRecovery::Catalogue,
                    QuestNpcRecovery::LiquidBlack,
                    QuestNpcRecovery::ThreatenedDreams,
                ]
                .into_iter()
                .find_map(|family| family.cause(state).map(|cause| (cause, family)))
            }),
            Err(_) => return false,
        };
        let Some((QuestCause::Command(original), family)) = pending else {
            return pending.is_none();
        };
        if original.game_session_id() != admitted.game_session_id
            || !self.states.command_ingress.reconcilable(original)
        {
            return false;
        }
        let Some(actor) = admitted.runtime_actor else {
            return false;
        };
        let command = super::connection::UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: original.command_id().get(),
            item_fence: admitted.item_fence,
        };
        let outcome = match family {
            QuestNpcRecovery::Monk => monk::resume(self, command, true).await,
            QuestNpcRecovery::Catalogue => catalogue::resume(self, command, Some(actor)).await,
            QuestNpcRecovery::LiquidBlack => liquid_black::resume(self, command, Some(actor)).await,
            QuestNpcRecovery::ThreatenedDreams => {
                threatened_dreams::resume(self, command, Some(actor)).await
            }
        };
        outcome.is_some_and(|outcome| !outcome.unknown)
    }
}

fn held_quest_npc() -> NpcTalkOutcome {
    NpcTalkOutcome {
        unknown: true,
        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static DROP_QUEST_NPC_ACK: CommandRef;
    pub(super) static LOST_QUEST_NPC_READ_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(test)]
fn drops_quest_npc_ack(command: super::connection::UseCommand) -> bool {
    DROP_QUEST_NPC_ACK
        .try_with(|original| {
            original.game_session_id() == command.game_session_id
                && original.command_id().get() == command.command_id
        })
        .unwrap_or(false)
}

async fn lock_lost_quest_npc_after_read<'a>(
    admission: &'a super::ComposedFreshAdmission<'_, '_, '_>,
) -> tokio::sync::MutexGuard<'a, ChannelRuntimeV1> {
    #[cfg(test)]
    if let Ok(barrier) = LOST_QUEST_NPC_READ_BARRIER.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    admission.runtime.lock().await
}

/// A reconnect classifies the original receipt without reopening the old NPC conversation.
/// After the read, prove that this exact lost actor, generation and retained command still own
/// recovery. Release only that pending state and let the caller publish while holding runtime.
fn complete_lost_quest_npc(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    command: super::connection::UseCommand,
    original: CommandRef,
    family: QuestNpcRecovery,
    committed: bool,
) -> bool {
    if matches!(family, QuestNpcRecovery::Monk) {
        return false;
    }
    let Some(fence) = command.item_fence else {
        return false;
    };
    let session = command.game_session_id;
    let still_lost = admission.states.lost.lock().is_ok_and(|lost| {
        lost.get(&session)
            .is_some_and(|lost| lost.runtime_actor == Some(actor) && lost.item_fence == Some(fence))
    });
    if !still_lost
        || runtime.binding().runtime_scope() != fence.runtime_scope
        || runtime.binding().scope_generation() != fence.scope_ownership_generation
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_some())
        || !runtime
            .present_player_lease(actor)
            .is_ok_and(|(owner, lease)| {
                owner == session
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.accepts_generation(fence.character_lease_generation)
            })
        || admission.states.player_trades.transitioning(session)
    {
        return false;
    }
    let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
        return false;
    };
    let Some(state) = sessions.get_mut(&session) else {
        return false;
    };
    if family.cause(state)
        != Some(crate::durability::quest_state::QuestCause::Command(
            original,
        ))
        || !complete_quest_npc_ingress(admission, original, committed)
    {
        return false;
    }
    match family {
        QuestNpcRecovery::Catalogue => state.catalogue = None,
        QuestNpcRecovery::LiquidBlack => state.liquid_black = None,
        QuestNpcRecovery::ThreatenedDreams => state.threatened_dreams = None,
        QuestNpcRecovery::Monk => return false,
    }
    true
}

fn complete_quest_npc_ingress(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    original: CommandRef,
    committed: bool,
) -> bool {
    let disposition = if committed {
        NpcIntentDisposition::Ok
    } else {
        NpcIntentDisposition::Rejected
    };
    admission
        .states
        .command_ingress
        .complete_npc(original, disposition)
        .is_some()
}

pub(super) async fn resume_bank_talk(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::connection::UseCommand,
) -> Option<NpcTalkOutcome> {
    settle_bank_talk(admission, actor, command, None).await
}

pub(super) async fn recover_bank_talk(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::connection::UseCommand,
    original: &NpcTalkIntent,
) -> Option<NpcTalkOutcome> {
    settle_bank_talk(admission, actor, command, Some(original.npc_actor)).await
}

async fn settle_bank_talk(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::connection::UseCommand,
    original_npc: Option<EntityRef>,
) -> Option<NpcTalkOutcome> {
    let (fence, reference) = match retained_bank_key(&command) {
        Ok(Some(key)) => key,
        Ok(None) => return None,
        Err(BankLookupHeld) => return Some(held_bank_outcome()),
    };
    match admission
        .root
        .resume_bound_npc_bank(
            admission.character,
            admission.holder,
            fence,
            reference,
            original_npc,
        )
        .await
    {
        Ok(None) => guild_bank::resume(admission, fence, reference, original_npc)
            .await
            .or_else(|| original_npc.map(|_| NpcTalkOutcome::only(NpcIntentDisposition::Rejected))),
        Ok(Some(completion)) => {
            let intent = NpcTalkIntent {
                npc_actor: EntityRef {
                    identity: completion.npc_identity,
                    generation: completion.npc_generation,
                },
                text: String::new(),
            };
            Some(
                completed_bank_talk(
                    admission,
                    actor,
                    command.game_session_id,
                    &intent,
                    &completion.request,
                    &completion.outcome,
                    completion.recipient_name,
                )
                .await,
            )
        }
        // An accepted original pending command cannot be abandoned or sequenced as a new
        // command because current ownership is temporarily unavailable or storage is unknown.
        Err(crate::durability::bank::BankError::SuspendedConfirmation {
            npc_key,
            npc_identity,
            npc_generation,
        }) => {
            let intent = NpcTalkIntent {
                npc_actor: EntityRef {
                    identity: npc_identity,
                    generation: npc_generation,
                },
                text: String::new(),
            };
            let runtime = admission.runtime.lock().await;
            let mut reply =
                NpcConversations::bank_reply(&intent, bank_robbery::clue(&npc_key).into());
            if !admission
                .states
                .npc_conversations
                .current_npc(
                    &admission.states.chat,
                    &runtime,
                    actor,
                    command.game_session_id,
                    &intent,
                )
                .is_some_and(|(_, _, key)| key == npc_key)
                && let Some(conversation) = reply.conversation.as_mut()
            {
                conversation.open = None;
            }
            Some(reply)
        }
        Err(_) => Some(held_bank_outcome()),
    }
}

/// The holder was busy or its pass ran out of time: the same Bank step can be repeated.
fn holder_refused(error: &crate::durability::DurabilityError) -> bool {
    error.is_holder_unavailable()
        || matches!(
            error,
            crate::durability::DurabilityError::RootPassDeadlineExceeded
        )
}

/// The unknown outcome of an accepted original Bank command that cannot be classified yet: it
/// is held, never sequenced as a refusal or as a new command.
fn held_bank_outcome() -> NpcTalkOutcome {
    NpcTalkOutcome {
        unknown: true,
        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
    }
}

/// A retained Bank command that cannot be classified with current authority; its outcome is
/// [`held_bank_outcome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BankLookupHeld;

/// The current fence and original `CommandRef` under which a retained Bank command of
/// `command` is looked up. `Ok(None)`: the CommandId is invalid, so no Bank work can have been
/// retained for it. `Err`: the session has no current item fence (a resume whose post-commit
/// session read failed), so retained work cannot be classified with current authority and
/// the command stays unsequenced.
fn retained_bank_key(
    command: &super::connection::UseCommand,
) -> Result<
    Option<(
        crate::durability::item_transfer::CurrentCharacterItemFence,
        crate::foundation::CommandRef,
    )>,
    BankLookupHeld,
> {
    let Ok(id) = crate::foundation::CommandId::new(command.command_id) else {
        return Ok(None);
    };
    let Some(fence) = command.item_fence else {
        return Err(BankLookupHeld);
    };
    Ok(Some((
        fence,
        crate::foundation::CommandRef::new(command.game_session_id, id),
    )))
}

pub(in crate::gameplay_transport) fn bank_coin_definitions(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
) -> Option<(
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
)> {
    use crate::domain::currency::{COIN_DEFINITION_FAMILY, Coin};
    let index = super::item_ref_admission::pinned_index(runtime, admission.active_generation)?;
    let coin = |coin: Coin| {
        Some(crate::durability::item_mint::TypedDefinitionRef {
            family: COIN_DEFINITION_FAMILY.into(),
            production_key: coin.production_key().into(),
            revision_ref: index.revision(coin.production_key())?.into(),
        })
    };
    Some((
        coin(Coin::Gold)?,
        coin(Coin::Platinum)?,
        coin(Coin::Crystal)?,
    ))
}

pub(in crate::gameplay_transport) fn bank_request(
    operation: &BankNpcOperation,
    coins: Option<BankCoinFacts>,
    session: GameSessionId,
    command: u64,
) -> Option<crate::durability::bank::BankRequest> {
    use crate::durability::bank::*;
    let id = |tag: &[u8]| super::npc_trade_command::derived(tag, session, command);
    let identity = BankOperationIdentity {
        occurrence: BankOperationOccurrence::from_bytes(id(b"oteryn:npc-bank-occurrence:v1"))
            .ok()?,
        transaction_id: id(b"oteryn:npc-bank-transaction:v1"),
        event_id: id(b"oteryn:npc-bank-event:v1"),
        occurred_at_unix_ms: super::npc_trade_command::unix_ms_now(),
        server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
    };
    let request = match operation {
        BankNpcOperation::Deposit(amount) => BankRequest::Deposit(BankDepositRequest {
            identity,
            amount: *amount,
            coins: coins?,
            change_item_instance_ids: [
                id(b"oteryn:npc-bank-output-2:v1"),
                id(b"oteryn:npc-bank-output-3:v1"),
            ],
        }),
        BankNpcOperation::Withdraw(amount) => BankRequest::Withdraw(BankWithdrawRequest {
            identity,
            amount: *amount,
            coins: coins?,
            output_item_instance_ids: [
                id(b"oteryn:npc-bank-output-1:v1"),
                id(b"oteryn:npc-bank-output-2:v1"),
                id(b"oteryn:npc-bank-output-3:v1"),
            ],
        }),
        BankNpcOperation::Transfer {
            amount,
            recipient,
            name,
        } => BankRequest::Transfer(BankTransferRequest {
            identity,
            amount: *amount,
            recipient_character_id: *recipient,
            recipient_name_key: name.comparison_key(),
        }),
    };
    let matches = match &request {
        BankRequest::Deposit(request) => operation.matches_deposit(request),
        BankRequest::Withdraw(request) => operation.matches_withdraw(request),
        BankRequest::Transfer(request) => operation.matches_transfer(request),
    };
    matches.then_some(request)
}
async fn completed_bank_talk(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    intent: &NpcTalkIntent,
    request: &crate::durability::bank::BankRequest,
    outcome: &crate::durability::bank::BankOperationOutcome,
    name: Option<crate::domain::character_name::CharacterName>,
) -> NpcTalkOutcome {
    let runtime = admission.runtime.lock().await;
    let mut reply =
        NpcConversations::bank_reply(intent, bank_completion_reply(request, outcome, name));
    let record = match outcome {
        crate::durability::bank::BankOperationOutcome::Committed(record)
        | crate::durability::bank::BankOperationOutcome::Replayed(record) => record,
    };
    reply.inventory_changed = !record.coin_lines.is_empty();
    // A historical receipt does not reopen a conversation or restore a missing NPC actor.
    if admission
        .states
        .npc_conversations
        .current_bank(&admission.states.chat, &runtime, actor, session, intent)
        .is_none()
        && let Some(conversation) = reply.conversation.as_mut()
    {
        conversation.open = None;
    }
    reply
}
pub(super) fn bank_suspension_line(npc_key: &str) -> String {
    bank_robbery::clue(npc_key).into()
}

pub(super) fn bank_completion_reply(
    request: &crate::durability::bank::BankRequest,
    outcome: &crate::durability::bank::BankOperationOutcome,
    name: Option<crate::domain::character_name::CharacterName>,
) -> String {
    use crate::durability::bank::{BankOperationOutcome, BankRequest};
    let record = match outcome {
        BankOperationOutcome::Committed(record) | BankOperationOutcome::Replayed(record) => record,
    };
    let operation = match request {
        BankRequest::Deposit(r) => BankNpcOperation::Deposit(r.amount),
        BankRequest::Withdraw(r) => BankNpcOperation::Withdraw(r.amount),
        BankRequest::Transfer(r) => match name {
            Some(name) => BankNpcOperation::Transfer {
                amount: r.amount,
                recipient: r.recipient_character_id,
                name,
            },
            None => return "The bank operation could not be resolved.".into(),
        },
    };
    BankNpcOperationDurability::reply(&operation, record.result)
}
/// Ends the conversation of `session` when the intent named the NPC it was held with; returns the
/// closing payload then.
fn end(
    chat: &ChatRuntime,
    session: GameSessionId,
    intent: &NpcTalkIntent,
) -> Option<NpcConversation> {
    let engaged = chat
        .engaged(session)
        .filter(|engaged| engaged.placement_identity() == intent.npc_actor.identity)?;
    chat.end_engagement(session, engaged)
        .then(NpcConversation::default)
}

#[cfg(test)]
use crate::content::{ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection};
#[cfg(test)]
use oteryn_protocol_oteryn::npc_service::{NpcOffer, NpcTradeSide};

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
#[path = "npc_command_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod bank_context_tests {
    use super::*;
    use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
    use std::sync::Arc;
    #[test]
    fn a_retained_bank_lookup_without_a_current_fence_is_held_unsequenced() {
        use crate::durability::item_transfer::CurrentCharacterItemFence;
        use crate::foundation::{
            ChannelId, CommandId, CommandRef, ConnectionGeneration, RuntimeScopeRefV1,
            ScopeOwnershipGeneration, WorldId,
        };
        let uuid = |tag: u8| {
            let mut bytes = [tag; 16];
            bytes[6] = 0x70 | (tag & 0x0f);
            bytes[8] = 0x80 | (tag & 0x3f);
            bytes
        };
        let session = GameSessionId::decode(&uuid(0x21)).expect("session UUIDv7");
        // A reconnect whose post-commit session read failed leaves no item fence: the resent
        // original command cannot be classified, so it is held, never treated as complete.
        let unfenced = super::super::connection::UseCommand {
            game_session_id: session,
            command_id: 7,
            item_fence: None,
        };
        assert_eq!(
            retained_bank_key(&unfenced).expect_err("held without a current fence"),
            super::BankLookupHeld
        );
        let held = super::held_bank_outcome();
        assert!(held.unknown);
        assert!(!held.inventory_changed);
        assert!(held.conversation.is_none() && held.window.is_none());
        // CommandId 0 is never sequenced, so no Bank work can be retained for it.
        assert!(matches!(
            retained_bank_key(&super::super::connection::UseCommand {
                command_id: 0,
                ..unfenced
            }),
            Ok(None)
        ));
        let world = WorldId::decode(&uuid(0x22)).expect("World UUIDv7");
        let channel = ChannelId::decode(&uuid(0x23)).expect("Channel UUIDv7");
        let fence = CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(uuid(0x24))
                .expect("Character UUIDv7"),
            game_session_id: session,
            connection_generation: ConnectionGeneration::new(2).expect("generation"),
            character_lease_generation: 3,
            runtime_scope: RuntimeScopeRefV1::channel(world, channel),
            scope_ownership_generation: ScopeOwnershipGeneration::new(4).expect("generation"),
        };
        let (current, reference) = retained_bank_key(&super::super::connection::UseCommand {
            item_fence: Some(fence),
            ..unfenced
        })
        .ok()
        .flatten()
        .expect("lookup key under the current fence");
        assert_eq!(current, fence);
        assert_eq!(
            reference,
            CommandRef::new(session, CommandId::new(7).expect("CommandId"))
        );
    }

    #[test]
    fn actual_chat_reengagement_and_npc_generation_retire_unsent_confirmation() {
        let (mut runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_capacity(0x71, 3);
        runtime
            .initialize_first_entry_position(actor)
            .expect("position");
        let position = runtime
            .read_actor_position(actor)
            .expect("position")
            .position();
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: "oteryn:npc.paulie".into(),
                        placements: vec![NpcPlacement {
                            floor: -i8::try_from(position.floor).expect("floor"),
                            y: u16::try_from(position.y).expect("y"),
                            x: u16::try_from(position.x + 1).expect("x"),
                            direction: MovementFacing::South,
                        }],
                    }],
                },
                |_| true,
                true,
            )
            .expect("native NPC placement");
        let npc = runtime.visible_entities().npcs[0];
        let reference = EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        };
        let chat = ChatRuntime::default();
        chat.admit(session, "Fixture Hero", SemanticTimeMicros::from_micros(1));
        chat.set_npc_service(session);
        // A test catalogue fixture is data; no DB/current-money authority is supplied here.
        chat.install_npc_talk(Arc::new(
            super::super::npc_talk::NpcTalkBook::default().with(
                "oteryn:npc.paulie",
                super::super::npc_talk::NpcTalkEntry::new("Paulie", None).with_bank(),
            ),
        ));
        let conversations = NpcConversations::default();
        let greeting = NpcTalkIntent {
            npc_actor: reference,
            text: "hi".into(),
        };
        assert_eq!(
            conversations
                .talk_in(
                    &chat,
                    &runtime,
                    actor,
                    session,
                    &greeting,
                    SemanticTimeMicros::from_micros(10),
                    None
                )
                .disposition,
            NpcIntentDisposition::Ok
        );
        let first = conversations
            .current_bank(&chat, &runtime, actor, session, &greeting)
            .expect("actual engaged Bank");
        let mut character = [0; 16];
        character[6] = 0x70;
        character[8] = 0x80;
        character[15] = 1;
        let context = BankDialogueContext {
            session,
            character: crate::domain::CharacterId::from_bytes(character).expect("Character UUIDv7"),
            world: crate::domain::WorldId::from_bytes(*actor.world_id().as_bytes())
                .expect("World UUIDv7"),
            npc: reference,
            conversation_revision: first.1,
        };
        let confirmation =
            BankConfirmation::new(BankNpcOperation::Deposit(10), context, 1).expect("prompt");
        assert!(chat.end_engagement(session, npc.actor));
        assert!(
            conversations
                .current_bank(&chat, &runtime, actor, session, &greeting)
                .is_none()
        );
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &greeting,
            SemanticTimeMicros::from_micros(20),
            None,
        );
        let second = conversations
            .current_bank(&chat, &runtime, actor, session, &greeting)
            .expect("reopened");
        assert_ne!(first.1, second.1);
        let current = BankDialogueContext {
            conversation_revision: second.1,
            ..context
        };
        assert!(confirmation.respond(Some(&current), "yes", 2).is_none());
        let mut stale = greeting;
        stale.npc_actor.generation += 1;
        assert!(
            conversations
                .current_bank(&chat, &runtime, actor, session, &stale)
                .is_none()
        );
    }
}

#[cfg(test)]
use oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS;
#[cfg(test)]
use oteryn_protocol_oteryn::npc_service::MAX_TALK_INTENTS_PER_SECOND;

#[cfg(test)]
#[path = "../../../../../apps/game-server/tests/private/dawnport_native_npc_choice.rs"]
mod dawnport_native_npc_choice;

#[cfg(test)]
mod first_vocation_vitals_fixture;

// Borrow the embedded text and split templates once. Values supplied by the
// rule are written verbatim, even if a player name contains braces.
pub(super) mod dialogue {
    use std::fmt::{Display, Write};

    pub struct Template<const N: usize> {
        parts: [&'static str; N],
        capacity: usize,
        tail: &'static str,
    }

    impl<const N: usize> Template<N> {
        fn parse(mut text: &'static str, slots: [&str; N]) -> Option<Self> {
            let capacity = text.len() + 16;
            let mut parts = [""; N];
            for (part, slot) in parts.iter_mut().zip(slots) {
                let (before, after) = text.split_once(slot)?;
                if before.contains(['{', '}']) {
                    return None;
                }
                *part = before;
                text = after;
            }
            (!text.contains(['{', '}'])).then_some(Self {
                parts,
                capacity,
                tail: text,
            })
        }

        pub fn render(&self, values: [&dyn Display; N]) -> String {
            let mut line = String::with_capacity(self.capacity);
            self.append(&mut line, values);
            line
        }

        pub fn append(&self, line: &mut String, values: [&dyn Display; N]) {
            for (part, value) in self.parts.iter().zip(values) {
                line.push_str(part);
                let _ = write!(line, "{value}");
            }
            line.push_str(self.tail);
        }
    }

    // Highlighted NPC keywords are literal, including the braces.
    fn valid_line(mut line: &str, keywords: &[&str]) -> bool {
        if line.trim().is_empty() {
            return false;
        }
        for keyword in keywords {
            let Some((before, after)) = line.split_once(keyword) else {
                return false;
            };
            if before.contains(['{', '}']) {
                return false;
            }
            line = after;
        }
        !line.contains(['{', '}'])
    }

    // Each section has a closed set of required lines and ordered format slots.
    macro_rules! catalogue {
        ($name:ident, $path:literal, [$($line:ident $(=> $keyword:literal)?),* $(,)?], {
            $($key:ident: $count:literal => $slots:expr),* $(,)?
        }) => {
            pub mod $name {
                use std::sync::LazyLock;

                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Source<'a> {
                    $($line: &'a str,)*
                    $($key: &'a str,)*
                }

                pub struct Lines {
                    $(pub $line: &'static str,)*
                    $(pub $key: super::Template<$count>,)*
                }

                fn parse(json: &'static str) -> Option<Lines> {
                    if !json.trim_start().starts_with('{') {
                        return None;
                    }
                    let source: Source<'static> = serde_json::from_str(json).ok()?;
                    $(if !super::valid_line(source.$line, &[$($keyword)?]) {
                        return None;
                    })*
                    Some(Lines {
                        $($line: source.$line,)*
                        $($key: super::Template::parse(source.$key, $slots)?,)*
                    })
                }

                #[allow(clippy::expect_used, reason = "invalid embedded dialogue is a build defect")]
                pub static TEXT: LazyLock<Lines> = LazyLock::new(|| {
                    parse(include_str!($path)).expect(concat!("invalid dialogue in ", $path))
                });

                #[cfg(all(test, not(oteryn_pg_shard_secondary)))]
                #[test]
                fn embedded_lines_load() {
                    LazyLock::force(&TEXT);
                }
            }
        };
    }

    catalogue!(grizzly, "../../../../../content/npcs/grizzly-dialogue.json", [
        decline, started, cancelled, joined, choose_first, campaign_claimed, campaign, member,
        campaign_ready, welcome, join_offer, member_rank, huntsman, ranger, big_game_hunter,
        trophy_hunter, elite_hunter, unranked, no_tasks, promoted, promotion_denied, special,
        not_started, join_required, unavailable, no_report, promotion_required, help, premium,
        level, rank, limit, repeats, accepted, incomplete, boss_points, active, refused,
        reward_waiting,
    ], {
        cancel_menu: 1 => ["{}"],
        points: 2 => ["{}", "{rank}"],
        progress: 3 => ["{}", "{}", "{}"],
        cancel_warning: 1 => ["{}"],
        cancel_confirm: 1 => ["{}"],
        kills: 3 => ["{}", "{}", "{}"],
        hunt: 2 => ["{}", "{}"],
        defeated: 1 => ["{}"],
        bosses: 2 => ["{points}", "{bosses}"],
        completed: 1 => ["{}"],
        full: 1 => ["{}"],
        available: 1 => ["{tasks}"],
        assigned: 1 => ["{}"],
    });

    catalogue!(services, "../../../../../content/npcs/services-dialogue.json", [
        vocation_choice_level, vocation_choice_retry, endgame_soul_task, endgame_cleanse,
        endgame_regular, endgame_all_taints, endgame_expedition, endgame_mission,
        endgame_sacrifice, endgame_detour, endgame_confirm, endgame_decline,
        endgame_reward_locked, endgame_cleansed, endgame_cooldown, endgame_no_taints,
        endgame_ineligible, endgame_bakragore, endgame_offerings, endgame_mission_level,
        endgame_ask_time, endgame_quest_started, endgame_mission_started,
        endgame_mission_accepted, paid_travel_platform, paid_travel_harlow, paid_travel_sails,
        paid_travel_honeymoon, paid_travel_sinbeard, paid_travel_unavailable,
        paid_travel_premium, paid_travel_cheese, paid_travel_stench, paid_travel_blood,
        paid_travel_wait, paid_travel_arrival, paid_travel_expired, paid_travel_transfer,
        paid_travel_funds, paid_travel_decline_transfer, paid_travel_leave_world,
        paid_travel_storm, paid_travel_transfer_check, paid_travel_vengoth, npc_command_rashid,
        npc_command_torch, npc_command_locations, npc_command_reward, npc_command_deposit_gold,
        npc_command_withdraw_gold, npc_command_island, npc_command_backpack_gold,
        npc_command_player_missing, npc_command_backpack_room,
    ], {
        vocation_choice_success: 1 => ["{}"],
        paid_travel_charter: 1 => ["{}"],
        paid_travel_return_fare: 1 => ["{fare}"],
        paid_travel_sail_pass: 1 => ["{}"],
        paid_travel_passage: 2 => ["{}", "{fare}"],
    });

    catalogue!(quests, "../../../../../content/npcs/quests-dialogue.json", [
        quest_dialogue_items, quest_dialogue_drift_room, quest_dialogue_drift_weight,
        quest_dialogue_tome_cooldown, quest_dialogue_gnomally_space,
        quest_dialogue_gnomally_capacity, quest_dialogue_rift_warrior, premium_purchase_expired,
        premium_purchase_stop, premium_purchase_inquisition_required,
        premium_purchase_ineligible, premium_purchase_full_set, premium_purchase_partial_set,
        premium_purchase_held, premium_purchase_premium, premium_purchase_price_changed,
        premium_purchase_funds, premium_purchase_prepared, premium_purchase_promoted,
        premium_purchase_inquisition, premium_purchase_pilgrimage, premium_purchase_blessed,
        rathleton_refused, rathleton_unavailable, rathleton_menu, rathleton_unranked,
        rathleton_no_promotion, rathleton_decline, rathleton_rank, rathleton_earn,
        rathleton_insufficient, vintage_filling, vintage_treading, vintage_sugar, vintage_water,
        vintage_pests, vintage_ready, vintage_closed, vintage_joined, vintage_claimed,
        vintage_accepted, vintage_join_denied, vintage_claim_denied, vintage_refused,
        benevola_wolves, benevola_captured, benevola_decline, benevola_mission,
        benevola_completed, benevola_thanks, benevola_empty, viola_no_mission, viola_decline,
        viola_retired, viola_return_offer, viola_mission, viola_accepted, viola_reminder,
        viola_reward, viola_completed, viola_full, marriage_marry, marriage_celebration,
        marriage_remove, marriage_divorce, marriage_expired, marriage_name, marriage_begin,
        marriage_help, hero_of_bounac_wait, hero_of_bounac_trust, hero_of_bounac_occupied,
        hero_of_bounac_defend, hero_of_bounac_escort, hero_of_bounac_falcon,
        hero_of_bounac_skirmishes, hero_of_bounac_battle,
    ], {
        premium_purchase_continue_offer: 2 => ["{}", "{price}"],
        premium_purchase_protection: 1 => ["{price}"],
        rathleton_result: 2 => ["{topic}", "{choice}"],
        rathleton_rights: 1 => ["{rights}"],
        rathleton_topics: 1 => ["{topics}"],
        rathleton_status: 2 => ["{title}", "{spent}"],
        rathleton_journal_offer: 1 => ["{status}"],
        rathleton_promotion_offer: 1 => ["{}"],
        rathleton_vote: 2 => ["{}", "{}"],
        rathleton_promoted: 1 => ["{}"],
        rathleton_choices: 1 => ["{}"],
        rathleton_amount: 2 => ["{choice}", "{}"],
        rathleton_confirm: 2 => ["{amount}", "{choice}"],
        vintage_success: 1 => ["{}"],
        vintage_progress: 3 => ["{}", "{}", "{instruction}"],
    });

    catalogue!(banking, "../../../../../content/npcs/banking-dialogue.json", [
        coin_exchange_cancel, coin_exchange_buy_platinum, coin_exchange_sell_platinum,
        coin_exchange_buy_crystal, coin_exchange_sell_crystal, coin_exchange_destination,
        bank_balance_fortune_top, bank_balance_fortune_large, bank_balance_million,
        bank_balance_tidy, bank_robbery_thais, bank_robbery_carlin, bank_robbery_venore,
        bank_robbery_ab_dendriel, bank_robbery_unavailable, bank_robbery_recognition,
        bank_robbery_reopened, bank_robbery_paid, guild_bank_amount, guild_bank_complete,
        guild_bank_funds, guild_bank_declined, bank_dialogue_deposit, bank_dialogue_withdraw,
    ], {
        coin_exchange_gold_to_platinum: 2 => ["{}", "{amount}"],
        coin_exchange_platinum_to_gold: 2 => ["{amount}", "{}"],
        coin_exchange_platinum_to_crystal: 2 => ["{}", "{amount}"],
        coin_exchange_crystal_to_platinum: 2 => ["{amount}", "{}"],
        bank_balance_balance: 2 => ["{prefix}", "{balance}"],
        bank_balance_reserved: 1 => ["{reserved}"],
        guild_bank_guild: 1 => ["{amount}"],
        guild_bank_confirm: 2 => ["{amount}", "{name}"],
        guild_bank_receipt: 1 => ["{line}"],
    });

    catalogue!(travel_and_hirelings, "../../../../../content/npcs/travel-and-hirelings-dialogue.json", [
        purchase_delivered, purchase_funds, purchase_room, purchase_capacity, purchase_backpack,
        purchase_package, purchase_slot, newhaven_travel_targuna_level, newhaven_travel_level,
        newhaven_travel_cancelled, newhaven_travel_ferry => "{Targuna}",
        newhaven_travel_one_way, newhaven_travel_targuna_departure, newhaven_travel_departure,
        newhaven_travel_refused, healing_attended, healing_path, healing_path_healthy,
        healing_wounds, healing_burning, healing_poisoned, healing_electrified, healing_hurt,
        healing_healthy, hireling_services_services, hireling_services_stash,
        hireling_services_wish, hireling_services_outfit, hireling_services_farewell,
    ], {
        newhaven_travel_passage: 1 => ["{}"],
        hireling_services_offer: 2 => ["{}", "{}"],
        hireling_services_packages: 1 => ["{}"],
    });

    catalogue!(events, "../../../../../content/npcs/events-dialogue.json", [
        cake_brutus_help, cake_brutus_machines, cake_brutus_cupcakes, cake_brutus_furniture,
        cake_brutus_item, cake_brutus_meal, cake_brutus_refused, carried_demand_return_offer,
        carried_demand_care_offer, decline, carried_demand_help, carried_demand_reward,
        carried_demand_infant, carried_demand_return_denied, carried_demand_care_denied,
        world_contributions_inactive, world_contributions_empty, world_contributions_complete,
        hive_shared_scent, hive_shared_unavailable, hive_shared_outfit, hive_shared_accepted,
        hive_shared_completed, hive_shared_incomplete, scent_treated, scent_points,
        scent_closed, scent_offer, monk_invitation, monk_reported, monk_start, monk_finish,
    ], {
        world_contributions_delivered: 4 => ["{accepted}", "{}", "{funding}", "{}"],
        world_contributions_substances: 2 => ["{accepted}", "{after}"],
        world_contributions_progress: 2 => ["{substances}", "{}"],
        world_contributions_golems: 1 => ["{golems}"],
        world_contributions_missing: 1 => ["{}"],
        world_contributions_full: 1 => ["{}"],
        monk_progress: 2 => ["{completed}", "{next}"],
    });

    catalogue!(
        encounters,
        "../../../../../content/encounters/feedback.json",
        [
            timed_spectre,
            timed_phantasm,
            timed_curse,
            timed_dream_catcher,
            timed_dread,
            timed_dreamcurse,
            grave_danger_fire,
            grave_danger_water,
            grave_danger_sphere_heals,
            grave_danger_splinter,
            grave_danger_soul_whole,
            grave_danger_galthen,
            grave_danger_scream,
            grave_danger_chestplate,
            torment_start,
            torment_unbearable,
            torment_tearing,
            torment_killing,
            torment_lethal,
            death_followups_fight,
            death_followups_escape,
            death_followups_avenge,
            death_followups_horse,
            grizzly_boss_unavailable,
            grizzly_boss_refused,
            grizzly_boss_timer,
            grizzly_boss_failed,
            skinning_failed,
            skinning_one,
            skinning_two,
        ],
        {}
    );
}
