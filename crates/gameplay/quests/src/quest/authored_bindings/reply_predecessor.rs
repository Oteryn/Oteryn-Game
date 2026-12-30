//! A corrected carried-use reply changes the serialized authored binding.
//! Rebuild that binding only when the complete replacement reply matches.
use super::{BoundQuest, Trigger};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    quest: String,
    transition: String,
    previous: Vec<String>,
    current: Vec<String>,
}

static CORRECTIONS: LazyLock<Result<Vec<Correction>, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/authoring/previous-carried-replies.json"
    ))
    .map_err(|error| error.to_string())
});

pub(super) fn previous(quest: &BoundQuest) -> Result<Option<BoundQuest>, String> {
    let rows = CORRECTIONS.as_ref().map_err(Clone::clone)?;
    let Some(row) = rows.iter().find(|row| row.quest == quest.quest) else {
        return Ok(None);
    };
    let mut previous = quest.clone();
    for stage in &mut previous.stages {
        if let Trigger::CarriedUse { callback } = &mut stage.trigger
            && callback.key == row.transition
            && callback.reply == row.current
        {
            callback.reply.clone_from(&row.previous);
            return Ok(Some(previous));
        }
    }
    Ok(None)
}
