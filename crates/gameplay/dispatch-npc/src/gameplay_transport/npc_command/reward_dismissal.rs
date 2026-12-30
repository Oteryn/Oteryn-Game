//! Close the original conversation only after a successful reward callback.
//! Keep the confirmation lines, including after reconciliation of a lost acknowledgement.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use std::sync::LazyLock;

static DISMISSALS: LazyLock<Result<Vec<String>, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/reward-dismissals.json"
    ))
});

pub(super) fn generation(transition: &str, joined: u64) -> Option<u64> {
    DISMISSALS
        .as_ref()
        .ok()?
        .iter()
        .any(|key| key == transition)
        .then_some(joined)
}

fn finish<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    joined: Option<u64>,
    mut reply: NpcTalkOutcome,
) -> NpcTalkOutcome {
    if let Some(joined) = joined
        && !reply.unknown
        && reply.disposition == NpcIntentDisposition::Ok
        && let Some(conversation) = &mut reply.conversation
        && admission.host.chat().dismiss_generation(session, joined)
    {
        conversation.open = None;
        reply.window = admission
            .host
            .npc_conversations()
            .close_window(session, None);
    }
    reply
}

pub(super) async fn apply<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    (step, joined): (quest_dialogue::Step, Option<u64>),
) -> NpcTalkOutcome {
    let reply = quest_dialogue::apply(admission, actor, command, intent, step).await;
    finish(admission, command.game_session_id, joined, reply)
}

pub(super) async fn resume<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    let session = command.game_session_id;
    let joined = admission
        .host
        .npc_conversations()
        .sessions
        .lock()
        .ok()
        .and_then(|sessions| {
            let pending = sessions.get(&session)?.quest_dialogue.pending.as_ref()?;
            generation(&pending.request.transition_key, pending.context.1)
        });
    let reply = quest_dialogue::resume(admission, command).await?;
    Some(finish(admission, session, joined, reply))
}
