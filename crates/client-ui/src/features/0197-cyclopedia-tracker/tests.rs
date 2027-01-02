use super::*;
use oteryn_client_runtime::cyclopedia_tracker::{
    TrackerEntry, TrackerSnapshot, encode_domain_snapshot, encode_snapshot,
};
fn entry(key: &str, kills: u32, completed: bool) -> TrackerEntry {
    TrackerEntry {
        creature_key: key.into(),
        kill_count: kills,
        thresholds: [5, 10, 20],
        completed,
    }
}
#[test]
fn bestiary_widget_keeps_its_snapshot_when_a_boss_update_arrives() -> Result<(), &'static str> {
    let mut p = CyclopediaTrackerPanel::default();
    let bestiary = TrackerSnapshot {
        boss: false,
        entries: vec![
            entry("oteryn:creature.rat", 19, false),
            entry("oteryn:creature.ant", 20, true),
            entry("oteryn:creature.bear", 2, false),
        ],
    };
    let bosses = TrackerSnapshot {
        boss: true,
        entries: vec![entry("oteryn:creature.boss", 1, false)],
    };
    assert!(apply_snapshot(
        &mut p,
        &encode_domain_snapshot(&bestiary, &bosses).ok_or("encode")?
    ));
    assert!(apply_snapshot(
        &mut p,
        &encode_snapshot(&bosses).ok_or("encode")?
    ));
    let rows = bestiary_rows(&p);
    assert_eq!(
        rows.iter()
            .map(|e| e.creature_key.as_str())
            .collect::<Vec<_>>(),
        vec![
            "oteryn:creature.ant",
            "oteryn:creature.bear",
            "oteryn:creature.rat"
        ]
    );
    assert_eq!(bestiary_rows(&p)[1].kill_count, 2);
    Ok(())
}

#[test]
fn bosstiary_widget_keeps_every_boss_and_survives_bestiary_updates() -> Result<(), &'static str> {
    let mut p = CyclopediaTrackerPanel::default();
    let bestiary = TrackerSnapshot {
        boss: false,
        entries: vec![entry("oteryn:creature.rat", 10, false)],
    };
    let bosses = TrackerSnapshot {
        boss: true,
        entries: vec![
            entry("oteryn:creature.boss_a", 20, true),
            entry("oteryn:creature.boss_b", 5, false),
        ],
    };
    assert!(apply_snapshot(
        &mut p,
        &encode_domain_snapshot(&bestiary, &bosses).ok_or("encode")?
    ));
    assert!(apply_snapshot(
        &mut p,
        &encode_snapshot(&bestiary).ok_or("encode")?
    ));
    let rows = tracker_rows(&p, true);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].creature_key, "oteryn:creature.boss_a");
    assert_eq!(rows[1].creature_key, "oteryn:creature.boss_b");
    assert_eq!(bestiary_rows(&p).len(), 1);
    Ok(())
}
