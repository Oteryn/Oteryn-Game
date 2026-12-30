//! Marvin uses the existing NPC conversation, reward writer and command receipt.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::quest_dialogue::{self, Choice, Step, Topic};
use super::*;
use crate::gameplay_transport::npc_command::dialogue::quests::TEXT as LINES;
use oteryn_gameplay_world_change::owner::civic::{Election, rathleton};
use std::collections::BTreeMap;

const MENU: u16 = 410;
const CHOICE: u16 = 411;
const AMOUNT: u16 = 412;
const CONFIRM: u16 = 413;

pub(super) fn prepare<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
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
    .map(|step| step.with_failure_reply(vec![LINES.rathleton_refused.into()], None))
}

pub(super) async fn results<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
) -> Vec<String> {
    let Ok(Some(fence)) = admission
        .observed_quest_fence(command.game_session_id)
        .await
    else {
        return vec![LINES.rathleton_unavailable.into()];
    };
    let Ok(results) = admission
        .root
        .observe_civic_results(admission.character, admission.holder, fence)
        .await
    else {
        return vec![LINES.rathleton_unavailable.into()];
    };
    results
        .into_iter()
        .map(|(topic, choice)| LINES.rathleton_result.render([&topic, &choice]))
        .collect()
}

// Marvin's journal confirmation already belongs to the authored reward.
fn journal_reply() -> Option<&'static str> {
    static LINE: std::sync::LazyLock<Option<&str>> = std::sync::LazyLock::new(|| {
        let election = rathleton()?;
        let callbacks =
            oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks().ok()?;
        let callback = callbacks
            .iter()
            .find(|row| row.key == election.journal_transition)?;
        let [line] = callback.reply.as_slice() else {
            return None;
        };
        Some(line.as_str())
    });
    *LINE
}

// Rathleton Quest/Spoiler, voting recommendations and promotion transcripts.
// Resolve synonyms only inside their menu. Receipts always use the canonical ballot.
#[derive(serde::Deserialize)]
struct VotingAliases {
    topics: BTreeMap<String, String>,
    choices: BTreeMap<String, BTreeMap<String, String>>,
}

static ALIASES: std::sync::LazyLock<Option<VotingAliases>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/rathleton-voting.json"
    ))
    .ok()
});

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
        ("voting", _) => reply(LINES.rathleton_menu.into(), MENU.into()),
        ("amount", MENU) => reply(LINES.rathleton_rights.render([&rights]), MENU.into()),
        ("topic", MENU | 0) => {
            let topics = election
                .topics
                .iter()
                .filter(|t| t.rank <= rank)
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            reply(LINES.rathleton_topics.render([&topics]), MENU.into())
        }
        ("status", MENU | 0) => {
            let title = usize::try_from(rank)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| election.ranks.get(n))
                .map_or(LINES.rathleton_unranked, |r| r.title.as_str());
            let status = LINES.rathleton_status.render([&title, &spent]);
            if tracks.get(&election.journal_track) == Some(&1) {
                reply(status, MENU.into())
            } else {
                reply(
                    LINES.rathleton_journal_offer.render([&status]),
                    at(CONFIRM, Some(election.journal_transition.clone())),
                )
            }
        }
        ("promotion", MENU | 0) => {
            if let Some(next) = election.promotion(rank, spent) {
                reply(
                    LINES.rathleton_promotion_offer.render([&next.title]),
                    at(CONFIRM, Some(next.transition.clone())),
                )
            } else {
                reply(LINES.rathleton_no_promotion.into(), MENU.into())
            }
        }
        ("no", CONFIRM) => reply(LINES.rathleton_decline.into(), MENU.into()),
        ("yes", CONFIRM) => {
            let success = if value == election.journal_transition {
                journal_reply()?.to_owned()
            } else if let Some(ballot) = election.ballot(value) {
                LINES
                    .rathleton_vote
                    .render([&ballot.amount, &ballot.choice])
            } else {
                let next = election
                    .promotion(rank, spent)
                    .filter(|next| next.transition == value)?;
                LINES.rathleton_promoted.render([&next.title])
            };
            Some(Choice {
                transition: Some(value.into()),
                next_topic: Some(MENU.into()),
                reply: vec![success],
            })
        }
        (_, MENU) => {
            let text = ALIASES
                .as_ref()?
                .topics
                .get(text)
                .map_or(text, String::as_str);
            let selected = election.topics.iter().find(|entry| entry.key == text)?;
            if rank < selected.rank {
                return reply(LINES.rathleton_rank.into(), MENU.into());
            }
            reply(
                LINES
                    .rathleton_choices
                    .render([&selected.choices.join(", ")]),
                at(CHOICE, Some(text.into())),
            )
        }
        (_, CHOICE) => {
            let selected = election.topics.iter().find(|entry| entry.key == value)?;
            let text = ALIASES
                .as_ref()?
                .choices
                .get(value)
                .and_then(|aliases| aliases.get(text))
                .map_or(text, String::as_str);
            let choice = selected.choices.iter().find(|choice| *choice == text)?;
            let available = election
                .ballots
                .iter()
                .filter(|b| b.topic == value && b.choice == *choice && b.amount <= rights)
                .map(|b| b.amount.to_string())
                .collect::<Vec<_>>();
            if available.is_empty() {
                return reply(LINES.rathleton_earn.into(), MENU.into());
            }
            reply(
                LINES
                    .rathleton_amount
                    .render([&choice, &available.join(", ")]),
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
                return reply(LINES.rathleton_insufficient.into(), MENU.into());
            }
            reply(
                LINES.rathleton_confirm.render([&amount, &choice]),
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
        assert_eq!(step("bosses", &menu)?.next_topic, Some(menu.clone()));
        let aliases = ALIASES.as_ref().ok_or("voting aliases")?;
        let ranked = BTreeMap::from([
            (election.rights.clone(), 1),
            (election.rank_track.clone(), 4),
        ]);
        let choose = |text, topic: &Topic| {
            select(election, text, topic, &ranked)
                .and_then(|choice| choice.next_topic)
                .ok_or("missing voting prompt")
        };
        assert_eq!(choose("topic", &Topic::default())?, menu);
        for (alias, key) in &aliases.topics {
            assert_eq!(choose(alias, &menu)?, choose(key, &menu)?);
        }
        for (key, options) in &aliases.choices {
            let prompt = choose(key, &menu)?;
            for (alias, name) in options {
                assert_eq!(choose(alias, &prompt)?, choose(name, &prompt)?);
            }
        }
        assert!(choose("wrath of evil", &choose("shortcut", &menu)?).is_err());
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
