//! Marvin uses the existing NPC conversation, reward writer and command receipt.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::quest_dialogue::{self, Choice, Step, Topic};
use super::*;
use oteryn_gameplay_world_change::owner::civic::{Election, rathleton};
use std::collections::BTreeMap;

const MENU: u16 = 410;
const CHOICE: u16 = 411;
const AMOUNT: u16 = 412;
const CONFIRM: u16 = 413;

pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    results: Option<Vec<String>>,
) -> Option<Step> {
    let election = rathleton()?;
    let text = intent.text.trim().to_ascii_lowercase();
    quest_dialogue::prepare(
        admission,
        actor,
        command,
        intent,
        runtime,
        |context, topic, _, tracks| {
            (context.2 == election.npc).then_some(())?;
            if text == "results" {
                return Some(Choice {
                    transition: None,
                    next_topic: None,
                    reply: results?,
                });
            }
            select(election, &text, topic, tracks)
        },
    )
    .map(|step| {
        step.with_failure_reply(
            vec![
                "The vote or promotion could not be recorded. Check your voting rights and rank."
                    .into(),
            ],
            None,
        )
    })
}

pub(super) async fn results(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Vec<String> {
    let Ok(Some(fence)) = admission
        .observed_quest_fence(command.game_session_id)
        .await
    else {
        return vec!["The results are unavailable.".into()];
    };
    let Ok(results) = admission
        .root
        .observe_civic_results(admission.character, admission.holder, fence)
        .await
    else {
        return vec!["The results are unavailable.".into()];
    };
    results
        .into_iter()
        .map(|(topic, choice)| format!("{topic}: {choice}."))
        .collect()
}

fn select(
    election: &Election,
    text: &str,
    topic: &Topic,
    tracks: &BTreeMap<String, i64>,
) -> Option<Choice> {
    let rank = tracks.get(&election.rank_track).copied().unwrap_or(0);
    let spent = tracks.get(&election.spent_track).copied().unwrap_or(0);
    let rights = tracks.get(&election.rights).copied().unwrap_or(0).max(0);
    let at = |number, value| Topic { number, value };
    let reply = |message, next_topic| {
        Some(Choice {
            transition: None,
            next_topic: Some(next_topic),
            reply: vec![message],
        })
    };
    let value = topic.value.as_deref().unwrap_or("");
    match (text, topic.number) {
        ("voting", _) => reply(
            "Ask me about your amount, rank status, a voting topic, or the latest results.".into(),
            MENU.into(),
        ),
        ("amount", MENU) => reply(format!("You have {rights} voting rights."), MENU.into()),
        ("topic", MENU) => {
            let topics = election
                .topics
                .iter()
                .filter(|t| t.rank <= rank)
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            reply(format!("You may vote on {topics}."), MENU.into())
        }
        ("status", MENU) => {
            let title = usize::try_from(rank)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| election.ranks.get(n))
                .map_or("Unranked", |r| r.title.as_str());
            let status = format!("{title}. You have cast {spent} votes.");
            if tracks.get(&election.journal_track) == Some(&1) {
                reply(status, MENU.into())
            } else {
                reply(
                    format!("{status} Add this to your quest log? Say yes or no."),
                    at(CONFIRM, Some(election.journal_transition.clone())),
                )
            }
        }
        ("promotion", MENU | 0) => {
            if let Some(next) = election.promotion(rank, spent) {
                reply(
                    format!("Promote you to {}? Say yes or no.", next.title),
                    at(CONFIRM, Some(next.transition.clone())),
                )
            } else {
                reply("You have no promotion available.".into(), MENU.into())
            }
        }
        ("no", CONFIRM) => reply("Very well.".into(), MENU.into()),
        ("yes", CONFIRM) => {
            let success = if value == election.journal_transition {
                "You can now check your civic rank in the quest log.".into()
            } else if let Some(ballot) = election.ballot(value) {
                format!("You cast {} vote(s) for {}.", ballot.amount, ballot.choice)
            } else {
                let next = election
                    .promotion(rank, spent)
                    .filter(|next| next.transition == value)?;
                format!("You have been promoted to {}.", next.title)
            };
            Some(Choice {
                transition: Some(value.into()),
                next_topic: Some(MENU.into()),
                reply: vec![success],
            })
        }
        (_, MENU) => {
            let selected = election.topics.iter().find(|entry| entry.key == text)?;
            if rank < selected.rank {
                return reply(
                    "Your civic rank does not qualify for that topic.".into(),
                    MENU.into(),
                );
            }
            reply(
                format!("Choose {}.", selected.choices.join(", ")),
                at(CHOICE, Some(text.into())),
            )
        }
        (_, CHOICE) => {
            let selected = election.topics.iter().find(|entry| entry.key == value)?;
            let choice = selected.choices.iter().find(|choice| *choice == text)?;
            let available = election
                .ballots
                .iter()
                .filter(|b| b.topic == value && b.choice == *choice && b.amount <= rights)
                .map(|b| b.amount.to_string())
                .collect::<Vec<_>>();
            if available.is_empty() {
                return reply(
                    "Earn voting rights by helping Oramond first.".into(),
                    MENU.into(),
                );
            }
            reply(
                format!(
                    "How many votes for {choice}? Choose {}.",
                    available.join(", ")
                ),
                at(AMOUNT, Some(format!("{value}/{choice}"))),
            )
        }
        (_, AMOUNT) => {
            let (topic, choice) = value.split_once('/')?;
            let amount = text.parse::<i64>().ok()?;
            let ballot = election.ballots.iter().find(|ballot| {
                ballot.topic == topic && ballot.choice == choice && ballot.amount == amount
            })?;
            if amount > rights {
                return reply("You do not have enough voting rights.".into(), MENU.into());
            }
            reply(
                format!("Cast {amount} vote(s) for {choice}? Say yes or no."),
                at(CONFIRM, Some(ballot.transition.clone())),
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rathleton_civic_confirmation_binds_topic_choice_and_amount() -> Result<(), String> {
        let election = rathleton().ok_or("election")?;
        let tracks = BTreeMap::from([(election.rights.clone(), 50)]);
        let step = |text, topic: &Topic| select(election, text, topic, &tracks).ok_or("dialogue");
        let menu = step("voting", &Topic::default())?
            .next_topic
            .ok_or("menu")?;
        assert!(step("yes", &menu).is_err());
        assert_eq!(step("dungeon", &menu)?.next_topic, Some(menu.clone()));
        let choice = step("shortcut", &menu)?.next_topic.ok_or("choice")?;
        let amount = step("fungi", &choice)?.next_topic.ok_or("amount")?;
        assert!(step("yes", &amount).is_err());
        let confirm = step("50", &amount)?.next_topic.ok_or("confirm")?;
        let committed = step("yes", &confirm)?.transition.ok_or("receipt")?;
        let ballot = election.ballot(&committed).ok_or("ballot")?;
        assert_eq!(
            (ballot.topic.as_str(), ballot.choice.as_str(), ballot.amount),
            ("shortcut", "fungi", 50)
        );
        Ok(())
    }
}
