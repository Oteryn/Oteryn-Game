//! Authored World-change lines shared by the World Board and the Towncryer.
use super::*;
use oteryn_gameplay_world_change::announcements::{Texts, is_live, on_day};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;

/// The texts of the changes active now, in key order. The saved day answers for itself;
/// only a change with its own state row is looked up.
pub(super) async fn active_lines(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    day: &DailyWorldChanges,
    texts: &'static Texts,
) -> Result<Vec<&'static str>, DurabilityError> {
    let mut lines = Vec::new();
    for (key, text) in texts {
        let active = if is_live(key) {
            change_active(tx, world, key).await?
        } else {
            on_day(day, key)
        };
        if active {
            lines.push(text.as_str());
        }
    }
    Ok(lines)
}
