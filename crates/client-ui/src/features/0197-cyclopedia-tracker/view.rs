use super::CyclopediaTrackerPanel;
use std::fmt::Write;
#[must_use]
pub fn panel_text(panel: &CyclopediaTrackerPanel) -> String {
    let mut out = String::from(if panel.boss {
        tr!("Bosstiary tracker\n")
    } else {
        tr!("Bestiary tracker\n")
    });
    if let Some(snapshot) = &panel.snapshot {
        for e in &snapshot.entries {
            let _ = lwriteln!(
                out,
                "{}: {} kills ({} / {} / {}){}",
                e.creature_key,
                e.kill_count,
                e.thresholds[0],
                e.thresholds[1],
                e.thresholds[2],
                if e.completed { " complete" } else { "" }
            );
        }
    } else {
        out.push_str(tr!("No server snapshot yet\n"))
    }
    if let Some(f) = panel.feedback {
        let _ = writeln!(out, "{f}");
    }
    out
}

/// The widget keeps its own snapshot even while the command editor displays bosses.
pub fn bestiary_rows(
    panel: &CyclopediaTrackerPanel,
) -> Vec<&oteryn_client_runtime::cyclopedia_tracker::TrackerEntry> {
    tracker_rows(panel, false)
}

pub fn tracker_rows(
    panel: &CyclopediaTrackerPanel,
    boss: bool,
) -> Vec<&oteryn_client_runtime::cyclopedia_tracker::TrackerEntry> {
    use super::TrackerSort;
    let (snapshot, search, sort, hide_completed) = if boss {
        (
            &panel.bosstiary_snapshot,
            &panel.boss_search,
            panel.boss_sort,
            panel.boss_hide_completed,
        )
    } else {
        (
            &panel.bestiary_snapshot,
            &panel.search,
            panel.sort,
            panel.hide_completed,
        )
    };
    let search = search.to_lowercase();
    let mut rows: Vec<_> = snapshot
        .iter()
        .flat_map(|s| &s.entries)
        .filter(|e| {
            (!hide_completed || !e.completed) && e.creature_key.to_lowercase().contains(&search)
        })
        .collect();
    rows.sort_by(|a, b| {
        let order = match sort {
            TrackerSort::Completion => {
                let ratio = |entry: &oteryn_client_runtime::cyclopedia_tracker::TrackerEntry| {
                    let goal = entry.thresholds[2];
                    (
                        if goal == 0 {
                            0
                        } else {
                            u64::from(entry.kill_count)
                        },
                        u64::from(goal.max(1)),
                    )
                };
                let (left, left_goal) = ratio(a);
                let (right, right_goal) = ratio(b);
                (left * right_goal).cmp(&(right * left_goal))
            }
            TrackerSort::Name => std::cmp::Ordering::Equal,
            TrackerSort::Kills => b.kill_count.cmp(&a.kill_count),
            TrackerSort::Remaining => remaining_to_stage(a).cmp(&remaining_to_stage(b)),
        };
        order.then_with(|| a.creature_key.cmp(&b.creature_key))
    });
    if panel.reversed[usize::from(boss)] {
        rows.reverse();
    }
    rows
}

/// The native Bestiary and Bosstiary widget's keyed, rendered rows.
#[must_use]
pub fn widget_rows(panel: &CyclopediaTrackerPanel, boss: bool) -> Vec<(String, String)> {
    tracker_rows(panel, boss)
        .into_iter()
        .map(|entry| {
            (
                entry.creature_key.clone(),
                format!(
                    "{}: {}/{} kills{}",
                    crate::task_board::creature_name(&entry.creature_key),
                    entry.kill_count,
                    entry.thresholds[2],
                    if entry.completed { " (complete)" } else { "" }
                ),
            )
        })
        .collect()
}

fn remaining_to_stage(entry: &oteryn_client_runtime::cyclopedia_tracker::TrackerEntry) -> u32 {
    entry
        .thresholds
        .iter()
        .copied()
        .find(|goal| *goal > entry.kill_count)
        .unwrap_or(entry.kill_count)
        .saturating_sub(entry.kill_count)
}

/// Keep selection attached to the creature when widget configuration changes.
pub fn tracker_selection(panel: &CyclopediaTrackerPanel, boss: bool, key: &str) -> Option<usize> {
    tracker_rows(panel, boss)
        .iter()
        .position(|entry| entry.creature_key == key)
}
