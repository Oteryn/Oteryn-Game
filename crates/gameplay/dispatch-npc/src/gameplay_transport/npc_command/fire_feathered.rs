//! Guardian is the retained native NPC, never an invented boss.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::quest_dialogue::{self, Choice, Step};
use super::*;
use oteryn_gameplay_quests::quest::fire_feathered_native as quest;
pub(super) mod guide;

pub(super) fn prepare<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    guide_reply: Option<&str>,
) -> Option<Step> {
    quest_dialogue::prepare(
        admission,
        actor,
        command,
        intent,
        runtime,
        |context, _, _, tracks| {
            if let Some(line) = guide_reply
                && guide::is_guide(&context.2)
            {
                return Some(Choice {
                    transition: None,
                    next_topic: None,
                    reply: vec![line.into()],
                });
            }
            if context.2 != ORB_DIALOGUE.npc
                || !service_context::at_placement(
                    runtime,
                    actor,
                    command.game_session_id,
                    intent.npc_actor,
                    quest::GUARDIAN_NATIVE_POSITION,
                )
            {
                return None;
            }
            let text = intent.text.trim().to_ascii_lowercase();
            if !ORB_DIALOGUE.topics.contains(&text.as_str()) {
                return None;
            }
            let energies = quest::tracks();
            let returned = energies
                .iter()
                .filter(|track| tracks.get(**track) == Some(&quest::CHARGED))
                .count();
            // Explicit Fire-Feathered help is available before any orb is returned.
            if returned == 0 && !ORB_DIALOGUE.help.contains(&text.as_str()) {
                return None;
            }
            let complete = returned == energies.len();
            let reply = if complete {
                ORB_DIALOGUE.complete
            } else {
                ORB_DIALOGUE.instructions
            };
            Some(Choice {
                transition: complete.then(|| {
                    if tracks.get(quest::PERSONAL_COMPLETION) == Some(&quest::CHARGED) {
                        quest::COMPLETE.into()
                    } else {
                        quest::CLAIM.into()
                    }
                }),
                next_topic: None,
                reply: vec![reply.into()],
            })
        },
    )
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OrbDialogue<'a> {
    topics: [&'a str; 5],
    help: [&'a str; 2],
    npc: &'a str,
    complete: &'a str,
    instructions: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ORB_DIALOGUE: std::sync::LazyLock<OrbDialogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/fire-feathered.json"
    ))
    .expect("invalid fire-feathered content")
});

#[test]
fn loads_orb_dialogue() {
    assert!(
        ORB_DIALOGUE
            .help
            .iter()
            .all(|word| ORB_DIALOGUE.topics.contains(word))
    );
}
