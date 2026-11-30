use oteryn_gameplay_world_change::owner::{ContributionKind, SeasonalWindow, add_contribution};

#[test]
fn worldchg_contributions_are_checked_and_reset_is_a_new_epoch() {
    assert_eq!(add_contribution(8, 3), Some(11));
    assert_eq!(add_contribution(8, 0), None);
    assert_eq!(add_contribution(u64::MAX, 1), None);
    assert_eq!(ContributionKind::Coal.key(), "coal");
    assert_eq!(ContributionKind::Medicine.key(), "medicine");
    assert_eq!(ContributionKind::Votes.key(), "votes");
}

#[test]
fn worldchg_seasonal_windows_include_start_exclude_end_and_wrap_year() {
    let summer = SeasonalWindow {
        start: (6, 1),
        end: (7, 1),
    };
    assert!(!summer.contains(5, 31));
    assert!(summer.contains(6, 1));
    assert!(summer.contains(6, 30));
    assert!(!summer.contains(7, 1));
    let winter = SeasonalWindow {
        start: (12, 15),
        end: (1, 5),
    };
    assert!(winter.contains(12, 31));
    assert!(winter.contains(1, 4));
    assert!(!winter.contains(1, 5));
    assert!(!winter.contains(13, 1));
}

#[test]
fn worldchg_catalogue_covers_content_and_held_titles_never_qualify()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_world_change::{
        daily::DailyWorldChanges,
        owner::{CATALOGUE_JSON, is_active},
    };
    let catalogue: serde_json::Value = serde_json::from_str(CATALOGUE_JSON)?;
    let entries = catalogue["entries"].as_array().ok_or("entries")?;
    let mut keys = std::collections::BTreeSet::new();
    let all = DailyWorldChanges::roll(7, 6, 13, |_| 0);
    let mut ready = 0;
    let mut qualified = 0;
    for entry in entries {
        let key = entry["key"].as_str().ok_or("key")?;
        assert!(keys.insert(key));
        assert!(!entry["reason"].as_str().ok_or("reason")?.is_empty());
        assert!(!entry["evidence"].as_array().ok_or("evidence")?.is_empty());
        if entry["status"] == "READY" {
            ready += 1;
            assert!(is_active(&all, key), "{key}");
        } else if entry["status"] == "QUALIFIED" {
            qualified += 1;
            assert!(entry["binding"].is_object(), "{key}");
            let mut active = all;
            if let Some(kind) = oteryn_gameplay_world_change::counter::CounterKind::from_key(key) {
                use oteryn_gameplay_world_change::counter::CounterKind as K;
                active.counter_stages[kind.index()] = match kind {
                    K::FireFeathered => 3,
                    K::Overhunting => 2,
                    _ => 1,
                };
            }
            if key == "swamp_fever" {
                active.swamp_fever =
                    Some(oteryn_gameplay_world_change::owner::ContributionPhase::BelowThreshold);
            }
            if key == "stampede" {
                assert_eq!(entry["binding"]["raid_key"], "raid:porthope.stampede");
            }
            assert!(is_active(&active, key), "{key}");
        } else {
            assert_eq!(entry["status"], "HELD");
            if key == "fury_gates" {
                assert_eq!(is_active(&all, key), all.fury_gates.is_some());
            } else {
                assert!(!is_active(&all, key), "{key}");
            }
        }
    }
    assert_eq!((ready, qualified), (1, 14));
    assert_eq!(entries.len(), 44);
