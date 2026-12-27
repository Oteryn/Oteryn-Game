//! The real Kesar conversation reaches the existing fenced, replayable quest owner.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::*;
use crate::gameplay_transport::npc_command::dialogue::quests::TEXT as LINES;
use oteryn_gameplay_quests::quest::hero_of_bounac as quest;

pub(super) enum Step {
    Refused,
    Dialogue(Box<quest_dialogue::Step>),
}

pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> Option<Step> {
    let context = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    let siege = quest::is_report(&intent.text);
    let yes = intent.text.eq_ignore_ascii_case("yes");
    if context.2 != quest::NPC || (!siege && !yes) {
        return None;
    }
    let available = admission
        .states
        .quest_sessions
        .lock()
        .ok()
        .is_some_and(|sessions| {
            sessions
                .get(&command.game_session_id)
                .is_some_and(|session| session.copy.is_some())
        });
    if !available {
        return Some(Step::Refused);
    }
    quest_dialogue::prepare(
        admission,
        actor,
        command,
        intent,
        runtime,
        |_, topic, _, tracks| {
            let value = |key| tracks.get(key).copied().unwrap_or(0);
            let mission = value(quest::MISSION);
            let allies = value(quest::FALCON) >= 1
                && value(quest::COBRA).max(value(quest::COBRA_SOURCE)) >= 1;
            let choice = |transition: Option<&str>, next, text: &str| quest_dialogue::Choice {
                transition: transition.map(str::to_owned),
                next_topic: Some(quest_dialogue::Topic::from(next)),
                reply: vec![text.into()],
            };
            Some(match (siege, mission, topic.number) {
                (true, 0, _) => choice(Some(quest::START), 0, LINES.hero_of_bounac_wait),
                (true, 1, _)
                    if super::super::npc_trade_command::unix_ms_now() / 1_000
                        >= value(quest::TIMER).saturating_add(600) =>
                {
                    choice(None, 1, LINES.hero_of_bounac_trust)
                }
                (true, 1, _) => choice(None, 0, LINES.hero_of_bounac_occupied),
                (false, 1, 1) => choice(Some(quest::PLAN), 0, LINES.hero_of_bounac_defend),
                (true, 3, _) if allies => choice(None, 2, LINES.hero_of_bounac_escort),
                (true, 3, _) => choice(None, 0, LINES.hero_of_bounac_falcon),
                (false, 3, 2) if allies => {
                    choice(Some(quest::ESCORT), 0, LINES.hero_of_bounac_skirmishes)
                }
                (true, 4, _) => choice(None, 0, LINES.hero_of_bounac_battle),
                (true, 5.., _) => quest_dialogue::Choice {
                    transition: Some(quest::COMPLETE.into()),
                    next_topic: None,
                    reply: quest::reply(),
                },
                _ => return None,
            })
        },
    )
    .map(|step| Step::Dialogue(Box::new(step)))
}

pub(super) async fn apply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    step: Step,
) -> NpcTalkOutcome {
    match step {
        Step::Refused => NpcTalkOutcome::only(NpcIntentDisposition::Rejected),
        Step::Dialogue(step) => {
            quest_dialogue::apply(admission, actor, command, intent, *step).await
        }
    }
}
