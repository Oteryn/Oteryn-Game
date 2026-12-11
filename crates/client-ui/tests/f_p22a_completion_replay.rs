use oteryn_client_ui::cyclopedia_tracker::{
    CyclopediaTrackerPanel, TrackerSort, apply_snapshot, bestiary_rows, panel_text,
    tracker_selection,
};

// Domain 98 payload recorded from the production dispatch server's SnapshotChunk
// on resume in bestiary_tracker_replays_add_and_remove_after_commit_ack_is_lost.
// The server was running the pinned content against PostgreSQL with a completed Rat.
const COMPLETION_SNAPSHOT: &[u8] = &[
    0, 0, 2, 20, 111, 116, 101, 114, 121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 98,
    101, 97, 114, 0, 0, 0, 0, 0, 0, 0, 25, 0, 0, 0, 250, 0, 0, 1, 244, 0, 19, 111, 116, 101, 114,
    121, 110, 58, 99, 114, 101, 97, 116, 117, 114, 101, 46, 114, 97, 116, 0, 0, 0, 250, 0, 0, 0,
    10, 0, 0, 0, 100, 0, 0, 0, 250, 1, 1, 0, 0,
];
const RAT: &str = "oteryn:creature.rat";
const BEAR: &str = "oteryn:creature.bear";

#[test]
fn replayed_bestiary_completion_preserves_label_selection_and_kill_count() {
    let mut panel = CyclopediaTrackerPanel {
        selected: true,
        bestiary_widget_open: true,
        creature_key: RAT.to_owned(),
        ..Default::default()
    };

    for (sort, order) in [
        (TrackerSort::Name, [BEAR, RAT]),
        (TrackerSort::Kills, [RAT, BEAR]),
        (TrackerSort::Kills, [RAT, BEAR]),
    ] {
        panel.sort = sort;
        assert!(apply_snapshot(&mut panel, COMPLETION_SNAPSHOT));
        assert_eq!(panel.creature_key, RAT);
        let rows = bestiary_rows(&panel);
        assert_eq!(
            rows.iter()
                .map(|row| row.creature_key.as_str())
                .collect::<Vec<_>>(),
            order
        );
        let index = usize::from(sort == TrackerSort::Name);
        assert_eq!(
            tracker_selection(&panel, false, &panel.creature_key),
            Some(index)
        );
        assert_eq!(rows[index].kill_count, 250);
        assert!(rows[index].completed);
        assert!(
            panel_text(&panel)
                .lines()
                .any(|line| line == "oteryn:creature.rat: 250 kills (10 / 100 / 250) complete")
        );
    }
}
