//! Core part of `gameplay_transport::npc_command::quest_dialogue`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_state::QuestTransitionRequest;
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Context = (u64, u64, String);

/// The donor NPC's one topic and optional held configuration identity. A named
/// Lua talkState uses `value`; numeric NpcHandler topics use `number`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topic {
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

pub struct Choice {
    pub transition: Option<String>,
    pub next_topic: Option<Topic>,
    pub reply: Vec<String>,
}

#[derive(Default)]
pub struct State {
    pub context: Option<Context>,
    pub topic: Topic,
    // A failed offer does not advance the topic, but still owns its confirmation.
    pub reward_request: Option<Context>,
    pub pending: Option<Pending>,
    /// A step committed while its player had no connection. What it does to the World waits
    /// until the player has control again.
    pub owed: Option<Pending>,
    pub undelivered_replies: BTreeMap<u64, RetainedReply>,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_after_commit: Option<u64>,
}

/// Where the dialogue of one session stands, without the replies still owed to the client.
#[derive(Clone, Default)]
pub struct Progress {
    pub context: Option<Context>,
    pub topic: Topic,
    pub reward_request: Option<Context>,
    pub pending: Option<Pending>,
}

impl State {
    pub fn progress(&self) -> Progress {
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

pub struct RetainedReply {
    pub lines: Vec<String>,
    pub sent_at: Option<u64>,
    pub render_player_name: bool,
}

impl NpcConversations {
    pub fn local_greeting_pending(&self, session: GameSessionId, command: u64) -> bool {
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

    pub fn record_reply_sequence(&self, session: GameSessionId, command: u64, sequence: u64) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(reply) = sessions
                .get_mut(&session)
                .and_then(|s| s.quest_dialogue.undelivered_replies.get_mut(&command))
        {
            reply.sent_at = Some(sequence);
        }
    }

    pub fn acknowledge_replies(&self, session: GameSessionId, applied: u64, resuming: bool) {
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

    pub fn retain_recovered_bank_lines(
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

    pub fn recovered_reply_lines(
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn quest_lines_delivered(&self, session: GameSessionId, command: u64) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.quest_dialogue.undelivered_replies.remove(&command);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn fixture_quest_topic(&self, session: GameSessionId) -> Result<u16, String> {
        self.fixture_optional_quest_topic(session)?
            .ok_or_else(|| "session".into())
    }

    pub fn fixture_optional_quest_topic(
        &self,
        session: GameSessionId,
    ) -> Result<Option<u16>, String> {
        let sessions = self.sessions.lock().map_err(|_| "sessions")?;
        Ok(sessions
            .get(&session)
            .map(|state| state.quest_dialogue.topic.number))
    }

    pub fn fixture_interrupt_quest_dialogue_commit(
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
    pub fn has_pending_value(&self) -> bool {
        self.pending.is_some()
    }

    pub fn retire_for_source(&mut self, context: &Context) -> bool {
        if self.has_pending_value() {
            return false;
        }
        // Retire this conversation's quote, never another NPC/generation's.
        if self.context.as_ref() == Some(context) || self.reward_request.as_ref() == Some(context) {
            self.restart_topic();
        }
        true
    }

    pub fn restart_topic(&mut self) {
        // An unresolved writer retains its confirmation until reconciliation.
        if self.pending.is_none() {
            self.context = None;
            self.topic = Topic::default();
            self.reward_request = None;
        }
    }

    pub fn topic(&self, context: &Context) -> Topic {
        if self.context.as_ref() == Some(context) {
            self.topic.clone()
        } else {
            Topic::default()
        }
    }

    pub fn apply_topic(&mut self, context: Context, next: Option<Topic>) {
        let previous = self.topic(&context);
        self.context = Some(context);
        self.topic = next.unwrap_or(previous);
        if self.topic == Topic::default() {
            self.reward_request = None;
        }
    }
}

#[derive(Clone)]
pub struct Pending {
    pub local_chat: bool,
    pub actor: ExactActorRef,
    pub character: CharacterId,
    pub request: QuestTransitionRequest,
    pub intent: NpcTalkIntent,
    pub context: Context,
    pub next_topic: Option<Topic>,
    pub failure_topic: Option<u16>,
    pub clear_topic_on_refusal: bool,
    pub reply: Vec<String>,
    pub greeting: Option<Arc<RewardCallback>>,
    pub weighted: bool,
}

pub fn reply(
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

impl SessionNpc {
    pub fn publish_quest_topic(&mut self, context: Context, next: Option<Topic>) {
        if next.is_some() {
            // An explicit topic from either dialogue owner supersedes the previous one.
            catalogue::retire_for_quest_dialogue(self, &context);
        }
        self.quest_dialogue.apply_topic(context, next);
    }
}
