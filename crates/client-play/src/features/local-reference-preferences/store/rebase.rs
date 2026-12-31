use super::*;
#[cfg(any(test, feature = "test-support"))]
use crate::play::CustomAction;

impl ReferencePreferences {
    /// Replay only edits made against the supplied baseline. This keeps untouched
    /// fields from an ordered restore or character load, including nested options.
    pub fn rebase_edits(&mut self, before: &Self, after: &Self) -> io::Result<()> {
        let miscellaneous = self.miscellaneous;
        let mut target = serde_json::to_value(&*self)?;
        overlay(
            false,
            &mut target,
            &serde_json::to_value(before)?,
            serde_json::to_value(after)?,
        );
        let mut merged: Self = serde_json::from_value(target)?;
        merged.impact_records =
            std::array::from_fn(
                |i| match after.impact_records[i].cmp(&before.impact_records[i]) {
                    std::cmp::Ordering::Equal => self.impact_records[i],
                    std::cmp::Ordering::Greater => {
                        self.impact_records[i].max(after.impact_records[i])
                    }
                    std::cmp::Ordering::Less => after.impact_records[i],
                },
            );
        merged.miscellaneous = miscellaneous;
        merged.validate().map_err(io::Error::other)?;
        merged.reconcile_controls(Some(self));
        *self = merged;
        Ok(())
    }
}

fn overlay(
    fixed_array: bool,
    target: &mut serde_json::Value,
    before: &serde_json::Value,
    after: serde_json::Value,
) {
    if *before == after {
        return;
    }
    match (target, before, after) {
        (
            serde_json::Value::Object(target),
            serde_json::Value::Object(before),
            serde_json::Value::Object(after),
        ) => {
            for key in before.keys().filter(|key| !after.contains_key(*key)) {
                target.remove(key);
            }
            for (key, value) in after {
                if matches!(key.as_str(), "custom_hotkeys" | "bar_actions")
                    && let (Some(serde_json::Value::Object(target)), Some(before), Some(after)) = (
                        target.get_mut(&key),
                        before.get(&key).and_then(serde_json::Value::as_object),
                        value.as_object(),
                    )
                {
                    replace_entries(target, before, after);
                    continue;
                }
                if matches!(
                    key.as_str(),
                    "custom_hotkey_profiles" | "bar_action_profiles"
                ) && let (Some(serde_json::Value::Object(target)), Some(before), Some(after)) = (
                    target.get_mut(&key),
                    before.get(&key).and_then(serde_json::Value::as_object),
                    value.as_object(),
                ) {
                    replace_profile_entries(target, before, after);
                    continue;
                }
                let fixed_array = matches!(
                    key.as_str(),
                    "effect_opacity"
                        | "hud_names"
                        | "hud_bounds"
                        | "origin"
                        | "size"
                        | "visible"
                        | "rows"
                        | "bindings"
                        | "three_row_overrides_cleared"
                        | "public_rooms"
                        | "local_channels"
                        | "status_bar_skills"
                        | "battle_filters"
                        | "channel_volumes"
                        | "ui_sounds"
                        | "battle_volumes"
                );
                match (target.get_mut(&key), before.get(&key)) {
                    (Some(target), Some(before)) => overlay(fixed_array, target, before, value),
                    (None, Some(before)) if before == &value => {}
                    _ => {
                        target.insert(key, value);
                    }
                }
            }
        }
        (
            serde_json::Value::Array(target),
            serde_json::Value::Array(before),
            serde_json::Value::Array(after),
        ) if fixed_array && target.len() == before.len() && before.len() == after.len() => {
            for ((target, before), after) in target.iter_mut().zip(before).zip(after) {
                overlay(false, target, before, after);
            }
        }
        (target, _, after) => *target = after,
    }
}

/// Each profile is a map of actions, so its entries are replaced the same way.
fn replace_profile_entries(
    target: &mut serde_json::Map<String, serde_json::Value>,
    before: &serde_json::Map<String, serde_json::Value>,
    after: &serde_json::Map<String, serde_json::Value>,
) {
    for name in before.keys().filter(|name| !after.contains_key(*name)) {
        target.remove(name);
    }
    for (name, value) in after {
        let earlier = before.get(name);
        match (
            target.get_mut(name),
            earlier.and_then(serde_json::Value::as_object),
            value.as_object(),
        ) {
            (Some(serde_json::Value::Object(target)), Some(before), Some(after)) => {
                replace_entries(target, before, after);
            }
            _ if earlier == Some(value) => {}
            _ => {
                target.insert(name.clone(), value.clone());
            }
        }
    }
}

/// One action is one value: an edited entry replaces the stored entry as a whole, so two
/// writers never mix the fields of different actions.
fn replace_entries(
    target: &mut serde_json::Map<String, serde_json::Value>,
    before: &serde_json::Map<String, serde_json::Value>,
    after: &serde_json::Map<String, serde_json::Value>,
) {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        target.remove(key);
    }
    for (key, value) in after {
        if before.get(key) != Some(value) {
            target.insert(key.clone(), value.clone());
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn review_3376_effect_opacity_merges_per_index() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    own.effect_opacity[0] = 21;
    first.apply(own)?;
    let mut others = second.preferences().clone();
    others.effect_opacity[1] = 38;
    second.apply(others)?;
    assert_eq!(
        PreferenceStore::read_transfer(&path)?.effect_opacity[..2],
        [21, 38]
    );
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn c2c_stale_bar_row_edits_merge() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    own.bar_layout.rows[1].enabled = true;
    first.apply(own)?;
    let mut other = second.preferences().clone();
    other.bar_layout.rows[2].enabled = true;
    second.apply(other)?;
    let rows = PreferenceStore::read_transfer(&path)?.bar_layout.rows;
    assert!(rows[1].enabled && rows[2].enabled);
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn c2c_stale_item_bindings_merge() -> io::Result<()> {
    use std::num::NonZeroU32;
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    own.item_hotkeys.bindings[0] = NonZeroU32::new(123);
    first.apply(own)?;
    let mut other = second.preferences().clone();
    other.item_hotkeys.bindings[1] = NonZeroU32::new(456);
    second.apply(other)?;
    let bindings = PreferenceStore::read_transfer(&path)?.item_hotkeys.bindings;
    assert_eq!(bindings[..2], [NonZeroU32::new(123), NonZeroU32::new(456)]);
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn stale_edits_of_one_bar_action_replace_the_whole_action() -> io::Result<()> {
    use crate::play::BarAction;
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut seed = PreferenceStore::load(path.clone())?;
    let mut start = seed.preferences().clone();
    start.bar_actions.0.insert(
        1,
        BarAction::Text {
            text: "start".into(),
            send_automatically: false,
        },
    );
    start
        .custom_hotkeys
        .insert("F9".into(), CustomAction::ActionBar { slot: 2 });
    seed.apply(start)?;
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    own.custom_hotkeys.insert(
        "F9".into(),
        CustomAction::Text {
            text: "hello".into(),
            send: true,
        },
    );
    own.bar_actions.0.insert(
        1,
        BarAction::Text {
            text: "first".into(),
            send_automatically: false,
        },
    );
    first.apply(own)?;
    let mut other = second.preferences().clone();
    other
        .custom_hotkeys
        .insert("F9".into(), CustomAction::ActionBar { slot: 3 });
    other.bar_actions.0.insert(
        1,
        BarAction::Text {
            text: "start".into(),
            send_automatically: true,
        },
    );
    second.apply(other)?;
    let saved = PreferenceStore::read_transfer(&path)?;
    assert_eq!(
        saved.custom_hotkeys.get("F9"),
        Some(&CustomAction::ActionBar { slot: 3 })
    );
    assert_eq!(
        saved.bar_actions.0.get(&1),
        Some(&BarAction::Text {
            text: "start".into(),
            send_automatically: true,
        })
    );
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn stale_edits_of_different_fixed_array_slots_both_survive() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    own.audio.channel_volumes[0] = 21;
    first.apply(own)?;
    let mut other = second.preferences().clone();
    other.audio.channel_volumes[1] = 38;
    second.apply(other)?;
    let saved = PreferenceStore::read_transfer(&path)?;
    assert_eq!(saved.audio.channel_volumes[..2], [21, 38]);
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn stale_edits_of_one_profile_action_replace_the_whole_action() -> io::Result<()> {
    use crate::play::BarAction;
    let text = |text: &str, send_automatically| BarAction::Text {
        text: text.into(),
        send_automatically,
    };
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut seed = PreferenceStore::load(path.clone())?;
    let mut start = seed.preferences().clone();
    start.bar_actions.0.insert(1, text("start", false));
    start
        .custom_hotkeys
        .insert("F9".into(), CustomAction::ActionBar { slot: 2 });
    start
        .save_hotkey_profile("Knight")
        .map_err(io::Error::other)?;
    seed.apply(start)?;
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    if let Some(hotkeys) = own.custom_hotkey_profiles.get_mut("Knight") {
        hotkeys.insert(
            "F9".into(),
            CustomAction::Text {
                text: "hello".into(),
                send: true,
            },
        );
    }
    if let Some(actions) = own.bar_action_profiles.get_mut("Knight") {
        actions.0.insert(1, text("first", false));
    }
    first.apply(own)?;
    let mut other = second.preferences().clone();
    if let Some(hotkeys) = other.custom_hotkey_profiles.get_mut("Knight") {
        hotkeys.insert("F9".into(), CustomAction::ActionBar { slot: 3 });
    }
    if let Some(actions) = other.bar_action_profiles.get_mut("Knight") {
        actions.0.insert(1, text("start", true));
    }
    second.apply(other)?;
    let saved = PreferenceStore::read_transfer(&path)?;
    assert_eq!(
        saved
            .custom_hotkey_profiles
            .get("Knight")
            .and_then(|hotkeys| hotkeys.get("F9")),
        Some(&CustomAction::ActionBar { slot: 3 })
    );
    assert_eq!(
        saved
            .bar_action_profiles
            .get("Knight")
            .and_then(|actions| actions.0.get(&1)),
        Some(&text("start", true))
    );
    Ok(())
}
