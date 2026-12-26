use crate::quest::{QuestRefusal, loader, world_callbacks};
use std::collections::BTreeMap;

#[test]
fn a_malformed_reward_document_is_refused() {
    assert!(super::final_points().is_some());
    assert!(super::parse_final_points("{").is_none());
    assert!(super::parse_final_points("{}").is_none());
}

#[test]
fn monk_shrine_rewards_declare_xp_items_and_explicit_spell_learning() -> Result<(), String> {
    let data: serde_json::Value =
        serde_json::from_str(world_callbacks::EMBEDDED).map_err(|e| e.to_string())?;
    let callbacks = data["callbacks"].as_array().ok_or("callbacks")?;
    let experience = [
        300, 2500, 5000, 10000, 15000, 30000, 60000, 75000, 150000, 500000,
    ];
    let items = [
        Some(50267),
        Some(50271),
        None,
        Some(50269),
        Some(50273),
        Some(50274),
        Some(50272),
        None,
        Some(50268),
        None,
    ];
    for (index, name) in super::NAMES.iter().enumerate() {
        let key = format!("oteryn:quest-callback/monk-{name}");
        let callback = callbacks
            .iter()
            .find(|c| c["key"].as_str() == Some(&key))
            .ok_or(name.to_string())?;
        assert_eq!(
            callback["experience"].as_i64(),
            Some(experience[index]),
            "{name} XP"
        );
        assert_eq!(
            callback["monk_reward"]["item_source_id"].as_u64(),
            items[index]
        );
    }
    Ok(())
}

#[test]
fn monk_shrine_offence_uses_only_the_five_exact_completed_flags() {
    let mut tracks = BTreeMap::from([(super::COUNT_TRACK.into(), 999)]);
    for (index, name) in super::NAMES.iter().enumerate() {
        let key = format!("{}{name}", super::FLAG_PREFIX);
        tracks.insert(key.clone(), 2);
        assert_eq!(
            super::offensive_count(&tracks),
            index.saturating_sub(2).min(5) as u8
        );
        tracks.insert(key, 1);
        assert_eq!(
            super::offensive_count(&tracks),
            (index + 1).saturating_sub(2).min(5) as u8
        );
    }
    assert_eq!(super::completed_count(&tracks), 10);
    assert_eq!(super::offensive_count(&tracks), 5);
}

#[test]
fn monk_shrine_count_never_trusts_the_old_counter_or_other_tracks() {
    let mut tracks = BTreeMap::from([
        (super::COUNT_TRACK.into(), 11),
        (format!("{}respect", super::FLAG_PREFIX), 1),
        (format!("{}legacy", super::FLAG_PREFIX), 2),
        (format!("{}unknown", super::FLAG_PREFIX), 1),
    ]);
    super::derive_count(&mut tracks);
    assert_eq!(tracks.get(super::COUNT_TRACK), Some(&1));
    tracks.remove(&format!("{}respect", super::FLAG_PREFIX));
    super::derive_count(&mut tracks);
    assert_eq!(tracks.get(super::COUNT_TRACK), Some(&0));
}

#[test]
fn monk_shrines_real_callbacks_are_ordered_and_repeat_safe() -> Result<(), String> {
    let callbacks = world_callbacks::load()?;
    let shrines: Vec<_> = callbacks
        .iter()
        .filter(|c| c.quest == "oteryn:quest.the_way_of_the_monk_quest" && c.monk_reward.is_some())
        .collect();
    assert_eq!(shrines.len(), 10);
    let lowered = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let catalogue = lowered.catalogue();
    let old_action = catalogue
        .transition(
            "oteryn:quest-transition/quest/u14_15/the_way_of_the_monk/shrines_count/action_1",
        )
        .ok_or("legacy binding")?;
    assert_eq!(
        catalogue.evaluate(old_action, &BTreeMap::new(), 0),
        Err(QuestRefusal::NotSupported)
    );
    let mut progress = BTreeMap::new();
    let start = catalogue
        .transition(super::START)
        .ok_or("pilgrimage start")?;
    for change in catalogue
        .evaluate(start, &progress, 0)
        .map_err(|e| format!("{e:?}"))?
    {
        progress.insert(change.track, change.after);
    }
    for name in [
        "guidance",
        "tranquility",
        "respect",
        "legacy",
        "empathy",
        "harmony",
        "power",
        "knowledge",
        "serenity",
        "eternity",
    ] {
        let callback = shrines.iter().find(|c| c.key.ends_with(name)).ok_or(name)?;
        let transition = catalogue.transition(&callback.key).ok_or(name)?;
        if name != "guidance" {
            assert_eq!(
                catalogue.evaluate(transition, &BTreeMap::new(), 0),
                Err(QuestRefusal::StageMismatch),
                "{name} cannot skip the preceding shrine"
            );
        }
        let changes = catalogue
            .evaluate(transition, &progress, 0)
            .map_err(|e| format!("{name}: {e:?}"))?;
        for change in changes {
            progress.insert(change.track, change.after);
        }
        assert_eq!(
            catalogue.evaluate(transition, &progress, 0),
            Err(QuestRefusal::StageMismatch),
            "{name} cannot complete twice"
        );
    }
    assert_eq!(super::completed_count(&progress), 10);
    progress.insert(super::COUNT_TRACK.into(), 999);
    super::derive_count(&mut progress);
    assert_eq!(progress.get(super::COUNT_TRACK), Some(&10));
    Ok(())
}

#[test]
fn monk_shrine_remove_item_uses_the_current_appearance_only_after_relocation() -> Result<(), String>
{
    use crate::quest::world_callbacks::{self, Position};

    let from = Position {
        x: 1,
        y: 2,
        floor: -7,
    };
    let to = Position { x: 2, ..from };
    assert_eq!(
        world_callbacks::remove_item_transform(from, to, 50244)?,
        Some(50242)
    );
    assert_eq!(
        world_callbacks::remove_item_transform(from, from, 50244)?,
        None
    );
    assert_eq!(
        world_callbacks::remove_item_transform(from, to, 50242)?,
        None
    );
    Ok(())
}
