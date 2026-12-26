//! Orockle's full-objective turn-in selects existing fenced QuestState transitions.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::quest_dialogue::{self, Choice, Step};
use super::*;
use crate::durability::DurabilityError;
use oteryn_gameplay_quests::quest::hive_access::BUY;
use oteryn_gameplay_quests::quest::shared_world_progress::{BINDINGS, SharedAction};
use oteryn_gameplay_world_change::{counter::CounterKind, owner::is_active};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::hive_shared::NPC;

mod scent;

pub(super) async fn scent_offer_open<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
) -> Result<bool, DurabilityError> {
    if !scent::offer_keyword(&intent.text.trim().to_ascii_lowercase()) {
        return Ok(false);
    }
    {
        let runtime = admission.runtime.lock().await;
        if !admission
            .host
            .npc_conversations()
            .current_npc(
                admission.host.chat(),
                &runtime,
                actor,
                command.game_session_id,
                intent,
            )
            .is_some_and(|context| context.2 == NPC)
        {
            return Ok(false);
        }
    }
    // Advisory for the quote. The durable purchase checks the active stage again.
    admission
        .root
        .world_changes(admission.world_id, admission.reset_epoch)
        .await
        .map(|day| {
            day.is_some_and(|day| {
                is_active(&day, CounterKind::HiveBorn.key())
                    && day.counter_stages[CounterKind::HiveBorn.index()] >= 2
            })
        })
}

pub(super) fn prepare<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    scent_open: Result<bool, DurabilityError>,
) -> Option<Step> {
    let mut failure_reply = Vec::new();
    let mut stage_unavailable = false;
    quest_dialogue::prepare(
        admission,
        actor,
        command,
        intent,
        runtime,
        |context, topic, _, tracks| {
            if context.2 != NPC {
                return None;
            }
            let text = intent.text.trim().to_ascii_lowercase();
            match scent::select(&text, topic, tracks, scent_open) {
                Ok(Some(choice)) => {
                    if choice.transition.as_deref() == Some(BUY) {
                        failure_reply.push("I can only treat your scent while the Hive is open and you have fifty Favour Points.".into());
                    }
                    return Some(choice);
                }
                Ok(None) => {}
                Err(_) => {
                    stage_unavailable = true;
                    return Some(Choice {
                        transition: None,
                        next_topic: None,
                        reply: vec!["I cannot check whether the Hive is open right now. Please try again.".into()],
                    });
                }
            }
            if matches!(
                text.as_str(),
                "outfit" | "addon" | "war experience" | "war exp"
            ) {
                return Some(Choice {
                    transition: None,
                    next_topic: None,
                    reply: vec!["When the western tower opens, take an active scent to the insectoid remains. Your missions earn War Experience. The outfit and its addons require totals of 300, 500 and 1,000 points.".into()],
                });
            }
            let labels = [
                "antenna",
                "digestion",
                "chitin",
                "pores",
                "kollos",
                "monolith",
            ];
            if let Some(index) = labels.iter().position(|label| text == *label) {
                // The durable owner distinguishes an active mission in this
                // cycle from stale progress that must restart in a new cycle.
                return Some(Choice{transition:Some(oteryn_gameplay_quests::quest::shared_world_progress::accept_key(index)),next_topic:None,reply:vec!["Mission accepted. Ask for trade to buy its reusable tools. Report after completing every objective; dissolved chitin requires eight crawler collections and eight swarmer-drum gatherings.".into()]});
            }
            if !matches!(text.as_str(), "mission" | "report" | "completed" | "yes") {
                return None;
            }
            let completed = BINDINGS.iter().find(|binding| {
                matches!(binding.action, SharedAction::HiveTask(task) if tracks.get(oteryn_gameplay_quests::quest::shared_world_progress::ACTIVE_TRACKS[usize::from(task)]).copied().unwrap_or(0)==1)
                    && tracks.get(binding.track).copied().unwrap_or(0) == binding.required
                    && (binding.action!=SharedAction::HiveTask(2) || tracks.get(oteryn_gameplay_quests::quest::shared_world_progress::HATCHLINGS_TRACK).copied().unwrap_or(0)==8)
            });
            Some(Choice{transition:completed.map(|binding|binding.key.into()),next_topic:None,reply:vec![if completed.is_some(){"Your completed mission has weakened the Hive."}else{"Complete one mission before reporting: blind eight antennae, disrupt seven blobs, collect eight dissolved chitin, stuff seven pores, kill nine Kollos, or destroy five monoliths."}.into()]})
        },
    )
    .map(|step| {
        if stage_unavailable {
            step.with_refusal(true)
        } else {
            step.retire_offer_on_topic_exit(BUY).with_failure_reply(failure_reply, None)
        }
    })
}
