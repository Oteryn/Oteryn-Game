//! W11 uses the existing NPC conversation and command 7. The wire carries text and
//! an exact visible NPC reference; it never carries a boss death, taint value or reward.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::*;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::quest_state::rotten_blood::RottenBloodOutcome;
use crate::durability::quest_state::rotten_blood_access::RottenBloodAccessPayment;
use crate::durability::quest_state::soul_war::{SoulWarCommand, SoulWarCommandOutcome};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::rotten_blood::{CleanseMode, RottenBloodRefusal};
use oteryn_gameplay_quests::quest::soul_war_dialogue::{self as soul_dialogue, Reply as SoulReply};
mod payment;
pub(super) use payment::prepare_reward_fee;

type Context = (u64, u64, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Topic {
    SoulTask,
    RottenCleanse,
    ConfirmCleanse(CleanseMode),
    TorkadaTime,
    TorkadaMission,
    SacrificeQuest,
    SacrificeDetour,
    SacrificeConfirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mutation {
    Soul(SoulWarCommand),
    RottenCleanse(CleanseMode),
    RottenMission,
    RottenRestoreDoor,
    RottenAcknowledge,
    RottenPurchase,
}

#[derive(Clone)]
pub(super) enum Pending {
    Topic {
        context: Context,
        npc: EntityRef,
        topic: Topic,
    },
    Commit {
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        mutation: Mutation,
        intent: NpcTalkIntent,
        payment: Option<Box<RottenBloodAccessPayment>>,
        resume_topic: Option<(Context, EntityRef, Topic)>,
    },
}

enum Action {
    Reply(&'static str),
    SoulReply(SoulReply),
    SoulTask,
    SoulCleanse,
    Commit(Mutation),
    Held,
    Torkada(Option<Topic>),
}

pub(super) struct Step {
    context: Context,
    /// The question this line answers; `prepare` already took it out of the session.
    asked: Option<Topic>,
    action: Action,
}

fn topic_line(topic: Topic) -> &'static str {
    match topic {
        Topic::SoulTask => "Will you face my fettered vices? Say yes to accept this task.",
        Topic::RottenCleanse => {
            "Choose regular to remove regular taints, or all to remove every taint."
        }
        Topic::ConfirmCleanse(CleanseMode::Regular) => {
            "Remove your regular taints and retain your final taint? Say yes or no."
        }
        Topic::ConfirmCleanse(CleanseMode::All) => {
            "Remove all your Rotten Blood taints? Say yes or no."
        }
        Topic::TorkadaTime => {
            "Our expedition has an important mission for the inquisition. Ask about the mission."
        }
        Topic::TorkadaMission => "Will you carry out our mission? Say yes or no.",
        Topic::SacrificeQuest => {
            "Offer bloody tears at the sacrificial altar, or ask me about a detour."
        }
        Topic::SacrificeDetour => "The detour costs 5000000 gold pieces. Are you willing to pay?",
        Topic::SacrificeConfirm => "Confirm the payment of 5000000 gold pieces. Say yes or no.",
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EndgameContent {
    #[serde(rename = "source")]
    _source: &'static str,
    flickering_soul: &'static str,
    bloodshade_rotten: &'static str,
    torkada: &'static str,
    bloodshade_sacrifice: &'static str,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ENDGAME: std::sync::LazyLock<EndgameContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/endgame-speakers.json"
    ))
    .expect("invalid endgame content")
});

#[test]
fn endgame_content_invariants() {
    let speakers = [
        ENDGAME.flickering_soul,
        ENDGAME.bloodshade_rotten,
        ENDGAME.torkada,
        ENDGAME.bloodshade_sacrifice,
    ];
    assert_eq!(
        speakers
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
}

fn choose(npc: &str, text: &str, topic: Option<Topic>) -> Option<(Option<Topic>, Action)> {
    if npc == ENDGAME.flickering_soul {
        // Source text must be present before any durable action is selected.
        soul_dialogue::reply(SoulReply::TaskOffer)?;
        return Some(
            match soul_dialogue::choose(text, topic == Some(Topic::SoulTask))? {
                soul_dialogue::Choice::Reply(reply) => (topic, Action::SoulReply(reply)),
                soul_dialogue::Choice::Task => (None, Action::SoulTask),
                soul_dialogue::Choice::Accept => {
                    (None, Action::Commit(Mutation::Soul(SoulWarCommand::Start)))
                }
                soul_dialogue::Choice::Cleanse => (topic, Action::SoulCleanse),
            },
        );
    }
    if matches!(text, "no" | "bye") && topic.is_some() {
        return Some((None, Action::Reply("Very well.")));
    }
    match npc {
        npc if npc == ENDGAME.bloodshade_rotten => match text {
            "quest" => Some((None, Action::Commit(Mutation::RottenAcknowledge))),
            "taints" | "cleanse" | "purify" => Some((
                Some(Topic::RottenCleanse),
                Action::Reply(topic_line(Topic::RottenCleanse)),
            )),
            "regular" | "all" if topic == Some(Topic::RottenCleanse) => {
                let mode = if text == "all" {
                    CleanseMode::All
                } else {
                    CleanseMode::Regular
                };
                let next = Topic::ConfirmCleanse(mode);
                Some((Some(next), Action::Reply(topic_line(next))))
            }
            "yes" => match topic {
                Some(Topic::ConfirmCleanse(mode)) => {
                    Some((None, Action::Commit(Mutation::RottenCleanse(mode))))
                }
                _ => None,
            },
            _ => None,
        },
        npc if npc == ENDGAME.torkada => match text {
            // Rotten Blood Quest/Spoiler, curid 102953, oldid 1107075, Method.
            "expedition" | "time" => Some((
                Some(Topic::TorkadaTime),
                Action::Torkada(Some(Topic::TorkadaTime)),
            )),
            "mission" if topic == Some(Topic::TorkadaTime) => Some((
                Some(Topic::TorkadaMission),
                Action::Torkada(Some(Topic::TorkadaMission)),
            )),
            "yes" if topic == Some(Topic::TorkadaMission) => {
                Some((None, Action::Commit(Mutation::RottenMission)))
            }
            "mission" | "access" => Some((None, Action::Torkada(None))),
            _ => None,
        },
        npc if npc == ENDGAME.bloodshade_sacrifice => match text {
            "quest" => Some((
                Some(Topic::SacrificeQuest),
                Action::Reply(topic_line(Topic::SacrificeQuest)),
            )),
            "detour" if topic == Some(Topic::SacrificeQuest) => Some((
                Some(Topic::SacrificeDetour),
                Action::Reply(topic_line(Topic::SacrificeDetour)),
            )),
            "yes" if topic == Some(Topic::SacrificeDetour) => Some((
                Some(Topic::SacrificeConfirm),
                Action::Reply(topic_line(Topic::SacrificeConfirm)),
            )),
            "yes" if topic == Some(Topic::SacrificeConfirm) => {
                Some((None, Action::Commit(Mutation::RottenPurchase)))
            }
            _ => None,
        },
        _ => None,
    }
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
    let mut sessions = admission.states.npc_conversations.sessions.lock().ok()?;
    let state = sessions.entry(command.game_session_id).or_default();
    let topic = match &state.endgame {
        Some(Pending::Commit { .. }) => {
            return Some(Step {
                context,
                asked: None,
                action: Action::Held,
            });
        }
        Some(Pending::Topic {
            context: held,
            npc,
            topic,
        }) if held == &context && npc == &intent.npc_actor => Some(*topic),
        _ => None,
    };
    let text = intent.text.trim().to_ascii_lowercase();
    let (next, action) = choose(&context.2, &text, topic)?;
    state.endgame = next.map(|topic| Pending::Topic {
        context: context.clone(),
        npc: intent.npc_actor,
        topic,
    });
    Some(Step {
        context,
        asked: topic,
        action,
    })
}

fn clear(admission: &ComposedFreshAdmission<'_, '_, '_>, session: GameSessionId) {
    if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.endgame = None;
    }
}

fn finish(admission: &ComposedFreshAdmission<'_, '_, '_>, session: GameSessionId) {
    if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.endgame = match state.endgame.take() {
            Some(Pending::Commit {
                resume_topic: Some((context, npc, topic)),
                ..
            }) => Some(Pending::Topic {
                context,
                npc,
                topic,
            }),
            _ => None,
        };
    }
}

fn source_soul_reply(intent: &NpcTalkIntent, reply: SoulReply) -> NpcTalkOutcome {
    let Some(lines) = soul_dialogue::reply(reply) else {
        return unknown();
    };
    NpcTalkOutcome {
        unknown: false,
        inventory_changed: false,
        disposition: NpcIntentDisposition::Ok,
        conversation: Some(NpcConversation {
            open: Some((intent.npc_actor, NpcConversationState::Open)),
            lines: lines.to_vec(),
        }),
        window: None,
    }
}

fn unknown() -> NpcTalkOutcome {
    NpcTalkOutcome {
        unknown: true,
        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
    }
}

fn refusal(error: CharacterProgressionError) -> NpcReadRefusal {
    match error {
        CharacterProgressionError::Unavailable(error) => NpcReadRefusal::Durability(error),
        _ => NpcReadRefusal::Stale,
    }
}

/// A failed read before the write, or a write whose holder was refused, issued nothing. The
/// player gets the ordinary refusal and the question stays open, so the same line can be
/// repeated.
fn not_issued(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    intent: &NpcTalkIntent,
    (context, asked): (&Context, Option<Topic>),
    error: NpcReadRefusal,
    stage: &'static str,
) -> NpcTalkOutcome {
    if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&command.game_session_id)
    {
        state.endgame = asked.map(|topic| Pending::Topic {
            context: context.clone(),
            npc: intent.npc_actor,
            topic,
        });
    }
    error.reply(intent, command, stage)
}

fn soul_reply(
    intent: &NpcTalkIntent,
    command: SoulWarCommand,
    result: &SoulWarCommandOutcome,
) -> NpcTalkOutcome {
    if result.result.is_err() {
        return NpcConversations::bank_reply(
            intent,
            "You have not yet completed the task required for this reward.".into(),
        );
    }
    source_soul_reply(
        intent,
        match command {
            SoulWarCommand::Start => SoulReply::Accept,
            SoulWarCommand::Cleanse => SoulReply::Cleansed,
            SoulWarCommand::ReportCompletion => SoulReply::TaskComplete,
        },
    )
}

fn rotten_reply(intent: &NpcTalkIntent, result: &RottenBloodOutcome) -> NpcTalkOutcome {
    let line = match result {
        RottenBloodOutcome::Committed(_) | RottenBloodOutcome::AlreadyCommitted(_) => {
            "Your chosen Rotten Blood taints have been cleansed."
        }
        RottenBloodOutcome::Refused(RottenBloodRefusal::CleanseCooldown { .. }) => {
            "Your next cleansing is still on cooldown."
        }
        RottenBloodOutcome::Refused(RottenBloodRefusal::NothingToCleanse) => {
            "You have no taints of that kind to cleanse."
        }
        RottenBloodOutcome::Refused(_) => "You do not meet the requirements for this cleansing.",
    };
    NpcConversations::bank_reply(intent, line.into())
}

fn mission_request(command: CommandRef, restore: bool) -> QuestTransitionRequest {
    QuestTransitionRequest {
        transition_key: if restore {
            oteryn_gameplay_quests::quest::rotten_blood::RESTORE_DOOR
        } else {
            oteryn_gameplay_quests::quest::rotten_blood::START
        }
        .into(),
        cause: QuestCause::Command(command),
    }
}

fn acknowledgement_request(command: CommandRef) -> QuestTransitionRequest {
    QuestTransitionRequest {
        transition_key: oteryn_gameplay_quests::quest::rotten_blood::ACKNOWLEDGE_CHAIN.into(),
        cause: QuestCause::Command(command),
    }
}

fn acknowledgement_reply(
    intent: &NpcTalkIntent,
    result: &QuestTransitionOutcome,
) -> NpcTalkOutcome {
    let line = match result {
        QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_) => {
            "Defeat all four children of the rotten blood to open the path to Bakragore."
        }
        QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed => {
            "Complete your offerings before undertaking this quest."
        }
    };
    NpcConversations::bank_reply(intent, line.into())
}

pub(super) async fn apply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    step: Step,
    permit: Option<&SpellLanePermit>,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let action = match step.action {
        Action::Reply(line) => return NpcConversations::bank_reply(&intent, line.into()),
        Action::SoulReply(reply) => return source_soul_reply(&intent, reply),
        Action::Held => return unknown(),
        action => action,
    };
    let refused = |error, stage| {
        not_issued(
            admission,
            command,
            &intent,
            (&step.context, step.asked),
            error,
            stage,
        )
    };
    let _owned_permit = if permit.is_none() {
        match admission.queued_spell_lane().await {
            Ok(permit) => Some(permit),
            Err(error) => {
                return refused(super::NpcReadRefusal::Durability(error), "endgame_lane");
            }
        }
    } else {
        None
    };
    let (Some(item_fence), Ok(id)) = (command.item_fence, CommandId::new(command.command_id))
    else {
        return rejected();
    };
    let mut slot = admission
        .revision_sequencer
        .acquire(item_fence.character_id)
        .await;
    let holder_budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let fence = match super::read_npc_quest_fence(admission, command, &holder_budget).await {
        Ok(fence) => fence,
        Err(error) => return refused(error, "endgame_fence"),
    };
    if fence.item_fence() != item_fence {
        return rejected();
    }
    {
        let runtime = admission.runtime.lock().await;
        let Ok(states) = admission.states.spell_states.try_lock() else {
            return rejected();
        };
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, command.game_session_id)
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
    }
    let mutation = match action {
        Action::Torkada(topic) => {
            let level = match admission
                .root
                .read_character_progression(admission.character, fence.character_id)
                .await
            {
                Ok(Some(state))
                    if state.character_revision == fence.expected_character_revision =>
                {
                    state.level
                }
                Ok(_) => {
                    return refused(NpcReadRefusal::Stale, "endgame_level");
                }
                Err(error) => return refused(refusal(error), "endgame_level"),
            };
            if level < oteryn_gameplay_quests::quest::rotten_blood::REQUIRED_LEVEL {
                clear(admission, command.game_session_id);
                return NpcConversations::bank_reply(
                    &intent,
                    "You need at least level 250 to start our mission.".into(),
                );
            }
            let state = match admission
                .root
                .read_rotten_blood_state(admission.character, admission.holder, fence)
                .await
            {
                Ok(state) => state,
                Err(error) => return refused(refusal(error), "endgame_state"),
            };
            if state.access_stage() > 0 {
                Mutation::RottenRestoreDoor
            } else {
                return NpcConversations::bank_reply(
                    &intent,
                    topic
                        .map_or("Ask about our time here, then our mission.", topic_line)
                        .into(),
                );
            }
        }
        Action::SoulTask => {
            let state = match admission
                .root
                .read_soul_war_state(admission.character, admission.holder, fence)
                .await
            {
                Ok(state) => state,
                Err(error) => return refused(refusal(error), "endgame_state"),
            };
            if state.completed() {
                Mutation::Soul(SoulWarCommand::ReportCompletion)
            } else {
                if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() {
                    sessions.entry(command.game_session_id).or_default().endgame =
                        Some(Pending::Topic {
                            context: step.context.clone(),
                            npc: intent.npc_actor,
                            topic: Topic::SoulTask,
                        });
                } else {
                    return unknown();
                }
                return source_soul_reply(&intent, SoulReply::TaskOffer);
            }
        }
        Action::SoulCleanse => {
            let state = match admission
                .root
                .read_soul_war_state(admission.character, admission.holder, fence)
                .await
            {
                Ok(state) => state,
                Err(error) => return refused(refusal(error), "endgame_state"),
            };
            // Crystal lib/quests/soul_war.lua:1250 returns nil without a taint;
            // npc/flickering_soul.lua:184-191 then replies without a mutation.
            if state.defeated_bosses == 0 {
                return source_soul_reply(&intent, SoulReply::Untainted);
            }
            Mutation::Soul(SoulWarCommand::Cleanse)
        }
        Action::Commit(Mutation::RottenAcknowledge) => {
            // Crystal bloodshade_rotten.lua:129-142. The generic Quest writer
            // records only the already-admitted access4 -> acknowledged5 edge.
            let state = match admission
                .root
                .read_rotten_blood_state(admission.character, admission.holder, fence)
                .await
            {
                Ok(state) => state,
                Err(error) => return refused(refusal(error), "endgame_state"),
            };
            match state.access_stage() {
                4 => Mutation::RottenAcknowledge,
                5 => {
                    clear(admission, command.game_session_id);
                    return NpcConversations::bank_reply(&intent,
                        "You have already started this quest. Ask me about taints if you seek cleansing.".into());
                }
                _ => {
                    clear(admission, command.game_session_id);
                    return NpcConversations::bank_reply(
                        &intent,
                        "Complete your offerings before undertaking this quest.".into(),
                    );
                }
            }
        }
        Action::Commit(Mutation::RottenMission) => {
            let state = match admission
                .root
                .read_rotten_blood_state(admission.character, admission.holder, fence)
                .await
            {
                Ok(state) => state,
                Err(error) => return refused(refusal(error), "endgame_state"),
            };
            if state.access_stage() > 0 {
                Mutation::RottenRestoreDoor
            } else {
                Mutation::RottenMission
            }
        }
        Action::Commit(mutation) => mutation,
        Action::Reply(_) | Action::SoulReply(_) | Action::Held => return rejected(),
    };
    let reference = CommandRef::new(command.game_session_id, id);
    let payment = if mutation == Mutation::RottenPurchase {
        match payment::prepare(admission, command, fence, &intent).await {
            Ok(payment) => Some(Box::new(payment)),
            Err(outcome) => return *outcome,
        }
    } else {
        None
    };
    {
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return unknown();
        };
        let state = sessions.entry(command.game_session_id).or_default();
        if matches!(state.endgame, Some(Pending::Commit { .. })) {
            return unknown();
        }
        // Crystal's successful yes and ordinary lore do not clear topic1.
        // Restore the exact conversation context only after a definite receipt.
        let resume_topic = match mutation {
            Mutation::Soul(SoulWarCommand::Start) => {
                Some((step.context.clone(), intent.npc_actor, Topic::SoulTask))
            }
            Mutation::Soul(SoulWarCommand::Cleanse) => match &state.endgame {
                Some(Pending::Topic {
                    context,
                    npc,
                    topic,
                }) => Some((context.clone(), *npc, *topic)),
                _ => None,
            },
            _ => None,
        };
        state.endgame = Some(Pending::Commit {
            fence,
            command: reference,
            mutation,
            intent: intent.clone(),
            payment: payment.clone(),
            resume_topic,
        });
    }
    // A cancelled durable call may still commit. Discard the cached revision
    // before awaiting it so the next slot holder must read the Character root.
    slot.observe_endgame_progression();
    let outcome = match mutation {
        Mutation::Soul(action) => admission
            .root
            .commit_soul_war_command(
                admission.character,
                admission.holder,
                fence,
                reference,
                action,
            )
            .await
            .map(|outcome| soul_reply(&intent, action, &outcome)),
        Mutation::RottenCleanse(mode) => admission
            .root
            .commit_rotten_blood_cleanse(
                admission.character,
                admission.holder,
                fence,
                command.command_id,
                mode,
            )
            .await
            .map(|outcome| rotten_reply(&intent, &outcome)),
        Mutation::RottenMission | Mutation::RottenRestoreDoor => {
            if let Some(catalogue) = admission.quest_catalogue.as_ref() {
                slot.commit_quest_transition(
                    admission.root,
                    admission.character,
                    admission.holder,
                    fence,
                    mission_request(reference, mutation == Mutation::RottenRestoreDoor),
                    std::sync::Arc::clone(catalogue),
                )
                .await
                .map(|outcome| match outcome {
                    QuestTransitionOutcome::Committed(_)
                    | QuestTransitionOutcome::AlreadyCommitted(_) => NpcConversations::bank_reply(
                        &intent,
                        "Your mission has begun. Seek the ancient temple in the Drefian ruins."
                            .into(),
                    ),
                    QuestTransitionOutcome::Refused(_)
                        if mutation == Mutation::RottenRestoreDoor =>
                    {
                        NpcConversations::bank_reply(
                            &intent,
                            "You have already accepted this mission.".into(),
                        )
                    }
                    QuestTransitionOutcome::Refused(_)
                    | QuestTransitionOutcome::ObligationClosed => rejected(),
                })
            } else {
                Err(CharacterProgressionError::AuthorityRejected)
            }
        }
        Mutation::RottenAcknowledge => {
            if let Some(catalogue) = admission.quest_catalogue.as_ref() {
                slot.commit_quest_transition(
                    admission.root,
                    admission.character,
                    admission.holder,
                    fence,
                    acknowledgement_request(reference),
                    std::sync::Arc::clone(catalogue),
                )
                .await
                .map(|outcome| acknowledgement_reply(&intent, &outcome))
            } else {
                Err(CharacterProgressionError::AuthorityRejected)
            }
        }
        Mutation::RottenPurchase => match (admission.quest_catalogue.as_ref(), payment) {
            (Some(catalogue), Some(payment)) => admission
                .root
                .commit_rotten_blood_access_purchase(
                    admission.character,
                    admission.holder,
                    fence,
                    *payment,
                    std::sync::Arc::clone(catalogue),
                )
                .await
                .map(|outcome| payment::reply(&intent, &outcome)),
            _ => Err(CharacterProgressionError::AuthorityRejected),
        },
    };
    slot.observe_endgame_progression();
    drop(slot);
    match outcome {
        Ok(outcome) => {
            finish(admission, command.game_session_id);
            admission
                .refresh_quest_session(command.game_session_id, false)
                .await;
            outcome
        }
        Err(CharacterProgressionError::Unavailable(error)) if error.is_holder_unavailable() => {
            refused(NpcReadRefusal::Durability(error), "endgame_commit")
        }
        Err(CharacterProgressionError::Unavailable(_)) => unknown(),
        Err(_) => {
            clear(admission, command.game_session_id);
            rejected()
        }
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
        .endgame
        .clone()?;
    let Pending::Commit {
        fence,
        command: reference,
        mutation,
        intent,
        payment,
        ..
    } = pending
    else {
        return None;
    };
    if reference.command_id().get() != command.command_id
        || reference.game_session_id() != command.game_session_id
    {
        return None;
    }
    let mut slot = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    // This also covers a second cancellation during receipt reconciliation.
    slot.observe_endgame_progression();
    let result = match mutation {
        Mutation::Soul(action) => admission
            .root
            .reconcile_soul_war_command(admission.character, fence, reference, action)
            .await
            .map(|result| result.map(|result| soul_reply(&intent, action, &result))),
        Mutation::RottenCleanse(mode) => admission
            .root
            .reconcile_rotten_blood_cleanse(admission.character, fence, command.command_id, mode)
            .await
            .map(|result| result.map(|result| rotten_reply(&intent, &result))),
        Mutation::RottenMission | Mutation::RottenRestoreDoor => admission
            .root
            .reconcile_character_quest_transition(
                admission.character,
                fence.character_id,
                mission_request(reference, mutation == Mutation::RottenRestoreDoor),
            )
            .await
            .map(|result| {
                result.map(|_| {
                    NpcConversations::bank_reply(
                        &intent,
                        "Your mission has begun. Seek the ancient temple in the Drefian ruins."
                            .into(),
                    )
                })
            }),
        Mutation::RottenAcknowledge => admission
            .root
            .reconcile_character_quest_transition(
                admission.character,
                fence.character_id,
                acknowledgement_request(reference),
            )
            .await
            .map(|result| {
                result.map(|_| {
                    NpcConversations::bank_reply(&intent,
            "Defeat all four children of the rotten blood to open the path to Bakragore.".into())
                })
            }),
        Mutation::RottenPurchase => match payment {
            Some(payment) => admission
                .root
                .reconcile_rotten_blood_access_purchase(admission.character, fence, *payment)
                .await
                .map(|result| result.map(|outcome| payment::reply(&intent, &outcome))),
            None => Err(CharacterProgressionError::AuthorityRejected),
        },
    };
    drop(slot);
    match result {
        Ok(result) => {
            if result.is_some() {
                finish(admission, command.game_session_id);
            } else {
                clear(admission, command.game_session_id);
            }
            admission
                .refresh_quest_session(command.game_session_id, false)
                .await;
            Some(result.unwrap_or_else(|| NpcTalkOutcome::only(NpcIntentDisposition::Rejected)))
        }
        Err(_) => Some(unknown()),
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn endgame_npc_requires_its_exact_confirmed_topic_and_npc() {
        assert!(choose("oteryn:npc.flickering_soul", "yes", None).is_none());
        assert!(choose("oteryn:npc.bloodshade_rotten", "yes", Some(Topic::SoulTask)).is_none());
        assert!(matches!(
            choose("oteryn:npc.torkada", "mission", None),
            Some((None, Action::Torkada(None)))
        ));
        assert!(choose("oteryn:npc.bloodshade_sacrifice", "yes", None).is_none());
        assert!(matches!(
            choose(
                "oteryn:npc.bloodshade_sacrifice",
                "yes",
                Some(Topic::SacrificeDetour)
            ),
            Some((Some(Topic::SacrificeConfirm), Action::Reply(_)))
        ));
        assert!(matches!(
            choose(
                "oteryn:npc.bloodshade_sacrifice",
                "yes",
                Some(Topic::SacrificeConfirm)
            ),
            Some((None, Action::Commit(Mutation::RottenPurchase)))
        ));
        assert!(choose("oteryn:npc.flickering_soul_fake", "taints", None).is_none());
        assert!(matches!(
            choose("oteryn:npc.flickering_soul", "yes", Some(Topic::SoulTask)),
            Some((None, Action::Commit(Mutation::Soul(SoulWarCommand::Start))))
        ));
        for mode in [CleanseMode::Regular, CleanseMode::All] {
            assert!(
                matches!(choose("oteryn:npc.bloodshade_rotten", "yes", Some(Topic::ConfirmCleanse(mode))),
                Some((None, Action::Commit(Mutation::RottenCleanse(found)))) if found == mode)
            );
        }
        assert!(matches!(
            choose(
                "oteryn:npc.bloodshade_rotten",
                "no",
                Some(Topic::ConfirmCleanse(CleanseMode::All))
            ),
            Some((None, Action::Reply(_)))
        ));
    }

    /// W11, run 51326690237: a busy holder before the write ended the session as unknown.
    #[test]
    fn a_failed_read_before_the_write_is_an_ordinary_refusal() -> Result<(), String> {
        use crate::durability::DurabilityError;
        let command = UseCommand {
            game_session_id: GameSessionId::decode(&[
                1, 0, 0, 0, 0, 7, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7,
            ])
            .map_err(|error| format!("{error:?}"))?,
            command_id: 7,
            item_fence: None,
        };
        let intent = NpcTalkIntent {
            npc_actor: EntityRef {
                identity: Default::default(),
                generation: 1,
            },
            text: "yes".into(),
        };
        for (error, disposition) in [
            (
                CharacterProgressionError::Unavailable(DurabilityError::RootNotReady),
                NpcIntentDisposition::RateLimited,
            ),
            (
                CharacterProgressionError::CharacterRevisionMismatch,
                NpcIntentDisposition::Stale,
            ),
        ] {
            let outcome = refusal(error).reply(&intent, command, "endgame_state");
            assert!(!outcome.unknown);
            assert_eq!(outcome.disposition, disposition);
        }
        Ok(())
    }

    #[test]
    fn rotten_chain_acknowledgement_is_bound_to_the_rotten_bloodshade() {
        assert!(matches!(
            choose("oteryn:npc.bloodshade_rotten", "quest", None),
            Some((None, Action::Commit(Mutation::RottenAcknowledge)))
        ));
        for npc in [
            "oteryn:npc.bloodshade_sacrifice",
            "oteryn:npc.torkada",
            "oteryn:npc.bloodshade_rotten_fake",
        ] {
            assert!(!matches!(
                choose(npc, "quest", None),
                Some((_, Action::Commit(Mutation::RottenAcknowledge)))
            ));
        }
        assert!(choose("oteryn:npc.bloodshade_rotten", "yes", None).is_none());
    }
    #[test]
    fn soul_war_native_npc_recognizes_source_lore_before_task() {
        // Crystal201189f npc/flickering_soul.lua:62 precedes :122.
        let before_task = choose("oteryn:npc.flickering_soul", "living task", None);
        assert!(
            before_task.is_some(),
            "source lore must reach the native NPC caller"
        );
        assert!(!matches!(before_task, Some((_, Action::SoulTask))));
        assert!(choose("oteryn:npc.flickering_soul", "peace", None).is_some());
        assert!(choose("oteryn:npc.flickering_soul", "shards", None).is_some());
        assert!(matches!(
            choose("oteryn:npc.flickering_soul", "please task", None),
            Some((_, Action::SoulTask))
        ));
        // Crystal data/npclib/npc.lua:13-20 excludes word-internal matches.
        assert!(choose("oteryn:npc.flickering_soul", "immortal", None).is_none());
        assert!(choose("oteryn:npc.flickering_soul_fake", "peace", None).is_none());
    }
}
