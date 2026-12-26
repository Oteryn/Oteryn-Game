//! Threatened Dreams branches on the existing conversation and fenced QuestState writer.
//! Literal text is content; a source reply never acts as evidence that its mutation committed.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::threatened_dreams as quest;

type Context = (u64, u64, String);

#[cfg(any(test, feature = "test-support"))]
static INTERRUPT_AFTER_COMMIT: std::sync::Mutex<Option<(GameSessionId, u64)>> =
    std::sync::Mutex::new(None);

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    /// Drop only the acknowledgement of this test's exact completed command.
    /// Production retains the same Pending on an actual unavailable result.
    pub fn fixture_interrupt_threatened_commit(
        &self,
        session: GameSessionId,
        command: u64,
    ) -> Result<(), String> {
        let mut expected = INTERRUPT_AFTER_COMMIT.lock().map_err(|_| "fault lock")?;
        if command == 0 || expected.is_some() {
            return Err("fault already armed or invalid command".into());
        }
        *expected = Some((session, command));
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
fn interrupted_after_commit(session: GameSessionId, command: u64) -> bool {
    let Ok(mut expected) = INTERRUPT_AFTER_COMMIT.lock() else {
        return false;
    };
    if *expected != Some((session, command)) {
        return false;
    }
    *expected = None;
    true
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Conversation {
    context: Context,
    actor: ExactActorRef,
    npc: EntityRef,
    topic: quest::Topic,
}

#[derive(Clone)]
pub(super) enum Pending {
    Topic(Conversation),
    Commit {
        character: CharacterId,
        request: QuestTransitionRequest,
        intent: NpcTalkIntent,
        reply: Vec<String>,
        next: Option<Conversation>,
    },
}

pub(super) struct CommitStep {
    context: Context,
    previous: Option<Conversation>,
    next: Option<Conversation>,
    transition: &'static str,
    reply: Vec<String>,
}

pub(super) enum Step {
    Reply(Vec<String>),
    Commit(Box<CommitStep>),
    Held,
}

pub(super) fn prepare<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> Option<Step> {
    let context = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    if !quest::npcs().contains(&context.2.as_str()) {
        return None;
    }
    let tracks = {
        let sessions = admission.host.quest_sessions().lock().ok()?;
        sessions
            .get(&command.game_session_id)?
            .copy
            .as_ref()?
            .tracks()
            .clone()
    };
    let mut sessions = admission.host.npc_conversations().sessions.lock().ok()?;
    let state = sessions.get_mut(&command.game_session_id)?;
    if matches!(
        state.threatened_dreams.as_ref(),
        Some(Pending::Commit { .. })
    ) {
        return Some(Step::Held);
    }
    let previous = match state.threatened_dreams.as_ref() {
        Some(Pending::Topic(previous))
            if previous.context == context
                && previous.actor == actor
                && previous.npc == intent.npc_actor =>
        {
            Some(previous.clone())
        }
        _ => None,
    };
    if previous.is_none() {
        state.threatened_dreams = None;
    }
    let choice = quest::choose(
        &context.2,
        &intent.text,
        previous.as_ref().map(|p| p.topic),
        &tracks,
    )?;
    let reply = choice
        .branches
        .iter()
        .map(|key| quest::reply(&context.2, *key).map(<[String]>::to_vec))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    let next = choice.topic.map(|topic| Conversation {
        context: context.clone(),
        actor,
        npc: intent.npc_actor,
        topic,
    });
    if let Some(transition) = choice.transition {
        Some(Step::Commit(Box::new(CommitStep {
            context,
            previous,
            next,
            transition,
            reply,
        })))
    } else {
        state.threatened_dreams = next.map(Pending::Topic);
        Some(Step::Reply(reply))
    }
}

fn response(intent: &NpcTalkIntent, lines: Vec<String>) -> NpcTalkOutcome {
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

fn install_topic<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    next: Option<Conversation>,
) {
    if let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.threatened_dreams = next.map(Pending::Topic);
    }
}

pub(super) async fn apply<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    step: Step,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..rejected()
    };
    let CommitStep {
        context,
        previous,
        next,
        transition,
        reply,
    } = match step {
        Step::Reply(lines) => return response(&intent, lines),
        Step::Held => return unknown(),
        Step::Commit(commit) => *commit,
    };
    let (Some(item_fence), Ok(id), Some(catalogue)) = (
        command.item_fence,
        CommandId::new(command.command_id),
        admission.quest_catalogue.as_ref(),
    ) else {
        return rejected();
    };
    let mut slot = admission
        .revision_sequencer
        .acquire(item_fence.character_id)
        .await;
    let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
    let fence = match super::read_npc_quest_fence(admission, command, &budget).await {
        Ok(fence) => fence,
        Err(error) => return error.reply(&intent, command, "threatened_dreams_fence"),
    };
    if fence.item_fence() != item_fence {
        return rejected();
    }
    {
        let runtime = admission.runtime.lock().await;
        let Ok(states) = admission.host.spell_states().try_lock() else {
            return rejected();
        };
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, command.game_session_id)
            || admission.host.npc_conversations().current_npc(
                admission.host.chat(),
                &runtime,
                actor,
                command.game_session_id,
                &intent,
            ) != Some(context)
            || !runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return rejected();
        }
    }
    let request = QuestTransitionRequest {
        transition_key: transition.into(),
        cause: QuestCause::Command(CommandRef::new(command.game_session_id, id)),
    };
    {
        let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock() else {
            return rejected();
        };
        let Some(state) = sessions.get_mut(&command.game_session_id) else {
            return rejected();
        };
        if matches!(
            state.threatened_dreams.as_ref(),
            Some(Pending::Commit { .. })
        ) {
            return unknown();
        }
        let current = match state.threatened_dreams.as_ref() {
            Some(Pending::Topic(topic)) => Some(topic),
            _ => None,
        };
        if current != previous.as_ref() {
            return rejected();
        }
        state.threatened_dreams = Some(Pending::Commit {
            character: fence.character_id,
            request: request.clone(),
            intent: intent.clone(),
            reply: reply.clone(),
            next: next.clone(),
        });
    }
    let outcome = slot
        .commit_quest_transition(
            admission.root,
            admission.character,
            admission.holder,
            fence,
            request,
            std::sync::Arc::clone(catalogue),
        )
        .await;
    drop(slot);
    match outcome {
        Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)) => {
            #[cfg(any(test, feature = "test-support"))]
            if interrupted_after_commit(command.game_session_id, command.command_id) {
                return unknown();
            }
            install_topic(admission, command.game_session_id, next);
            admission
                .host
                .refresh_quest_session(command.game_session_id, false)
                .await;
            response(&intent, reply)
        }
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            error,
        )) if error.is_holder_unavailable() => super::busy(
            admission,
            command,
            &intent,
            error,
            "threatened_dreams_commit",
            |state| state.threatened_dreams = previous.map(Pending::Topic),
        ),
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            _,
        )) => unknown(),
        _ => {
            install_topic(admission, command.game_session_id, None);
            rejected()
        }
    }
}

pub async fn resume<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    lost_actor: Option<ExactActorRef>,
) -> Option<NpcTalkOutcome> {
    let pending = admission
        .host
        .npc_conversations()
        .sessions
        .lock()
        .ok()?
        .get(&command.game_session_id)?
        .threatened_dreams
        .clone()?;
    let Pending::Commit {
        character,
        request,
        intent,
        reply,
        next,
    } = pending
    else {
        return None;
    };
    let id = CommandId::new(command.command_id).ok()?;
    let original = CommandRef::new(command.game_session_id, id);
    if request.cause != QuestCause::Command(original) {
        return None;
    }
    let result = admission
        .root
        .reconcile_character_quest_transition(admission.character, character, request)
        .await;
    if let Some(actor) = lost_actor {
        let Ok(receipt) = result else {
            return Some(super::held_quest_npc());
        };
        let runtime = super::lock_lost_quest_npc_after_read(admission).await;
        if !super::complete_lost_quest_npc(
            admission,
            &runtime,
            actor,
            command,
            original,
            super::QuestNpcRecovery::ThreatenedDreams,
            receipt.is_some(),
        ) {
            return Some(super::held_quest_npc());
        }
        return Some(if let Some(receipt) = receipt {
            admission
                .host
                .recover_quest_progress_notice(command.game_session_id, &receipt);
            NpcTalkOutcome::only(NpcIntentDisposition::Ok)
        } else {
            NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        });
    }
    match result {
        Ok(Some(_)) => {
            install_topic(admission, command.game_session_id, next);

            admission
                .host
                .refresh_quest_session(command.game_session_id, false)
                .await;
            Some(response(&intent, reply))
        }
        Ok(None) => {
            install_topic(admission, command.game_session_id, None);
            Some(NpcTalkOutcome::only(NpcIntentDisposition::Rejected))
        }
        Err(_) => Some(NpcTalkOutcome {
            unknown: true,
            ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        }),
    }
}
