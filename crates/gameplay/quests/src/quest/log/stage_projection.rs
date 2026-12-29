//! Display an existing mission from another progression track without changing either save.
use super::{PROJECTIONS, QuestLogFacts};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Projection {
    source: String,
    values: Vec<i64>,
}

pub(super) fn journal_value(track: &str, saved: i64, facts: &(impl QuestLogFacts + ?Sized)) -> i64 {
    let Some(row) = PROJECTIONS
        .as_ref()
        .ok()
        .and_then(|data| data.stage_projections.get(track))
    else {
        return saved;
    };
    facts
        .track_value(&row.source)
        .and_then(|stage| usize::try_from(stage).ok())
        .and_then(|index| row.values.get(index))
        .map_or(saved, |&projected| saved.max(projected))
}
