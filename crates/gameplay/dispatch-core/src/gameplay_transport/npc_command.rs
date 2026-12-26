//! Core part of `gameplay_transport::npc_command`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod bank_dialogue;
pub mod bank_robbery;
pub mod benevola;
pub mod carried_demand;
pub mod catalogue;
pub mod classic_quests;
pub mod coin_exchange;
pub mod dialogue_snapshot;
pub mod endgame;
#[cfg(any(test, feature = "test-support"))]
pub mod first_vocation_vitals_fixture;
pub mod grizzly;
pub mod grizzly_shop;
pub mod guild_bank;
pub mod hireling_services;
pub mod hive_shared;
pub mod host;
pub mod jimmy;
pub mod liquid_black;
pub mod marriage;
pub mod monk;
pub mod mordecai_shop;
pub mod premium_purchase;
pub mod quest_dialogue;
pub mod quest_shop;
pub mod reward_callbacks;
pub mod seasonal;
pub mod service_context;
pub mod session_transfer;
pub mod threatened_dreams;
pub mod viola;
pub mod world_contributions;
pub mod yeo;

use super::AdmissionOwners;
use super::bank_npc::BankConfirmation;
use super::bank_npc::BankDialogueContext;
use super::item_ref_admission::pinned_index;
use super::npc_talk::TalkNpc;
use super::npc_talk::talk;
use crate::chat::ChatPosition;
use crate::chat::ChatText;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::bank::BankCoinFacts;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use host::ChatRuntime;
use oteryn_gameplay_economy::npc_trade::NPC_TRADE_QUANTITY_MAX as MAX_TRADE_QUANTITY;
use oteryn_gameplay_entities::rashid_schedule::RASHID_NPC_KEY;
pub use oteryn_gameplay_npc::npc_command::NpcTalkOutcome;
pub use oteryn_gameplay_npc::npc_command::NpcTradeOffer;
pub use oteryn_gameplay_npc::npc_command::NpcTradeRefusal;
pub use oteryn_gameplay_npc::npc_command::NpcUpdate;
use oteryn_gameplay_npc::npc_command::projected;
use oteryn_gameplay_npc::npc_talk::asks_to_trade_for;
use oteryn_protocol_oteryn::npc_service::NpcConversation;
use oteryn_protocol_oteryn::npc_service::NpcConversationState;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;
use oteryn_protocol_oteryn::npc_service::NpcTradeIntent;
use oteryn_protocol_oteryn::npc_service::NpcTradeWindow;
use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Mutex;

pub use oteryn_gameplay_npc::npc_command::NpcContinuity;

pub fn bank_coin_definitions(
    admission: &AdmissionOwners<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
) -> Option<(
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
)> {
    use crate::domain::currency::{COIN_DEFINITION_FAMILY, Coin};
    let index = pinned_index(runtime, admission.active_generation)?;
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

/// The instants of the talk intents of the last second of one session.
pub type RecentIntents = VecDeque<u64>;

#[derive(Clone, Copy)]
pub enum TradeWindowSelection {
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
pub struct SessionNpc {
    pub recent: RecentIntents,
    pub healing_command: Option<u64>,
    /// The NPC and shop selection shown to the session (domain 8).
    pub window: Option<(EntityRef, TradeWindowSelection)>,
    pub window_npc_key: String,
    /// The exact bounded offer list shown in this window, including its rank filter.
    pub window_offers: Vec<crate::content::ProjectV2ServiceOffer>,
    /// Display cache only; the NPC trade writer independently checks quest points.
    pub grizzly_shop_points: Option<i64>,
    pub grizzly_shop_items: std::collections::BTreeSet<String>,
    pub quest_shop_offers: std::collections::BTreeSet<(
        String,
        String,
        crate::content::ProjectV2ServiceOfferDirection,
    )>,
    // D1103: confirmation and retained receipt intent use this existing session owner.
    pub vocation: Option<host::NpcVocationConversation>,
    pub bank: Option<PendingBank>,
    pub guild_bank: Option<guild_bank::Pending>,
    pub bank_amount: Option<bank_dialogue::AmountPrompt>,
    pub robbery: Option<crate::durability::world_event::bank_robbery::RecognizedBag>,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_robbery_after_commit: Option<u64>,
    pub exchange: Option<coin_exchange::Pending>,
    pub benevola: Option<benevola::Pending>,
    pub yeo: Option<yeo::Pending>,
    #[cfg(any(test, feature = "test-support"))]
    pub yeo_last_request: Option<crate::durability::npc_trade::NpcTradeRequest>,
    pub grizzly: grizzly::Conversation,
    pub premium: Option<premium_purchase::PendingPurchase>,
    pub marriage: Option<marriage::Pending>,
    pub monk: Option<monk::Pending>,
    pub viola: Option<viola::Pending>,
    pub seasonal: Option<seasonal::Pending>,
    pub world_contribution: Option<world_contributions::Pending>,
    pub carried_demand: Option<carried_demand::Pending>,
    pub quest_dialogue: quest_dialogue::State,
    pub catalogue: Option<catalogue::Pending>,
    pub delayed_end: Option<catalogue::DelayedEnd>,
    pub endgame: Option<endgame::Pending>,
    pub classic: Option<classic_quests::Pending>,
    pub liquid_black: Option<liquid_black::State>,
    pub threatened_dreams: Option<threatened_dreams::Pending>,
    pub hireling: Option<hireling_services::State>,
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
    pub jimmy_assassins: Mutex<Vec<ExactActorRef>>,
    pub sessions: Mutex<HashMap<GameSessionId, SessionNpc>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_callback_rows:
        std::sync::OnceLock<Vec<oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_offer_rows: std::sync::OnceLock<Vec<reward_callbacks::Offer>>,
    #[cfg(any(test, feature = "test-support"))]
    pub test_rashid_utc_ms: std::sync::atomic::AtomicI64,
}

impl NpcConversations {
    pub fn schedule_now(&self) -> Option<i64> {
        #[cfg(any(test, feature = "test-support"))]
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
    pub fn dawnport_choice(&self, session: GameSessionId) -> Option<host::ConfirmedNpcVocation> {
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
        request: host::RetainedNpcVocation,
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
    pub fn quest_dialogue_pending(&self, session: GameSessionId) -> Option<bool> {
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

    pub fn reply_with_state(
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
    pub fn close_window(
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

    pub fn rate_refusal(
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
    pub fn talk_admitted(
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
                outcome = Self::bank_reply(
                    intent,
                    "Sorry, but you do not belong to my exclusive customers. I have to make sure that I can trust in the quality of your wares.".into(),
                );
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
    pub fn hireling_quote(&self, session: GameSessionId, npc: EntityRef) -> bool {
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
    pub fn packed_quote_limits(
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn talk(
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

    pub fn converse(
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
        if Some(npc.key.as_str()) == Some(host::DAWNPORT_CHOICE_NPC) {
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
            return host::dawnport_choice_dialogue(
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

/// Ends the conversation of `session` when the intent named the NPC it was held with; returns the
/// closing payload then.
pub fn end(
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

// A method that calls one of the same name calls the inherent one.
