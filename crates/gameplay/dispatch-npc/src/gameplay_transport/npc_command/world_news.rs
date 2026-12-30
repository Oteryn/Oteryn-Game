//! Informational replies only. Existing reward owners still handle all exchanges.
use super::*;
use crate::durability::world_event::news::Status;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Question {
    pub change: String,
    speakers: Vec<String>,
    keyword: String,
    #[serde(default)]
    alternate: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    details: Vec<Detail>,
    available: Option<String>,
    following: Option<String>,
    #[serde(default)]
    stages: std::collections::BTreeMap<u8, String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Detail {
    stage: u8,
    lane: usize,
    #[serde(default)]
    minimum: u64,
    #[serde(default)]
    minimum_age: u64,
    line: String,
}

pub(super) fn question(speaker: &str, text: &str) -> Option<&'static Question> {
    static QUESTIONS: LazyLock<Result<Vec<Question>, serde_json::Error>> = LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/world-news.json"
        ))
    });
    QUESTIONS.as_ref().ok()?.iter().find(|row| {
        (row.keyword.eq_ignore_ascii_case(text.trim())
            && row.speakers.iter().any(|key| key == speaker))
            || row
                .alternate
                .get(speaker)
                .is_some_and(|word| word.eq_ignore_ascii_case(text.trim()))
    })
}

pub(super) async fn reply<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    command: host::UseCommand,
    question: &'static Question,
) -> Result<Option<Vec<String>>, ()> {
    let fence = command.item_fence.ok_or(())?;
    if fence.game_session_id != command.game_session_id {
        return Err(());
    }
    if admission.reset_epoch == 0 {
        return Ok(None);
    }
    let status = admission
        .root
        .npc_world_news(
            admission.character,
            admission.holder,
            fence,
            admission.reset_epoch,
            &question.change,
        )
        .await
        .map_err(|_| ())?;
    let mut extra = None;
    let line = match status {
        Some(Status::Available) => question.available.as_ref().ok_or(())?,
        Some(Status::Following) => question.following.as_ref().ok_or(())?,
        Some(Status::Stage { stage, counts, age }) => {
            for detail in question.details.iter().filter(|row| row.stage == stage) {
                let count = *counts.get(detail.lane).ok_or(())?;
                if count >= detail.minimum && age >= detail.minimum_age {
                    extra = Some(detail.line.replace("{count}", &count.to_string()));
                    break;
                }
            }
            question.stages.get(&stage).ok_or(())?
        }
        None => return Ok(None),
    };
    let name = admission
        .host
        .chat()
        .speaker_name(command.game_session_id)
        .ok_or(())?;
    let mut lines = vec![oteryn_gameplay_npc::quest_greetings::render_player_name(
        line, &name,
    )];
    lines.extend(extra);
    Ok(Some(lines))
}
