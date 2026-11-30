use super::{AchievementProgress, rule_for_key};

pub(super) fn trumpet_progress(item_id: u32) -> Option<AchievementProgress> {
    if item_id != 6572 {
        return None;
    }
    // TibiaWiki BR documents the trumpet as an alternate way to reach the hat's goal
    // in Party Animal (Achievement), revision 337689.
    rule_for_key("oteryn:item.tibia.i6578")?
        .achievement_progress
        .clone()
}
