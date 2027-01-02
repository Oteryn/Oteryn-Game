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

/// The entries of one tracker by the key of the creature; a window orders them for the player.
pub fn tracker_rows(
    panel: &CyclopediaTrackerPanel,
    boss: bool,
) -> Vec<&oteryn_client_runtime::cyclopedia_tracker::TrackerEntry> {
    let snapshot = if boss {
        &panel.bosstiary_snapshot
    } else {
        &panel.bestiary_snapshot
    };
    let mut rows: Vec<_> = snapshot.iter().flat_map(|s| &s.entries).collect();
    rows.sort_by(|a, b| a.creature_key.cmp(&b.creature_key));
    rows
}
