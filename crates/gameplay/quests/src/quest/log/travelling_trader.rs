//! Render the donor's journal from the already-earned Oteryn milestones.
use super::QuestLogFacts;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mission {
    pub(super) mission: String,
    offset: i64,
    pub(super) minimum: i64,
    pub(super) maximum: i64,
}

// Crystal 201189f8 data-global/lib/core/quests.lua:4009–4101 supplies the
// journal values. The milestones are the chosen trader callbacks and parcel Use.
// The chosen route starts with the trophy hand-in, then opens each following task
// at the preceding hand-in. It has no separate Rashid acceptance for those legs.
// Crystal writers: npc/rashid.lua:113,131–227, npc/willard.lua:68–79,
// npc/snake_eye.lua:62–65, npc/miraia.lua:122–162, npc/briasol.lua:67–79,
// npc/uzgod.lua:83–126, scripts/actions/other/others/quest_system2.lua:23–27.
pub(super) fn journal_value(track: &str, value: i64, facts: &(impl QuestLogFacts + ?Sized)) -> i64 {
    let Ok(data) = super::PROJECTIONS.as_ref() else {
        return value;
    };
    let Some(mission) = track.strip_prefix(&data.trader_prefix) else {
        return value;
    };
    let Some(stage) = facts.track_value(&data.trader_stage) else {
        return value;
    };
    if !(data.trader_first..=data.trader_last).contains(&stage) {
        return value;
    }
    let Some(row) = data
        .trader_missions
        .iter()
        .find(|row| row.mission == mission)
    else {
        return value;
    };
    value.max(
        stage
            .saturating_sub(row.offset)
            .clamp(row.minimum, row.maximum),
    )
}
