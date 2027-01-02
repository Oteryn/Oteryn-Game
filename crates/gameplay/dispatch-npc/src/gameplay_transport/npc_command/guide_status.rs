//! Resolve Guide questions against the live conversation, then read World status
//! without holding the runtime. The normal dialogue owner rechecks the speaker.
use super::*;
use oteryn_gameplay_world_change::counter::ordered_use::mummy;

pub(super) fn prepare<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> Option<quest_dialogue::Step> {
    let binding = mummy::bindings()?;
    if !intent.text.trim().eq_ignore_ascii_case(&binding.keyword) {
        return None;
    }
    quest_dialogue::prepare(
        admission,
        actor,
        command,
        intent,
        runtime,
        |context, _, _, _| {
            binding
                .guides
                .contains(&context.2)
                .then_some(quest_dialogue::Choice {
                    transition: None,
                    next_topic: None,
                    reply: Vec::new(),
                })
        },
    )
}

pub(super) async fn answer<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
    intent: NpcTalkIntent,
    step: quest_dialogue::Step,
) -> NpcTalkOutcome {
    let Some(fence) = command.item_fence else {
        return refused_talk();
    };
    let state = admission
        .root
        .ordered_use_status(fence.runtime_scope, admission.reset_epoch)
        .await;
    let reply = match state {
        Ok(Some(state)) => mummy::guide_reply(state),
        Ok(None) => return refused_talk(),
        Err(error) => {
            return NpcReadRefusal::Durability(error).reply(&intent, command, "guide_status");
        }
    };
    quest_dialogue::apply(
        admission,
        actor,
        command,
        intent,
        step.with_reply(vec![reply.into()]),
    )
    .await
}
