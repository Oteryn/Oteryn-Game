//! Render the donor's journal from the already-earned Oteryn milestones.
use super::QuestLogFacts;

const STAGE: &str = "oteryn:quest-progress/chosen/travelling-trader/stage";
const SOURCE_PREFIX: &str = "oteryn:quest-progress/quest/u8_1/the_travelling_trader/mission";

// Crystal 201189f8 data-global/lib/core/quests.lua:4009–4101 supplies the
// journal values. The milestones are the chosen trader callbacks and parcel Use.
// The chosen route starts with the trophy hand-in, then opens each following task
// at the preceding hand-in. It has no separate Rashid acceptance for those legs.
// Crystal writers: npc/rashid.lua:113,131–227, npc/willard.lua:68–79,
// npc/snake_eye.lua:62–65, npc/miraia.lua:122–162, npc/briasol.lua:67–79,
// npc/uzgod.lua:83–126, scripts/actions/other/others/quest_system2.lua:23–27.
pub(super) fn journal_value(track: &str, value: i64, facts: &(impl QuestLogFacts + ?Sized)) -> i64 {
    let Some(mission) = track.strip_prefix(SOURCE_PREFIX) else {
        return value;
    };
    let Some(stage @ 1..=13) = facts.track_value(STAGE) else {
        return value;
    };
    let earned = match mission {
        "01" => 2,
        "02" => stage.min(5),
        "03" => (stage - 4).clamp(0, 3),
        "04" => (stage - 6).clamp(0, 3),
        "05" => (stage - 8).clamp(0, 3),
        "06" => (stage - 10).clamp(0, 2),
        "07" => i64::from(stage == 13),
        _ => return value,
    };
    value.max(earned)
}
