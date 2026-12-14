//! The real Kesar conversation reaches the existing fenced, replayable quest owner.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::*;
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
                (true, 0, _) => choice(Some(quest::START), 0,
                    "You will have to wait until I have time to take care of your request."),
                (true, 1, _) if super::super::npc_trade_command::unix_ms_now() / 1_000
                    >= value(quest::TIMER).saturating_add(600) => choice(None, 1,
                    "I will trust you, as I trust my men who already put faith in you. What do you say, are you interested in a plan?"),
                (true, 1, _) => choice(None, 0,
                    "I am still quite occupied, traveller. Please be patient and give me some time."),
                (false, 1, 1) => choice(Some(quest::PLAN), 0,
                    "Either Fugue, Drume or both will appear here soon. If they try anything funny - defend yourself."),
                (true, 3, _) if allies => choice(None, 2,
                    "Will you escort me to the camp of the usurpers?"),
                (true, 3, _) => choice(None, 0,
                    "Travel to the city of Edron and find out what you can about the order of the Falcon. And there is another order, I am not quite sure of its name but they travelled far south of Edron, into the desert."),
                (false, 3, 2) if allies => choice(Some(quest::ESCORT), 0,
                    "Good, however, we have to wait until the recent skirmishes along the coast have settled down."),
                (true, 4, _) => choice(None, 0,
                    "Drume wants war. We will meet him in battle near the eastern coast of Bounac."),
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
