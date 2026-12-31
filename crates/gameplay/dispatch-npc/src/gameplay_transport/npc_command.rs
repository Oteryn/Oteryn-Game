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

use crate::gameplay_transport::npc_command::dialogue::services::TEXT as LINES;
use oteryn_gameplay_entities::rashid_schedule::RASHID_NPC_KEY;
use oteryn_gameplay_npc::bank_npc::LINES as BANK_LINES;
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
use super::npc_talk::asks_to_trade;
use crate::chat::ChatText;
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::bank::BankCoinFacts;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use host::{ChatRuntime, NpcCommands, NpcHost};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::{
    A_SWEATY_CYCLOPS, AMBASSADOR_MANOP, CAPTAIN_TIBERIUS, CAPTAIN_WAVERIDER, CLEDWYN,
    DEFAULT_BACKPACK, ENPA_DEIA_PEMA, GNOME_TROOPER, JORGE, LUCIUS, RAPANAIO_BOAT,
    RAPANAIO_ISLE_OF_EVIL, RASCALIO, VIOLA, VIOLA_ITEM, dialogue,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::{
    npc_read_attempt, progression_read_error, travel_failure_kind,
};
pub use oteryn_gameplay_npc::npc_command::{NpcContinuity, NpcTalkOutcome, NpcUpdate};

#[derive(Debug)]
pub enum NpcReadRefusal {
    Stale,
    Unavailable,
    Durability(crate::durability::DurabilityError),
}

impl NpcReadRefusal {
    pub fn reply(
        self,
        intent: &NpcTalkIntent,
        _command: host::UseCommand,
        stage: &'static str,
    ) -> NpcTalkOutcome {
        use crate::durability::DurabilityError;
        if let Self::Durability(ref error) = self {
            host::operator_event(&format!(
                "event=session_durability_failed stage={stage} kind={}",
                host::durability_failure_kind(error)
            ));
        } else if matches!(self, Self::Unavailable) {
            host::operator_event(&format!("event=npc_talk_unverified stage={stage}"));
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

/// The answer to a talk that ends without a line, and where it ended.
#[track_caller]
pub fn refused_talk() -> NpcTalkOutcome {
    let site = std::panic::Location::caller();
    host::operator_event(&format!(
        "event=npc_talk_refused at={}:{}",
        site.file(),
        site.line()
    ));
    NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
}

/// The holder was refused, so this talk sent nothing. `restore` puts back what the attempt
/// took from the conversation, and the player may say the same word again.
fn busy<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    command: host::UseCommand,
    intent: &NpcTalkIntent,
    error: crate::durability::DurabilityError,
    stage: &'static str,
    restore: impl FnOnce(&mut SessionNpc),
) -> NpcTalkOutcome {
    if let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock()
        && let Some(state) = sessions.get_mut(&command.game_session_id)
    {
        restore(state);
    }
    NpcReadRefusal::Durability(error).reply(intent, command, stage)
}

/// The facts a conversation answers from, each as of one snapshot and beside the Channel's shared
/// holder when the root has read connections. They decide nothing: a purchase or a hand-in proves
/// the session, the revision and the backpack again under its own locks.
pub async fn read_npc_quest_fence<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    command: host::UseCommand,
    budget: &host::AdmissionRetryBudget<'_>,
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

pub async fn observe_npc_backpack<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    character: crate::domain::CharacterId,
    budget: &host::AdmissionRetryBudget<'_>,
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
    budget: &host::AdmissionRetryBudget<'_>,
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

pub async fn read_npc_progression<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    character: crate::domain::CharacterId,
    budget: &host::AdmissionRetryBudget<'_>,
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

mod bank_balance;
mod bank_dialogue;
mod bank_robbery;
#[path = "benevola.rs"]
mod benevola;
mod cake_brutus;
mod carried_demand;
pub mod catalogue;
mod catalogue_track_mutation;
mod classic_quests;
mod coin_exchange;
pub use coin_exchange::resume as resume_coin_exchange;
mod dark_trails;
mod dialogue_snapshot;
pub use dialogue_snapshot::UnissuedTalkRefusal;
mod endgame;
mod fire_feathered;
mod greeting_access;
pub(super) mod greeting_dismissal;
mod greeting_encounter;
mod greeting_penalty;
mod grizzly;
mod grizzly_shop;
mod guide_status;
mod guild_bank;
mod healing;
mod hero_of_bounac;
#[path = "hireling_services.rs"]
pub mod hireling_services;
mod hive_shared;
#[path = "npc_command/host.rs"]
pub mod host;
mod isle_of_evil;
pub mod jimmy;
mod liquid_black;
pub mod local_greeting;
mod magic_effects;
mod marriage;
mod monk;
mod mordecai_shop;
mod npc_item_exchanges;
mod planegazer_finale;
mod premium_purchase;
mod quest_dialogue;
mod quest_reminders;
mod quest_shop;
pub(super) use quest_shop::refresh_conditional_prices;
mod rathleton;
pub mod reward_callbacks;
#[path = "npc_command/vintage.rs"]
mod vintage;
pub use reward_callbacks::validate_quest_reward_offers;
mod reward_dismissal;
mod reward_facts;
mod seasonal;
pub mod service_context;
mod session_transfer;
mod shared_seasons;
mod stag_beaks;
mod threatened_dreams;
mod viola;
mod world_contributions;
mod world_news;
mod wrath_sleeping_dragon;
#[path = "yeo.rs"]
mod yeo;
pub use premium_purchase::resume_npc_talk;

#[cfg(test)]
use oteryn_gameplay_npc::npc_command::project_offers;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_npc::npc_command::projected;
pub use oteryn_gameplay_npc::npc_command::{NpcTradeOffer, NpcTradeRefusal};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static BANK_CONFIRMATION_ENQUEUE: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub static BANK_CONFIRMATION_SETTLE: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub static ROBBERY_DIALOGUE_OBSERVED: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub static PREMIUM_PURCHASE_READS: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static PREMIUM_PURCHASE_COMMIT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static VIOLA_CONFIRMATION_FENCE: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static BANK_ENQUEUE_ACK_LOST: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

/// Whether the serve loop reserved this talk and dispatches it for the first time.
fn first_dispatch<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    command: host::UseCommand,
) -> bool {
    crate::foundation::CommandId::new(command.command_id).is_ok_and(|id| {
        admission
            .host
            .commands()
            .first_dispatch(CommandRef::new(command.game_session_id, id))
    })
}

/// The level the Channel holds for this live Character. `None` sends the caller to the row.
fn held_level<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<u32> {
    admission
        .host
        .spell_states()
        .try_lock()
        .ok()?
        .get(runtime, actor, session)
        .map(|state| state.character_facts().level)
}

/// Command 7 Bank integration: native retained command first, then the current NPC owner's
/// conversation, and finally the native settlement owner.
pub async fn npc_bank_talk<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
    intent: NpcTalkIntent,
    received_at: SemanticTimeMicros,
) -> NpcTalkOutcome {
    use super::bank_npc::{self, BankNpcError, BankNpcIntent};
    use crate::durability::bank::{BankError, BankNpcSource};
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_npc::bank_npc::BankAmountKind;
    async fn retry_bank_holder<T>(
        retry: &host::AdmissionRetryBudget<'_>,
        mut step: impl AsyncFnMut() -> Result<T, BankError>,
    ) -> Result<T, BankError> {
        loop {
            match crate::durability::with_holder_deadline(retry.deadline, step()).await {
                Err(BankError::Unavailable(error)) if holder_refused(&error) => {
                    if !retry
                        .retries_unavailable(host::AdmissionRefusal::Unavailable)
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
    let conversations = admission.host.npc_conversations();
    // Reconciliation has precedence. Fresh talk spends its allowance at receipt time,
    // before any advisory inventory or appearance read.
    if let Some(refusal) = conversations.rate_refusal(admission.host.chat(), session, received_at) {
        conversations.cancel_bank(session);
        bank_robbery::clear(admission, session);
        return refusal;
    }
    if !greeting_access::allowed(admission, actor, session, &intent).await {
        return NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    }
    let amount_prompt = conversations.take_bank_amount(session);
    let yes = intent.text.trim_matches(' ').eq_ignore_ascii_case("yes");
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
    };
    let rejected = crate::gameplay_transport::npc_command::refused_talk;
    let reply = |text| NpcConversations::bank_reply(&intent, text);
    let reference = CommandId::new(command.command_id)
        .ok()
        .map(|id| CommandRef::new(session, id));
    let mut _trade_permit = if intent.text.to_ascii_lowercase().contains("yes") {
        let Some(permit) = admission.host.optional_spell_lane_permit().await else {
            // The lane's retained work belongs to an earlier operation. This NPC
            // command has attempted no mutation and has no retained invocation yet.
            return rejected();
        };
        if !admission.host.trade_physical_service(session) {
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
    let guide_reply = fire_feathered::guide::reply(admission, &intent).await;
    let hive_scent_open = hive_shared::scent_offer_open(admission, actor, command, &intent).await;
    let mut runtime = admission.runtime.lock().await;
    let points = admission
        .host
        .quest_sessions()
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
        .host
        .npc_conversations()
        .refresh_grizzly_shop_context(session, points, grizzly_shop::admitted_items(native));
    admission
        .host
        .npc_conversations()
        .refresh_quest_shop_context(
            session,
            quest_shop::eligible_items(admission, session, native, blank_scroll_available),
        );
    use oteryn_gameplay_quests::quest::reward_callbacks as rewards;
    if service_context::npc_in_talk_range(&runtime, actor, session, intent.npc_actor)
        .is_some_and(|npc| !quest_shop::service_open(admission, session, &npc.key, &intent.text))
    {
        conversations.cancel_bank(session);
        return rejected();
    }
    let parcel_site =
        service_context::npc_in_talk_range(&runtime, actor, session, intent.npc_actor)
            .filter(|npc| {
                npc.key == GNOME_TROOPER
                    && admission.host.chat().engaged(session) != Some(npc.actor)
                    && admission
                        .host
                        .chat()
                        .npc_talk()
                        .and_then(|book| book.get(&npc.key))
                        .is_some_and(|entry| entry.matches_greeting(&intent.text))
            })
            .and_then(|npc| {
                rewards::parcel_outpost(npc.position.x, npc.position.y, npc.position.floor)
            });
    if let Some(site) = parcel_site {
        let eligible = admission
            .host
            .quest_sessions()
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
    if greeting_penalty::matches(admission, &runtime, actor, command, &intent).is_some() {
        drop(runtime);
        return greeting_penalty::apply(admission, actor, command, &intent).await;
    }
    let mut ordinary = conversations.talk_admitted(
        admission.host.chat(),
        &runtime,
        actor,
        session,
        &intent,
        host::pinned_index(&runtime, admission.active_generation),
        || {
            let Ok(Some(rule)) = crate::content::npc_catalogue::quest_access::rule(RASHID_NPC_KEY)
            else {
                return false;
            };
            admission
                .host
                .quest_sessions()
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
        admission.host.npc_conversations().cancel_bank(session);
        return ordinary;
    }
    if oteryn_gameplay_npc::greeting::words(&intent.text)
        .iter()
        .any(|word| matches!(word.as_str(), "hi" | "hello" | "hail"))
        && let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock()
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
        .current_npc(admission.host.chat(), &runtime, actor, session, &intent)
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
        #[cfg(any(test, feature = "test-support"))]
        if robbery.is_some()
            && let Ok((observed, displaced)) = ROBBERY_DIALOGUE_OBSERVED.try_with(Clone::clone)
        {
            observed.notify_one();
            displaced.notified().await;
        }
        runtime = admission.runtime.lock().await;
        // The robbery lookup ran without the runtime lock. Qualify the reply
        // again before publishing its Open state.
        if conversations.current_npc(admission.host.chat(), &runtime, actor, session, &intent)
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
    if let Some(context) =
        conversations.current_npc(admission.host.chat(), &runtime, actor, session, &intent)
        && let Some(question) = world_news::question(&context.2, &intent.text)
    {
        drop(runtime);
        let reply = world_news::reply(admission, command, question).await;
        runtime = admission.runtime.lock().await;
        if conversations.current_npc(admission.host.chat(), &runtime, actor, session, &intent)
            != Some(context)
        {
            return rejected();
        }
        match reply {
            Ok(Some(lines)) => {
                ordinary.conversation = Some(NpcConversation {
                    open: Some((intent.npc_actor, NpcConversationState::Open)),
                    lines,
                });
                return ordinary;
            }
            Ok(None) => {}
            Err(()) => return rejected(),
        }
    }
    // A live route quote owns its answer before any quest adapter runs.
    // The paid owner repeats this exact scope and expiry check.
    if admission
        .host
        .npc_conversations()
        .current_npc(admission.host.chat(), &runtime, actor, session, &intent)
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
        .host
        .npc_conversations()
        .current_npc(admission.host.chat(), &runtime, actor, session, &intent)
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
            let Some(permit) = admission.host.optional_spell_lane_permit().await else {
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
        conversations.current_npc(admission.host.chat(), &runtime, actor, session, &intent);
    if let Some((_, _, npc)) = &context
        && npc == A_SWEATY_CYCLOPS
        && reward_callbacks::Offer::cyclops_service_message(&intent.text)
        && admission
            .host
            .chat()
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
            .host
            .chat()
            .npc_talk()
            .and_then(|book| book.get(jimmy::npc()))
            .is_some_and(|entry| entry.matches_greeting(&intent.text))
    {
        drop(runtime);
        let states;
        (runtime, states) =
            host::lock_runtime_and_spell_states(&admission.runtime, admission.host.spell_states())
                .await;
        if states.is_dead(actor)
            || conversations.current_npc(admission.host.chat(), &runtime, actor, session, &intent)
                != context
        {
            return crate::gameplay_transport::npc_command::refused_talk();
        }
        if let Some(remaining) = admission
            .host
            .quest_sessions()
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
    if let Some((_, _, npc)) = &context
        && let Some(line) = quest_reminders::reply(admission, session, npc, &intent.text)
    {
        return NpcConversations::bank_reply(&intent, line);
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
            match host::AdmissionRetryBudget::for_command(admission.root)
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
                .host
                .spell_states()
                .try_lock()
                .map_or(true, |states| states.is_dead(actor))
        {
            return rejected();
        }
        if admission.host.npc_conversations().current_npc(
            admission.host.chat(),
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
        return reward_dismissal::apply(admission, actor, command, intent, step).await;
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
    if let Some(step) =
        fire_feathered::prepare(admission, actor, command, &intent, &runtime, guide_reply)
    {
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
    if let Some(step) = guide_status::prepare(admission, actor, command, &intent, &runtime) {
        drop(runtime);
        drop(_trade_permit);
        return guide_status::answer(admission, actor, command, intent, step).await;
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
                .host
                .npc_conversations()
                .current_npc(admission.host.chat(), &runtime, actor, session, &intent)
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
        return reward_dismissal::apply(admission, actor, command, intent, step).await;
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
        .host
        .npc_conversations()
        .current_bank(admission.host.chat(), &runtime, actor, session, &intent)
    else {
        admission.host.npc_conversations().cancel_bank(session);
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
                if _trade_permit.is_none() || !admission.host.trade_physical_service(session) {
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
    let pending = admission.host.npc_conversations().take_bank(session);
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
            admission.host.owner_now().get() / 1000,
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
        let ingress = admission.host.commands();
        admission
            .host
            .mark_house_command(reference, fence, host::HouseCommandReceipt::Bank);
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            ingress.set_use_receipt(reference, Some(host::UseReceipt::BankTalk));
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok((entered, resume)) = BANK_CONFIRMATION_ENQUEUE.try_with(Clone::clone) {
            entered.notify_one();
            resume.notified().await;
        }
        let enqueue_retry = host::AdmissionRetryBudget::for_command(admission.root);
        // Only a refused holder checkout proves that an enqueue attempt sent nothing.
        let maybe_sent = std::sync::atomic::AtomicBool::new(false);
        let (bank_permit, unanswered) = match retry_bank_holder(&enqueue_retry, async || {
            let permit = match _trade_permit.take() {
                Some(permit) => permit,
                None => admission.host.queued_spell_lane().await?,
            };
            if !admission.host.trade_physical_service(session) {
                return Err(BankError::AuthorityRejected);
            }
            let enqueue = admission.root.enqueue_npc_bank(
                admission.character,
                admission.holder,
                fence,
                source.clone(),
                request.clone(),
            );
            #[cfg(any(test, feature = "test-support"))]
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
                ingress.record_write(reference, host::WriteState::IssuedUnknown);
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
                ingress.record_write(reference, host::WriteState::IssuedUnknown);
                (None, Some(error))
            }
            Err(BankError::Unavailable(error)) => {
                if matches!(
                    error,
                    crate::durability::DurabilityError::CommitOutcomeUnknown
                ) {
                    ingress.record_write(reference, host::WriteState::IssuedUnknown);
                }
                return unknown();
            }
            Err(BankError::Suspended) => {
                let runtime = admission.runtime.lock().await;
                if conversations.current_bank(
                    admission.host.chat(),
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
            host::record_unresolved();
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok((entered, resume)) = BANK_CONFIRMATION_SETTLE.try_with(Clone::clone) {
            entered.notify_one();
            resume.notified().await;
        }
        // The accepted confirmation owns the operation. Keep its lane through settlement
        // and give the settlement pass its own checkout budget.
        let settlement = async || {
            let settle_retry = host::AdmissionRetryBudget::for_command(admission.root);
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
            host::with_fresh_command_window(settlement()).await
        } else {
            settlement().await
        };
        if matches!(&settled, Err(BankError::Unavailable(error)) if holder_refused(error)) {
            // Only the holder is missing, so the session does not have to end. Wait as long as
            // a reconnect would, without the Channel's lane, which a reconnect does not take.
            drop(bank_permit);
            settled =
                host::with_fresh_window(crate::durability::ROOT_RECOVERY_WINDOW, settlement())
                    .await;
        }
        if matches!(&settled, Ok(None))
            && let Some(error) = unanswered
        {
            return NpcReadRefusal::Durability(error).reply(&intent, command, "bank_enqueue");
        }
        return match settled {
            Ok(Some(completion)) => {
                follow_bank_visit(admission, actor, reference, &npc_key, &completion).await;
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
        admission.host.owner_now().get() / 1000,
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
                BankAmountKind::Withdraw => BANK_LINES.insufficient_balance.into(),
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
    let read_retry = host::AdmissionRetryBudget::for_command(admission.root);
    let coins = if let Some((gold, platinum, crystal)) = coins {
        let Some(native) = admission
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return rejected();
        };
        // The confirmed operation proves the backpack again under its own locks.
        match observe_npc_backpack(admission, fence.character_id, &read_retry).await {
            Ok(Some(current)) => {
                match host::generation_item_facts(native, &current.backpack.definition) {
                    Ok(backpack) => Some(BankCoinFacts {
                        gold,
                        platinum,
                        crystal,
                        backpack,
                    }),
                    Err(_) => return rejected(),
                }
            }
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
    if admission.host.npc_conversations().current_bank(
        admission.host.chat(),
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
        return reply(BANK_LINES.junior_account.into());
    }
    if let BankNpcIntent::Transfer { amount, .. } = &parsed
        && *amount > preview.balance
    {
        return reply(BANK_LINES.insufficient_balance.into());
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
                    opened_ms: admission.host.owner_now().get() / 1000,
                },
            );
        }
        BankNpcIntent::Deposit(amount) => BankNpcOperation::Deposit(amount),
        BankNpcIntent::DepositAll if preview.eligible_coins > 0 => {
            BankNpcOperation::Deposit(preview.eligible_coins)
        }
        BankNpcIntent::DepositAll => {
            return reply(BANK_LINES.insufficient_coins.into());
        }
        BankNpcIntent::Withdraw(amount) => BankNpcOperation::Withdraw(amount),
        BankNpcIntent::Transfer { amount, .. } => {
            let Some((recipient, name)) = preview.recipient else {
                return reply(BANK_LINES.unknown_recipient.into());
            };
            BankNpcOperation::Transfer {
                amount,
                recipient,
                name,
            }
        }
    };
    if !matches!(operation, BankNpcOperation::Transfer { .. }) && coins.is_none() {
        return reply(BANK_LINES.no_room.into());
    }
    let line = operation.prompt();
    let Ok(confirmation) =
        BankConfirmation::new(operation, context, admission.host.owner_now().get() / 1000)
    else {
        return rejected();
    };
    if !admission.host.npc_conversations().prompt_bank(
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

impl<H: host::NpcHost> host::NpcOwner<'_, '_, '_, '_, H> {
    pub async fn prepare_quest_npc_resume(&self, admitted: &host::AdmittedSession) -> bool {
        use crate::durability::quest_state::QuestCause;
        let pending = match self.host.npc_conversations().sessions.lock() {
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
            || !self.host.commands().reconcilable(original)
        {
            return false;
        }
        let Some(actor) = admitted.runtime_actor else {
            return false;
        };
        let command = host::UseCommand {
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

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static DROP_QUEST_NPC_ACK: CommandRef;
    pub static LOST_QUEST_NPC_READ_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(any(test, feature = "test-support"))]
fn drops_quest_npc_ack(command: host::UseCommand) -> bool {
    DROP_QUEST_NPC_ACK
        .try_with(|original| {
            original.game_session_id() == command.game_session_id
                && original.command_id().get() == command.command_id
        })
        .unwrap_or(false)
}

async fn lock_lost_quest_npc_after_read<'a, H: NpcHost>(
    admission: &'a host::NpcOwner<'_, '_, '_, '_, H>,
) -> tokio::sync::MutexGuard<'a, ChannelRuntimeV1> {
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(barrier) = LOST_QUEST_NPC_READ_BARRIER.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    admission.runtime.lock().await
}

/// A reconnect classifies the original receipt without reopening the old NPC conversation.
/// After the read, prove that this exact lost actor, generation and retained command still own
/// recovery. Release only that pending state and let the caller publish while holding runtime.
fn complete_lost_quest_npc<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    command: host::UseCommand,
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
    let still_lost = admission.host.lost().lock().is_ok_and(|lost| {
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
        || admission.host.trade_transitioning(session)
    {
        return false;
    }
    let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock() else {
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

fn complete_quest_npc_ingress<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    original: CommandRef,
    committed: bool,
) -> bool {
    let disposition = if committed {
        NpcIntentDisposition::Ok
    } else {
        NpcIntentDisposition::Rejected
    };
    admission
        .host
        .commands()
        .complete_npc(original, disposition)
        .is_some()
}

pub async fn resume_bank_talk<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
) -> Option<NpcTalkOutcome> {
    settle_bank_talk(admission, actor, command, None).await
}

pub async fn recover_bank_talk<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
    original: &NpcTalkIntent,
) -> Option<NpcTalkOutcome> {
    settle_bank_talk(admission, actor, command, Some(original.npc_actor)).await
}

async fn settle_bank_talk<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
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
            .or_else(|| {
                original_npc.map(|_| crate::gameplay_transport::npc_command::refused_talk())
            }),
        Ok(Some(completion)) => {
            let intent = NpcTalkIntent {
                npc_actor: EntityRef {
                    identity: completion.npc_identity,
                    generation: completion.npc_generation,
                },
                text: String::new(),
            };
            let npc = {
                let runtime = admission.runtime.lock().await;
                admission.host.npc_conversations().current_npc(
                    admission.host.chat(),
                    &runtime,
                    actor,
                    command.game_session_id,
                    &intent,
                )
            };
            if let Some((_, _, npc)) = npc {
                follow_bank_visit(admission, actor, reference, &npc, &completion).await;
            }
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
                .host
                .npc_conversations()
                .current_npc(
                    admission.host.chat(),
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
    command: &host::UseCommand,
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

pub fn bank_request(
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
/// The balance move of a settled bank command. A refused one moved nothing.
fn balance_move(
    kind: crate::durability::bank::BankOperationKind,
    result: crate::durability::bank::BankResult,
) -> Option<oteryn_gameplay_quests::quest::quest_scripts::BalanceMove> {
    use crate::durability::bank::{BankOperationKind, BankResult};
    use oteryn_gameplay_quests::quest::quest_scripts::BalanceMove;
    (result == BankResult::Ok).then_some(match kind {
        BankOperationKind::Deposit => BalanceMove::Raised,
        BankOperationKind::Withdraw | BankOperationKind::Transfer => BalanceMove::Lowered,
    })
}

/// Starts the quest scripts of the banker. A replayed settlement starts them too, because the
/// first answer may be lost: a credit is bound to the command and lands once.
async fn follow_bank_visit<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: crate::foundation::CommandRef,
    npc: &str,
    completion: &crate::durability::bank::BankNpcCompletion,
) {
    use crate::durability::bank::BankOperationOutcome;
    let (BankOperationOutcome::Committed(record) | BankOperationOutcome::Replayed(record)) =
        &completion.outcome;
    if let Some(balance) = balance_move(record.kind, record.result) {
        let visit = (npc, balance);
        Box::pin(admission.host.run_bank_scripts(visit, actor, command)).await;
    }
}

async fn completed_bank_talk<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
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
        .host
        .npc_conversations()
        .current_bank(admission.host.chat(), &runtime, actor, session, intent)
        .is_none()
        && let Some(conversation) = reply.conversation.as_mut()
    {
        conversation.open = None;
    }
    reply
}
pub fn bank_suspension_line(npc_key: &str) -> String {
    bank_robbery::clue(npc_key).into()
}

pub fn bank_completion_reply(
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

#[cfg(test)]
use crate::content::{ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection};
#[cfg(test)]
use oteryn_protocol_oteryn::npc_service::{NpcOffer, NpcTradeSide};

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
#[path = "npc_command_tests.rs"]
mod tests;

#[cfg(test)]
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
        let unfenced = super::host::UseCommand {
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
            retained_bank_key(&super::host::UseCommand {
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
        let (current, reference) = retained_bank_key(&super::host::UseCommand {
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
            oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_capacity(0x71, 3);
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

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::{
    NpcConversations, PendingBank,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::{
    SessionNpc, TradeWindowSelection,
};

#[cfg(test)]
#[path = "../../../../../apps/game-server/tests/private/dawnport_native_npc_choice.rs"]
mod dawnport_native_npc_choice;
