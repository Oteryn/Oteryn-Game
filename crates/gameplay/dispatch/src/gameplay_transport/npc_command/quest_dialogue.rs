//! Shared dialogue executor for existing QuestState transitions only.
//! Selection does not grant inventory, appearance, currency, or reward authority.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::{
    CommittedQuestTransition, QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::QuestRefusal;
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) type Context = (u64, u64, String);

/// The donor NPC's one topic and optional held configuration identity. A named
/// Lua talkState uses `value`; numeric NpcHandler topics use `number`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Topic {
    pub number: u16,
    pub value: Option<String>,
}

impl From<u16> for Topic {
    fn from(number: u16) -> Self {
        Self {
            number,
            value: None,
        }
    }
}

pub(super) struct Choice {
    pub transition: Option<String>,
    pub next_topic: Option<Topic>,
    pub reply: Vec<String>,
}

#[derive(Default)]
pub(super) struct State {
    context: Option<Context>,
    topic: Topic,
    // A failed offer does not advance the topic, but still owns its confirmation.
    pub(super) reward_request: Option<Context>,
    pending: Option<Pending>,
    undelivered_replies: BTreeMap<u64, RetainedReply>,
    #[cfg(test)]
    interrupt_after_commit: Option<u64>,
}

/// Where the dialogue of one session stands, without the replies still owed to the client.
#[derive(Clone, Default)]
pub(super) struct Progress {
    context: Option<Context>,
    topic: Topic,
    reward_request: Option<Context>,
    pending: Option<Pending>,
}

impl State {
    pub(super) fn progress(&self) -> Progress {
        Progress {
            context: self.context.clone(),
            topic: self.topic.clone(),
            reward_request: self.reward_request.clone(),
            pending: self.pending.clone(),
        }
    }

    pub(super) fn return_to(&mut self, progress: Progress) {
        self.context = progress.context;
        self.topic = progress.topic;
        self.reward_request = progress.reward_request;
        self.pending = progress.pending;
    }
}

struct RetainedReply {
    lines: Vec<String>,
    sent_at: Option<u64>,
    render_player_name: bool,
}

impl NpcConversations {
    pub(in crate::gameplay_transport) fn local_greeting_pending(
        &self,
        session: GameSessionId,
        command: u64,
    ) -> bool {
        self.sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|state| state.quest_dialogue.pending.as_ref())
                .is_some_and(|pending| {
                    pending.local_chat
                        && matches!(
                            pending.request.cause,
                            QuestCause::Command(original) if original.command_id().get() == command
                        )
                })
        })
    }

    pub(in crate::gameplay_transport) fn record_reply_sequence(
        &self,
        session: GameSessionId,
        command: u64,
        sequence: u64,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(reply) = sessions
                .get_mut(&session)
                .and_then(|s| s.quest_dialogue.undelivered_replies.get_mut(&command))
        {
            reply.sent_at = Some(sequence);
        }
    }

    pub(in crate::gameplay_transport) fn acknowledge_replies(
        &self,
        session: GameSessionId,
        applied: u64,
        resuming: bool,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.quest_dialogue.undelivered_replies.retain(|_, reply| {
                if reply.sent_at.is_some_and(|sequence| sequence <= applied) {
                    return false;
                }
                if resuming {
                    reply.sent_at = None;
                }
                true
            });
        }
    }

    pub(in crate::gameplay_transport) fn retain_recovered_bank_lines(
        &self,
        command: crate::foundation::CommandRef,
        lines: Vec<String>,
    ) -> Option<()> {
        if !lines.is_empty() {
            self.sessions
                .lock()
                .ok()?
                .entry(command.game_session_id())
                .or_default()
                .quest_dialogue
                .undelivered_replies
                .entry(command.command_id().get())
                .or_insert(RetainedReply {
                    lines,
                    sent_at: None,
                    render_player_name: false,
                });
        }
        Some(())
    }

    pub(in crate::gameplay_transport) fn recovered_reply_lines(
        &self,
        session: GameSessionId,
    ) -> Option<(u64, Vec<String>, bool)> {
        self.sessions.lock().ok().and_then(|sessions| {
            sessions
                .get(&session)
                .and_then(|s| {
                    s.quest_dialogue
                        .undelivered_replies
                        .iter()
                        .find(|(_, reply)| reply.sent_at.is_none())
                })
                .map(|(&command, reply)| (command, reply.lines.clone(), reply.render_player_name))
        })
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn quest_lines_delivered(
        &self,
        session: GameSessionId,
        command: u64,
    ) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.quest_dialogue.undelivered_replies.remove(&command);
        }
    }
}

#[cfg(test)]
impl NpcConversations {
    pub(in crate::gameplay_transport) fn fixture_quest_topic(
        &self,
        session: GameSessionId,
    ) -> Result<u16, String> {
        self.fixture_optional_quest_topic(session)?
            .ok_or_else(|| "session".into())
    }

    pub(in crate::gameplay_transport) fn fixture_optional_quest_topic(
        &self,
        session: GameSessionId,
    ) -> Result<Option<u16>, String> {
        let sessions = self.sessions.lock().map_err(|_| "sessions")?;
        Ok(sessions
            .get(&session)
            .map(|state| state.quest_dialogue.topic.number))
    }

    pub(in crate::gameplay_transport) fn fixture_interrupt_quest_dialogue_commit(
        &self,
        session: GameSessionId,
        command: u64,
    ) -> Result<(), String> {
        let mut sessions = self.sessions.lock().map_err(|_| "sessions")?;
        let state = &mut sessions.entry(session).or_default().quest_dialogue;
        if command == 0 || state.interrupt_after_commit.is_some() {
            return Err("fault already armed or invalid command".into());
        }
        state.interrupt_after_commit = Some(command);
        Ok(())
    }
}

impl State {
    pub(super) fn has_pending_value(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn retire_for_source(&mut self, context: &Context) -> bool {
        if self.has_pending_value() {
            return false;
        }
        // Retire this conversation's quote, never another NPC/generation's.
        if self.context.as_ref() == Some(context) || self.reward_request.as_ref() == Some(context) {
            self.restart_topic();
        }
        true
    }

    pub(super) fn restart_topic(&mut self) {
        // An unresolved writer retains its confirmation until reconciliation.
        if self.pending.is_none() {
            self.context = None;
            self.topic = Topic::default();
            self.reward_request = None;
        }
    }

    pub(super) fn topic(&self, context: &Context) -> Topic {
        if self.context.as_ref() == Some(context) {
            self.topic.clone()
        } else {
            Topic::default()
        }
    }

    fn apply_topic(&mut self, context: Context, next: Option<Topic>) {
        let previous = self.topic(&context);
        self.context = Some(context);
        self.topic = next.unwrap_or(previous);
        if self.topic == Topic::default() {
            self.reward_request = None;
        }
    }
}

pub(super) struct Step {
    pub(super) local_chat: bool,
    pub(super) selected_fish: Option<[u8; 16]>,
    context: Context,
    topic: Topic,
    next_topic: Option<Topic>,
    clear_topic_before_transition: bool,
    transition: Option<String>,
    reply: Vec<String>,
    failure_reply: Vec<String>,
    failure_topic: Option<u16>,
    refused: bool,
    open_shop: bool,
    clear_topic_on_refusal: bool,
}

impl Step {
    pub(super) fn retire_offer_on_topic_exit(mut self, offer: &str) -> Self {
        if self.topic.value.as_deref() == Some(offer)
            && self
                .next_topic
                .as_ref()
                .is_none_or(|next| next == &Topic::default())
        {
            self.next_topic = Some(Topic::default());
            self.clear_topic_before_transition = true;
        }
        self
    }

    pub(super) fn append_reply(&mut self, lines: &[&str]) {
        self.reply
            .extend(lines.iter().map(|line| (*line).to_owned()));
        if !self.failure_reply.is_empty() {
            self.failure_reply
                .extend(lines.iter().map(|line| (*line).to_owned()));
        }
    }

    pub(super) fn with_shop_window(mut self, open_shop: bool) -> Self {
        self.open_shop = open_shop;
        self
    }

    pub(super) fn with_failure_reply(mut self, lines: Vec<String>, topic: Option<u16>) -> Self {
        self.failure_reply = lines;
        self.failure_topic = topic;
        self
    }

    pub(super) fn with_quote_retirement(mut self, clear_on_refusal: bool) -> Self {
        self.clear_topic_on_refusal = clear_on_refusal;
        self
    }
    pub(super) fn with_refusal(mut self, refused: bool) -> Self {
        self.refused = refused;
        self
    }
}

#[derive(Clone)]
struct Pending {
    local_chat: bool,
    actor: ExactActorRef,
    character: CharacterId,
    request: QuestTransitionRequest,
    intent: NpcTalkIntent,
    context: Context,
    next_topic: Option<Topic>,
    failure_topic: Option<u16>,
    clear_topic_on_refusal: bool,
    reply: Vec<String>,
    greeting: Option<Arc<RewardCallback>>,
    weighted: bool,
}

/// Bind a pure, source-backed selector to the actual current conversation.
/// The closure sees one common topic for that NPC/context and the admitted quest copy.
pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    select: impl FnOnce(&Context, &Topic, bool, &BTreeMap<String, i64>) -> Option<Choice>,
) -> Option<Step> {
    let context = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    let (topic, fresh_conversation) = {
        let sessions = admission.states.npc_conversations.sessions.lock().ok()?;
        let state = &sessions.get(&command.game_session_id)?.quest_dialogue;
        if state.pending.is_some() {
            return None;
        }
        (
            state.topic(&context),
            state.context.as_ref() != Some(&context),
        )
    };
    let sessions = admission.states.quest_sessions.lock().ok()?;
    let copy = sessions.get(&command.game_session_id)?.copy.as_ref()?;
    let tracks = copy.read_tracks(admission.quest_catalogue.as_deref()?)?;
    // The first-purchase programme shares Jorge's souvenir menu. Keep its
    // transitions for the replicas it covers and use the donor sale for the
    // two remaining souvenirs, retaining the real topic for the commit fence.
    use oteryn_gameplay_quests::quest::dark_trails::message_contains;
    let donor_topic = Topic::from(101);
    let selection_topic = if context.2 == "oteryn:npc.jorge"
        && topic.number == 1
        && ["love elixir", "chaos critical dice"]
            .iter()
            .any(|name| message_contains(&intent.text, name))
        && !message_contains(&intent.text, "souvenir")
        && !oteryn_gameplay_quests::quest::reward_callbacks::offered_rows(
            admission.quest_catalogue.as_deref()?,
        )
        .ok()?
        .iter()
        .any(|row| {
            row.npc == context.2
                && row.topic == 1
                && row.give.is_some()
                && row
                    .keywords
                    .iter()
                    .any(|name| message_contains(&intent.text, name))
        }) {
        &donor_topic
    } else {
        &topic
    };
    let choice = select(&context, selection_topic, fresh_conversation, &tracks)?;
    Some(Step {
        local_chat: false,
        selected_fish: None,
        context,
        topic,
        next_topic: choice.next_topic,
        clear_topic_before_transition: false,
        transition: choice.transition,
        reply: choice.reply,
        failure_reply: Vec::new(),
        failure_topic: None,
        refused: false,
        open_shop: false,
        clear_topic_on_refusal: false,
    })
}

fn reply(
    chat: &ChatRuntime,
    session: GameSessionId,
    context: &Context,
    intent: &NpcTalkIntent,
    lines: Vec<String>,
) -> NpcTalkOutcome {
    use oteryn_protocol_oteryn::npc_service::{MAX_REPLY_LINE_BYTES, MAX_REPLY_LINES};
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let Some(book) = chat.npc_talk() else {
        return rejected();
    };
    if book.catalogue_revision() != context.0 || lines.len() > MAX_REPLY_LINES {
        return rejected();
    }
    let Some(entry) = book.get(&context.2) else {
        return rejected();
    };
    let Some(lines) = lines
        .into_iter()
        .map(|line| {
            let rendered = entry.render_source_text(&line, &chat.speaker_name(session)?);
            (!rendered.is_empty()
                && rendered.len() <= MAX_REPLY_LINE_BYTES
                && !rendered.chars().any(char::is_control))
            .then_some(line)
        })
        .collect::<Option<Vec<_>>>()
    else {
        return rejected();
    };
    // Validate the expanded wire bounds here, but retain source paragraphs.
    // Main's FreshAdmissionAuthority publication boundary renders exactly once,
    // including replay, so a token inside the customer name remains literal.
    NpcTalkOutcome {
        unknown: false,
        inventory_changed: false,
        disposition: NpcIntentDisposition::Ok,
        conversation: Some(NpcConversation {
            open: Some((intent.npc_actor, NpcConversationState::Open)),
            lines,
        }),
        window: None,
    }
}

fn close_delivered_parcel(
    chat: &ChatRuntime,
    session: GameSessionId,
    context: &Context,
    reply: &mut NpcTalkOutcome,
) {
    if context.2 == "oteryn:npc.gnome_trooper"
        && let Some(conversation) = &mut reply.conversation
        && let Some(npc) = chat.engaged(session)
        && chat.end_engagement(session, npc)
    {
        conversation.open = None;
    }
}

/// A receipt remains successful when its original conversation has ended. Only
/// the current conversation may receive dialogue, including a refusal line.
/// Reconciliation must not reopen an older generation or publish into another
/// NPC's conversation.
fn publish_committed_reply(
    current: Option<Context>,
    expected: &Context,
    rendered: NpcTalkOutcome,
) -> NpcTalkOutcome {
    if current.as_ref() == Some(expected) && rendered.conversation.is_some() {
        rendered
    } else {
        NpcTalkOutcome::only(NpcIntentDisposition::Ok)
    }
}

impl SessionNpc {
    fn publish_quest_topic(&mut self, context: Context, next: Option<Topic>) {
        if next.is_some() {
            // An explicit topic from either dialogue owner supersedes the previous one.
            catalogue::retire_for_quest_dialogue(self, &context);
        }
        self.quest_dialogue.apply_topic(context, next);
    }
}

enum Completion {
    Committed(Option<Vec<String>>),
    Refused,
    KeepTopic,
    RefusedAt(Topic),
    ClearTopic,
}

fn known_refusal(
    reason: Option<QuestRefusal>,
    transition: &str,
    failure_topic: Option<u16>,
    failure_reply: Vec<String>,
) -> (Completion, Vec<String>) {
    // Crystal changes the topic for missing payment or a stage mismatch.
    // Other failures keep the topic, including a stale
    // definition or another rejected write (Crystal a_sweaty_cyclops.lua:196–247,
    // cael.lua:108–133, chavis.lua:83–101).
    if matches!(
        reason,
        Some(QuestRefusal::StageMismatch | QuestRefusal::SourceOfferingMissing)
    ) {
        let completion = if transition.starts_with("oteryn:quest-reward/vampire-hunter-rank-") {
            // Crystal storkus.lua:142–197 closes the rank offer on refusal.
            Completion::ClearTopic
        } else {
            failure_topic.map_or(Completion::Refused, |topic| {
                Completion::RefusedAt(Topic::from(topic))
            })
        };
        if reason == Some(QuestRefusal::SourceOfferingMissing) && failure_reply.is_empty() {
            return (
                completion,
                vec!["You don't have the required items.".into()],
            );
        }
        return (completion, failure_reply);
    }
    if matches!(
        transition,
        "oteryn:quest-reward/drift-watch-start" | "oteryn:quest-reward/drift-watch-report"
    ) {
        let line = match reason {
            Some(QuestRefusal::RewardInventoryFull) => {
                Some("Make some room in your backpack, then speak to me again.")
            }
            Some(QuestRefusal::RewardTooHeavy) => {
                Some("Lighten your load, then speak to me again.")
            }
            _ => None,
        };
        if let Some(line) = line {
            return (Completion::Refused, vec![line.into()]);
        }
    }
    if reason == Some(QuestRefusal::TomeDeliveryCooldown) {
        return (
            Completion::KeepTopic,
            vec!["I am still reading your last tome. I can accept another twenty hours after the last delivery.".into()],
        );
    }
    // Crystal gnomally.lua:154–166 explains a failed delivery and closes this
    // exchange quote. Those lines do not belong to other NPCs.
    if transition.starts_with("oteryn:quest-reward/gnomally-exchange-") {
        let line = match reason {
            Some(QuestRefusal::RewardInventoryFull) => {
                Some("First make sure you have enough space in your inventory.")
            }
            Some(QuestRefusal::RewardTooHeavy) => {
                Some("First make sure you have enough capacity to hold it.")
            }
            _ => None,
        };
        if let Some(line) = line {
            return (Completion::ClearTopic, vec![line.into()]);
        }
    }
    if failure_topic.is_some() {
        (Completion::KeepTopic, Vec::new())
    } else {
        (Completion::Refused, failure_reply)
    }
}

fn recovered_completion(reply: Option<Vec<String>>, failure_topic: Option<u16>) -> Completion {
    if reply.is_some() {
        Completion::Committed(reply)
    } else {
        failure_topic.map_or(Completion::Refused, |topic| {
            Completion::RefusedAt(Topic::from(topic))
        })
    }
}

fn finish(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    completion: Completion,
) {
    if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
        && let Some(pending) = state.quest_dialogue.pending.take()
    {
        let next_topic = match completion {
            Completion::Committed(reply) => {
                let reply = reply.unwrap_or(pending.reply);
                if let QuestCause::Command(original) = pending.request.cause
                    && !reply.is_empty()
                {
                    if pending.local_chat {
                        admission.states.chat.retain_local_greeting(
                            session,
                            original.command_id().get(),
                            reply,
                        );
                    } else {
                        state.quest_dialogue.undelivered_replies.insert(
                            original.command_id().get(),
                            RetainedReply {
                                lines: reply,
                                sent_at: None,
                                render_player_name: true,
                            },
                        );
                    }
                }
                pending.next_topic
            }
            Completion::KeepTopic => return,
            Completion::Refused if !pending.clear_topic_on_refusal => return,
            Completion::ClearTopic | Completion::Refused => Some(Topic::default()),
            Completion::RefusedAt(topic) => {
                state.quest_dialogue.reward_request = None;
                Some(topic)
            }
        };
        state.publish_quest_topic(pending.context, next_topic);
    }
}

pub(super) async fn apply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    mut step: Step,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..rejected()
    };
    if step.context.2 == "oteryn:npc.cledwyn"
        && step.transition.is_none()
        && step.next_topic == Some(Topic::from(3))
    {
        let budget = super::super::AdmissionRetryBudget::for_command(admission.root);
        let outfits = match catalogue::read_appearance(admission, command, &budget).await {
            Ok((outfits, _)) => outfits,
            Err(error) => return error.reply(&intent, command, "cledwyn_appearance"),
        };
        if !outfits.contains_key(&845) && !outfits.contains_key(&846) {
            step.next_topic = None;
            step.reply = vec!["Sorry, friend, but one good turn deserves another. You need to obtain the rift warrior outfit first.".into()];
        }
    }
    // Resolve the admitted customer and existing wire bounds before a topic or
    // durable transition can change. A missing fact never publishes a token.
    let mut rendered = reply(
        &admission.states.chat,
        command.game_session_id,
        &step.context,
        &intent,
        step.reply.clone(),
    );
    if step
        .transition
        .as_ref()
        .is_some_and(|k| k.starts_with("oteryn:quest-reward/"))
    {
        rendered.inventory_changed = true;
    }
    if rendered.disposition != NpcIntentDisposition::Ok {
        return rendered;
    }
    let Some(transition) = step.transition else {
        let (runtime, states) = crate::gameplay_transport::lock_runtime_and_spell_states(
            &admission.runtime,
            &admission.states.spell_states,
        )
        .await;
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, command.game_session_id)
            || admission.states.npc_conversations.current_npc(
                &admission.states.chat,
                &runtime,
                actor,
                command.game_session_id,
                &intent,
            ) != Some(step.context.clone())
        {
            return rejected();
        }
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return rejected();
        };
        let state = sessions.entry(command.game_session_id).or_default();
        if matches!(state.catalogue, Some(catalogue::Pending::Commit { .. })) {
            return unknown();
        }
        if state.quest_dialogue.pending.is_some()
            || state.quest_dialogue.topic(&step.context) != step.topic
        {
            return rejected();
        }
        if step.refused && step.failure_topic.is_some() {
            state.quest_dialogue.reward_request = None;
        }
        state.publish_quest_topic(step.context, step.next_topic);
        drop(sessions);
        if step.refused {
            rendered.disposition = NpcIntentDisposition::Rejected;
        } else if step.open_shop {
            rendered.window = admission.states.npc_conversations.open_window(
                &admission.states.chat,
                &runtime,
                command.game_session_id,
                intent.npc_actor,
                super::super::item_ref_admission::pinned_index(
                    &runtime,
                    admission.active_generation,
                ),
                super::TradeWindowSelection::Ordinary,
            );
        }
        return rendered;
    };
    let (Some(item_fence), Ok(id), Some(catalogue)) = (
        command.item_fence,
        CommandId::new(command.command_id),
        admission.quest_catalogue.as_ref(),
    ) else {
        return rejected();
    };
    let reward_callback =
        oteryn_gameplay_quests::quest::reward_callbacks::resolved_callbacks(catalogue)
            .ok()
            .and_then(|callbacks| callbacks.iter().find(|c| c.key == transition));
    let changes_inventory = reward_callback.is_some_and(|callback| {
        !callback.take.is_empty() || callback.give.is_some() || callback.fee.is_some()
    });
    let trade_permit = if changes_inventory {
        // The offer owner and this writer share the lane, including the commit.
        let Some(permit) = admission.optional_spell_lane_permit().await else {
            return rejected();
        };
        Some(permit)
    } else {
        None
    };
    let mut slot = admission
        .revision_sequencer
        .acquire(item_fence.character_id)
        .await;
    let holder_budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let fence = match super::read_npc_quest_fence(admission, command, &holder_budget).await {
        Ok(fence) => fence,
        Err(error) => return error.reply(&intent, command, "quest_dialogue_fence"),
    };
    if fence.item_fence() != item_fence {
        return rejected();
    }
    let actor_conditions = {
        let (runtime, states) = crate::gameplay_transport::lock_runtime_and_spell_states(
            &admission.runtime,
            &admission.states.spell_states,
        )
        .await;
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, command.game_session_id)
            || (transition.starts_with("oteryn:quest-reward/")
                && admission.active_generation.is_none_or(|generation| {
                    runtime.content_pin().server_artifact_digest()
                        != generation.identity().server_artifact_digest()
                }))
            || admission.states.npc_conversations.current_npc(
                &admission.states.chat,
                &runtime,
                actor,
                command.game_session_id,
                &intent,
            ) != Some(step.context.clone())
            || !runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return rejected();
        }
        admission
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|native| {
                let state = states.get(&runtime, actor, command.game_session_id)?;
                let proof =
                    crate::durability::reward_claim_mint::QuestActorConditionProof::read_current(
                        &runtime,
                        actor,
                        fence,
                        CommandRef::new(command.game_session_id, id),
                        &transition,
                        native,
                        state.owned_conditions(),
                        admission.owner_now().get(),
                    )?;
                use crate::durability::world_event::changes::escort;
                use oteryn_gameplay_world_change::escort::{KING, NOODLES_NPC};
                match transition.as_str() {
                    escort::COLLAR => {
                        proof.with_npc_source(&runtime, actor, intent.npc_actor, KING, None)
                    }
                    escort::RETURN => proof.with_npc_source(
                        &runtime,
                        actor,
                        intent.npc_actor,
                        KING,
                        Some(NOODLES_NPC),
                    ),
                    _ => Some(proof),
                }
            })
    };
    if trade_permit.is_some()
        && !admission
            .states
            .player_trades
            .physical_service(command.game_session_id)
    {
        return rejected();
    }
    let request = QuestTransitionRequest {
        transition_key: transition,
        cause: QuestCause::Command(CommandRef::new(command.game_session_id, id)),
    };
    {
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return rejected();
        };
        let state = sessions.entry(command.game_session_id).or_default();
        if state.quest_dialogue.pending.is_some()
            || matches!(state.catalogue, Some(catalogue::Pending::Commit { .. }))
        {
            return unknown();
        }
        if state.quest_dialogue.topic(&step.context) != step.topic {
            return rejected();
        }
        // Switching away from an offer retires it even if the writer refuses.
        if step.clear_topic_before_transition {
            state
                .quest_dialogue
                .apply_topic(step.context.clone(), Some(Topic::default()));
        }
        state.quest_dialogue.pending = Some(Pending {
            local_chat: step.local_chat,
            actor,
            character: fence.character_id,
            request: request.clone(),
            intent: intent.clone(),
            context: step.context.clone(),
            next_topic: step.next_topic,
            failure_topic: step.failure_topic,
            clear_topic_on_refusal: step.clear_topic_on_refusal,
            reply: step.reply.clone(),
            weighted: reward_callback.is_some_and(|row| row.weighted_exchange.is_some()),
            greeting: reward_callback
                .filter(|callback| !callback.greeting_encounter.is_empty())
                .map(|callback| Arc::new(callback.clone())),
        });
    }
    let value_callback = reward_callback.is_some();
    let weighted = reward_callback.is_some_and(|row| row.weighted_exchange.is_some());
    let fee_payment = if reward_callback.is_some_and(|c| c.fee.is_some()) {
        match super::endgame::prepare_reward_fee(admission, command, fence, &intent).await {
            Ok(payment) => Some(payment),
            Err(outcome) => {
                finish(admission, command.game_session_id, Completion::Refused);
                return *outcome;
            }
        }
    } else {
        None
    };
    let outcome = if value_callback {
        let Some(native) = admission
            .active_generation
            .and_then(|g| g.native_gameplay())
        else {
            finish(admission, command.game_session_id, Completion::Refused);
            return rejected();
        };
        let weights =
            super::super::item_ref_admission::NativeItemWeights(native).for_admission(admission);
        slot.commit_quest_reward(
            admission.root,
            admission.character,
            admission.holder,
            fence,
            request.clone(),
            std::sync::Arc::clone(catalogue),
            crate::durability::reward_claim_mint::QuestRewardAdmission {
                selected_fish: step.selected_fish,
                native,
                weights: &weights,
                fee_payment: fee_payment.as_ref(),
                actor_conditions: actor_conditions.as_ref(),
                carried_use: None,
                creature_use: None,
                peer_use: None,
            },
            &admission.premium_coordinator,
        )
        .await
    } else {
        slot.commit_quest_transition(
            admission.root,
            admission.character,
            admission.holder,
            fence,
            request.clone(),
            std::sync::Arc::clone(catalogue),
        )
        .await
    };
    drop(slot);
    drop(trade_permit);
    #[cfg(test)]
    if value_callback
        && !matches!(
            outcome,
            Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_))
        )
    {
        eprintln!("quest reward commit: {outcome:?}");
    }
    let newly_committed = matches!(&outcome, Ok(QuestTransitionOutcome::Committed(_)));
    match outcome {
        Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)) => {
            #[cfg(test)]
            if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
                && let Some(state) = sessions.get_mut(&command.game_session_id)
                && state.quest_dialogue.interrupt_after_commit == Some(command.command_id)
            {
                state.quest_dialogue.interrupt_after_commit = None;
                return unknown();
            }
            let selected_reply = if weighted {
                // The exchange is committed. Only its drawn reply is missing, so a busy holder
                // is waited for with its own window before the outcome counts as unknown.
                let drawn = super::super::with_fresh_command_window(async {
                    super::super::AdmissionRetryBudget::for_command(admission.root)
                        .retry_command_guard(async || {
                            super::npc_read_attempt(
                                admission
                                    .root
                                    .reconcile_weighted_npc_exchange(
                                        admission.character,
                                        fence.character_id,
                                        request.clone(),
                                    )
                                    .await,
                                super::progression_read_error,
                            )
                        })
                        .await
                })
                .await;
                let Ok(Ok(Some(lines))) = drawn else {
                    return unknown();
                };
                rendered = reply(
                    &admission.states.chat,
                    command.game_session_id,
                    &step.context,
                    &intent,
                    lines.clone(),
                );
                rendered.inventory_changed = true;
                Some(lines)
            } else {
                None
            };
            admission
                .refresh_quest_session(command.game_session_id, false)
                .await;
            // QUEST-XP-1 refresh submits any committed XP obligation and marks
            // LEVELUP-LIVE-1. Install only the live owner's durable-fact projection.
            admission
                .refresh_level_up_vitals(actor, command.game_session_id)
                .await;
            let mut runtime = admission.runtime.lock().await;
            if admission
                .states
                .command_ingress
                .retain_quest_dialogue(
                    CommandRef::new(command.game_session_id, id),
                    step.local_chat,
                    NpcIntentDisposition::Ok,
                )
                .is_none()
            {
                return unknown();
            }
            finish(
                admission,
                command.game_session_id,
                Completion::Committed(selected_reply),
            );
            if newly_committed
                && let Some(callback) = reward_callback.filter(|c| !c.greeting_encounter.is_empty())
                && super::greeting_encounter::publish(
                    admission,
                    &mut runtime,
                    actor,
                    command,
                    &intent,
                    &mut rendered,
                    callback,
                )
            {
                return rendered;
            }
            if newly_committed && let Some(callback) = reward_callback {
                super::magic_effects::publish(
                    admission,
                    &runtime,
                    actor,
                    command,
                    &intent,
                    &step.context,
                    &callback.magic_effects,
                );
            }
            let mut reply = publish_committed_reply(
                admission.states.npc_conversations.current_npc(
                    &admission.states.chat,
                    &runtime,
                    actor,
                    command.game_session_id,
                    &intent,
                ),
                &step.context,
                rendered,
            );
            close_delivered_parcel(
                &admission.states.chat,
                command.game_session_id,
                &step.context,
                &mut reply,
            );
            reply
        }
        // A COMMIT that PostgreSQL refused wrote nothing: the talk is refused, not unknown.
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            error,
        )) if error.is_holder_unavailable() => super::busy(
            admission,
            command,
            &intent,
            error,
            "quest_dialogue_commit",
            |state| {
                state.quest_dialogue.pending = None;
                if step.clear_topic_before_transition {
                    state
                        .quest_dialogue
                        .apply_topic(step.context, Some(step.topic));
                }
            },
        ),
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            error,
        )) if !matches!(
            error,
            crate::durability::DurabilityError::CommitRejected
                | crate::durability::DurabilityError::CommitTransactionTimeout
        ) =>
        {
            unknown()
        }
        other => {
            let reason = match other {
                Ok(QuestTransitionOutcome::Refused(reason)) => Some(reason),
                _ => None,
            };
            let key = reward_callback.map_or("", |callback| callback.key.as_str());
            let (completion, failure_reply) =
                known_refusal(reason, key, step.failure_topic, step.failure_reply);
            finish(admission, command.game_session_id, completion);
            if failure_reply.is_empty() {
                return rejected();
            }
            let rendered = reply(
                &admission.states.chat,
                command.game_session_id,
                &step.context,
                &intent,
                failure_reply,
            );
            let runtime = admission.runtime.lock().await;
            let mut outcome = publish_committed_reply(
                admission.states.npc_conversations.current_npc(
                    &admission.states.chat,
                    &runtime,
                    actor,
                    command.game_session_id,
                    &intent,
                ),
                &step.context,
                rendered,
            );
            if matches!(
                reason,
                Some(QuestRefusal::StageMismatch | QuestRefusal::SourceOfferingMissing)
            ) {
                close_delivered_parcel(
                    &admission.states.chat,
                    command.game_session_id,
                    &step.context,
                    &mut outcome,
                );
            }
            outcome.disposition = NpcIntentDisposition::Rejected;
            outcome
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Recover the exact disconnected talk command before its stream reopens.
    pub(in crate::gameplay_transport) async fn prepare_quest_dialogue_resume(
        &self,
        session: GameSessionId,
    ) -> bool {
        let pending = match self.states.npc_conversations.sessions.lock() {
            Ok(sessions) => sessions
                .get(&session)
                .and_then(|state| state.quest_dialogue.pending.clone()),
            Err(_) => return false,
        };
        let Some(pending) = pending else {
            return true;
        };
        let QuestCause::Command(original) = pending.request.cause else {
            return false;
        };
        if original.game_session_id() != session
            || !self.states.command_ingress.reconcilable(original)
        {
            return false;
        }
        let Some(_input) = self.states.input_gate.enter().await else {
            return false;
        };
        let Ok(recovered) = recovered_reply(self, &pending).await else {
            return false;
        };
        let (reply, receipt) = recovered.unzip();
        let disposition = if reply.is_some() {
            self.refresh_quest_session(session, false).await;
            self.refresh_level_up_vitals(pending.actor, session).await;
            NpcIntentDisposition::Ok
        } else {
            NpcIntentDisposition::Rejected
        };
        if self
            .states
            .command_ingress
            .retain_quest_dialogue(original, pending.local_chat, disposition)
            .is_none()
        {
            return false;
        }
        if let Some(receipt) = receipt.flatten() {
            self.recover_quest_progress_notice(session, &receipt);
        }
        // Clearing the NPC request and retaining its command result have no
        // suspension point between them.
        let completion = recovered_completion(reply, pending.failure_topic);
        finish(self, session, completion);
        true
    }
}

/// The committed reply, with the quest receipt that a weighted exchange does not return.
async fn recovered_reply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    pending: &Pending,
) -> Result<
    Option<(Vec<String>, Option<CommittedQuestTransition>)>,
    crate::durability::character_progression::CharacterProgressionError,
> {
    if pending.weighted {
        admission
            .root
            .reconcile_weighted_npc_exchange(
                admission.character,
                pending.character,
                pending.request.clone(),
            )
            .await
            .map(|lines| lines.map(|lines| (lines, None)))
    } else {
        admission
            .root
            .reconcile_character_quest_transition(
                admission.character,
                pending.character,
                pending.request.clone(),
            )
            .await
            .map(|receipt| receipt.map(|receipt| (pending.reply.clone(), Some(receipt))))
    }
}

pub(in crate::gameplay_transport) async fn resume(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    let pending = admission
        .states
        .npc_conversations
        .sessions
        .lock()
        .ok()?
        .get(&command.game_session_id)?
        .quest_dialogue
        .pending
        .clone()?;
    let Ok(id) = CommandId::new(command.command_id) else {
        return None;
    };
    if pending.request.cause != QuestCause::Command(CommandRef::new(command.game_session_id, id)) {
        return None;
    }
    let value_callback = pending
        .request
        .transition_key
        .starts_with("oteryn:quest-reward/");
    let result = recovered_reply(admission, &pending).await;
    match result {
        Ok(lines) => {
            if let Some((lines, _)) = lines {
                admission
                    .refresh_quest_session(command.game_session_id, false)
                    .await;
                admission
                    .refresh_level_up_vitals(pending.actor, command.game_session_id)
                    .await;
                let mut rendered = reply(
                    &admission.states.chat,
                    command.game_session_id,
                    &pending.context,
                    &pending.intent,
                    lines.clone(),
                );
                rendered.inventory_changed = value_callback;
                let mut runtime = admission.runtime.lock().await;
                if admission
                    .states
                    .command_ingress
                    .retain_quest_dialogue(
                        CommandRef::new(command.game_session_id, id),
                        pending.local_chat,
                        NpcIntentDisposition::Ok,
                    )
                    .is_none()
                {
                    return Some(NpcTalkOutcome {
                        unknown: true,
                        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                    });
                }
                finish(
                    admission,
                    command.game_session_id,
                    Completion::Committed(Some(lines)),
                );
                if let Some(callback) = pending.greeting.as_deref()
                    && admission
                        .states
                        .npc_conversations
                        .current_npc(
                            &admission.states.chat,
                            &runtime,
                            pending.actor,
                            command.game_session_id,
                            &pending.intent,
                        )
                        .as_ref()
                        == Some(&pending.context)
                    && super::greeting_encounter::publish(
                        admission,
                        &mut runtime,
                        pending.actor,
                        command,
                        &pending.intent,
                        &mut rendered,
                        callback,
                    )
                {
                    return Some(rendered);
                }
                let mut reply = publish_committed_reply(
                    admission.states.npc_conversations.current_npc(
                        &admission.states.chat,
                        &runtime,
                        pending.actor,
                        command.game_session_id,
                        &pending.intent,
                    ),
                    &pending.context,
                    rendered,
                );
                close_delivered_parcel(
                    &admission.states.chat,
                    command.game_session_id,
                    &pending.context,
                    &mut reply,
                );
                Some(reply)
            } else {
                finish(
                    admission,
                    command.game_session_id,
                    recovered_completion(None, pending.failure_topic),
                );
                Some(NpcTalkOutcome::only(NpcIntentDisposition::Rejected))
            }
        }
        Err(_) => Some(NpcTalkOutcome {
            unknown: true,
            ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        }),
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod publication_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::{State, Topic};

    #[test]
    fn topic_is_bound_to_npc_and_conversation_and_catalogue_generation() {
        let context = (7, 8, "oteryn:npc.ezebeth".into());
        let mut state = State::default();
        state.apply_topic(context.clone(), Some(2.into()));
        assert_eq!(state.topic(&context), Topic::from(2));
        assert_eq!(
            state.topic(&(8, 8, "oteryn:npc.ezebeth".into())),
            Topic::default()
        );
        assert_eq!(
            state.topic(&(7, 9, "oteryn:npc.ezebeth".into())),
            Topic::default()
        );
        assert_eq!(
            state.topic(&(7, 8, "oteryn:npc.a_beggar".into())),
            Topic::default()
        );
    }

    #[test]
    fn no_set_topic_keeps_only_the_same_conversation_topic() {
        let old = (7, 8, "oteryn:npc.a_beggar".into());
        let next = (7, 9, "oteryn:npc.a_beggar".into());
        let mut state = State::default();
        state.apply_topic(old.clone(), Some(1.into()));
        state.apply_topic(old.clone(), None);
        assert_eq!(state.topic(&old), Topic::from(1));
        state.apply_topic(next.clone(), None);
        assert_eq!(state.topic(&next), Topic::default());
    }

    #[test]
    fn numeric_topic_and_held_donor_table_are_one_context_bound_state() {
        let old = (7, 8, "oteryn:npc.bozo".into());
        let mut state = State::default();
        let held = Topic {
            number: 3,
            value: Some("stage:31".into()),
        };
        state.apply_topic(old.clone(), Some(held.clone()));
        state.apply_topic(old.clone(), None);
        assert_eq!(state.topic(&old), held);
        state.apply_topic(old.clone(), Some(0.into()));
        assert_eq!(state.topic(&old), Topic::default());
        state.apply_topic(
            old.clone(),
            Some(Topic {
                number: 0,
                value: Some("report".into()),
            }),
        );
        assert_eq!(
            state.topic(&(7, 9, "oteryn:npc.bozo".into())),
            Topic::default()
        );
    }

    #[test]
    fn missing_carried_inputs_preserve_scripted_refusals_and_supply_a_fallback() {
        use super::{Completion, QuestRefusal, known_refusal};
        let missing = Some(QuestRefusal::SourceOfferingMissing);
        let (_, lines) = known_refusal(
            missing,
            "oteryn:quest-reward/qc-friends-melt-gold",
            None,
            Vec::new(),
        );
        assert_eq!(lines, ["You don't have the required items."]);
        let (completion, lines) = known_refusal(
            missing,
            "oteryn:quest-reward/l2-cael-tome-1",
            Some(0),
            vec!["You dont have one!".into()],
        );
        assert!(matches!(completion, Completion::RefusedAt(topic) if topic == Topic::default()));
        assert_eq!(lines, ["You dont have one!"]);
    }

    #[test]
    fn live_payment_refusals_apply_the_donor_topic_without_stale_write_dialogue() {
        use super::{Completion, QuestRefusal, known_refusal};
        for (key, reply) in [
            ("oteryn:quest-reward/qc-friends-melt-gold", Vec::new()),
            (
                "oteryn:quest-reward/l2-cael-tome-1",
                vec!["You dont have one!".into()],
            ),
            (
                "oteryn:quest-reward/oramond/native-roots-report-food",
                vec!["You don't have enough items.".into()],
            ),
        ] {
            let (completion, missing) = known_refusal(
                Some(QuestRefusal::StageMismatch),
                key,
                Some(0),
                reply.clone(),
            );
            assert!(
                matches!(completion, Completion::RefusedAt(topic) if topic == Topic::default())
            );
            assert_eq!(missing, reply);

            let (completion, stale) =
                known_refusal(Some(QuestRefusal::RevisionMismatch), key, Some(0), reply);
            assert!(matches!(completion, Completion::KeepTopic));
            assert!(stale.is_empty());
        }
        let (completion, cooldown) = known_refusal(
            Some(QuestRefusal::TomeDeliveryCooldown),
            "oteryn:quest-reward/l2-cael-tome-2",
            Some(0),
            vec!["I am waiting for a tome.".into()],
        );
        assert!(matches!(completion, Completion::KeepTopic));
        assert!(cooldown[0].contains("twenty hours"));
    }

    #[test]
    fn drift_watch_explains_why_neris_could_not_deliver_the_reward() {
        use super::{Completion, QuestRefusal, known_refusal};
        for (transition, reason, expected) in [
            (
                "oteryn:quest-reward/drift-watch-start",
                QuestRefusal::RewardInventoryFull,
                "Make some room in your backpack, then speak to me again.",
            ),
            (
                "oteryn:quest-reward/drift-watch-report",
                QuestRefusal::RewardTooHeavy,
                "Lighten your load, then speak to me again.",
            ),
        ] {
            let stage_reply = vec!["The survey is already underway.".into()];
            let (completion, lines) =
                known_refusal(Some(reason), transition, None, stage_reply.clone());
            assert!(matches!(completion, Completion::Refused));
            assert_eq!(lines, [expected]);

            let (_, lines) = known_refusal(
                Some(QuestRefusal::StageMismatch),
                transition,
                None,
                stage_reply.clone(),
            );
            assert_eq!(lines, stage_reply);
        }
    }

    #[test]
    fn gnomally_reports_delivery_refusals_and_closes_the_quote() {
        use super::{Completion, QuestRefusal, known_refusal};
        for (reason, expected) in [
            (
                QuestRefusal::RewardInventoryFull,
                "First make sure you have enough space in your inventory.",
            ),
            (
                QuestRefusal::RewardTooHeavy,
                "First make sure you have enough capacity to hold it.",
            ),
        ] {
            let (completion, lines) = known_refusal(
                Some(reason),
                "oteryn:quest-reward/gnomally-exchange-16094",
                None,
                Vec::new(),
            );
            assert!(matches!(completion, Completion::ClearTopic));
            assert_eq!(lines, [expected]);
        }
    }

    #[test]
    fn both_receipt_recovery_paths_keep_the_pending_failure_topic_contract() {
        use super::{Completion, recovered_completion};
        assert!(matches!(
            recovered_completion(Some(Vec::new()), Some(3)),
            Completion::Committed(_)
        ));
        assert!(matches!(
            recovered_completion(None, None),
            Completion::Refused
        ));
        assert!(matches!(
            recovered_completion(None, Some(3)),
            Completion::RefusedAt(topic) if topic == Topic::from(3)
        ));
    }

    fn source_reply_fixture() -> Result<
        (
            super::ChatRuntime,
            super::GameSessionId,
            super::Context,
            super::NpcTalkIntent,
        ),
        String,
    > {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| format!("{error:?}"))?;
        let book = crate::gameplay_transport::npc_talk::NpcTalkBook::from_model(&model);
        let context: super::Context = (book.catalogue_revision(), 1, "oteryn:npc.ezebeth".into());
        assert!(book.get(&context.2).is_some());
        let chat = super::ChatRuntime::default();
        chat.install_npc_talk(std::sync::Arc::new(book));
        let session = super::GameSessionId::decode(&[
            0x01, 0x90, 0x00, 0x00, 0x00, 1, 0x70, 0x00, 0x80, 0x00, 0, 0, 0, 0, 0, 1,
        ])
        .map_err(|error| format!("{error:?}"))?;
        chat.admit(
            session,
            "[|PLAYERNAME|] ${name} %s",
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1),
        );
        let intent = super::NpcTalkIntent {
            npc_actor: oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: [42; 16],
                generation: 1,
            },
            text: "mission".into(),
        };
        Ok((chat, session, context, intent))
    }

    #[test]
    fn use_receipt_bank_reply_survives_reconnect_until_acknowledged() -> Result<(), String> {
        use crate::foundation::{CommandId, CommandRef};

        let (_, session, _, _) = source_reply_fixture()?;
        let conversations = super::NpcConversations::default();
        let command = CommandRef::new(session, CommandId::new(1).map_err(|e| format!("{e:?}"))?);
        let lines = vec!["Here is your money.".to_owned()];
        conversations
            .retain_recovered_bank_lines(command, lines.clone())
            .ok_or("retain Bank reply")?;
        assert_eq!(
            conversations.recovered_reply_lines(session),
            Some((1, lines.clone(), false))
        );
        conversations.record_reply_sequence(session, 1, 10);
        assert!(conversations.recovered_reply_lines(session).is_none());
        conversations.acknowledge_replies(session, 9, true);
        assert_eq!(
            conversations.recovered_reply_lines(session),
            Some((1, lines, false))
        );
        conversations.record_reply_sequence(session, 1, 11);
        conversations.acknowledge_replies(session, 11, false);
        assert!(conversations.recovered_reply_lines(session).is_none());
        Ok(())
    }

    #[test]
    fn native_source_reply_validates_the_customer_and_retains_source_paragraphs()
    -> Result<(), String> {
        let (chat, session, context, intent) = source_reply_fixture()?;
        let source = vec![
            "Hello, |PLAYERNAME|.".into(),
            "The next source paragraph remains whole.".into(),
        ];
        let outcome = super::reply(&chat, session, &context, &intent, source.clone());
        let conversation = outcome.conversation.ok_or("conversation")?;
        assert_eq!(
            conversation.lines,
            [
                "Hello, |PLAYERNAME|.",
                "The next source paragraph remains whole.",
            ]
        );
        let bytes = oteryn_protocol_oteryn::npc_service::encode_npc_conversation(&conversation)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            oteryn_protocol_oteryn::npc_service::decode_npc_conversation(&bytes)
                .map_err(|error| format!("{error:?}"))?,
            conversation
        );
        chat.forget(session);
        assert_eq!(
            super::reply(&chat, session, &context, &intent, source).disposition,
            super::NpcIntentDisposition::Rejected
        );
        Ok(())
    }

    #[test]
    fn native_source_reply_refuses_a_foreign_catalogue_or_over_bound_render() -> Result<(), String>
    {
        let (chat, session, mut context, intent) = source_reply_fixture()?;
        let source =
            vec!["|PLAYERNAME|".repeat(oteryn_protocol_oteryn::npc_service::MAX_REPLY_LINE_BYTES)];
        assert_eq!(
            super::reply(&chat, session, &context, &intent, source).disposition,
            super::NpcIntentDisposition::Rejected
        );
        context.0 = context.0.wrapping_add(1);
        assert_eq!(
            super::reply(&chat, session, &context, &intent, vec!["Hello.".into()]).disposition,
            super::NpcIntentDisposition::Rejected
        );
        Ok(())
    }
}
