use super::*;
#[cfg(any(test, feature = "test-support"))]
use crate::play::CustomAction;

impl ReferencePreferences {
    /// Replay only edits made against the supplied baseline. This keeps untouched
    /// fields from an ordered restore or character load, including nested options.
    pub fn rebase_edits(&mut self, before: &Self, after: &Self) -> io::Result<()> {
        let miscellaneous = self.miscellaneous;
        // The active key maps stand for one preset and chat mode. When the sides look at
        // different ones, each key first goes back to the preset it belongs to.
        let shown = |side: &Self| {
            (
                side.hotkey_contexts.selected.clone(),
                side.hotkey_contexts.chat_on,
            )
        };
        let switched = shown(before) != shown(after) || shown(before) != shown(self);
        let filed = |side: &Self| -> io::Result<serde_json::Value> {
            let mut side = side.clone();
            if switched {
                side.capture_hotkeys().map_err(io::Error::other)?;
            }
            Ok(serde_json::to_value(&side)?)
        };
        let mut target = filed(self)?;
        overlay(Items::Whole, &mut target, &filed(before)?, filed(after)?);
        let mut merged: Self = serde_json::from_value(target)?;
        if switched {
            merged.load_hotkeys().map_err(io::Error::other)?;
        }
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

/// How two writers of one array are merged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Items {
    /// The array is one value.
    Whole,
    /// Every place is its own option.
    Places,
    /// Every place is an array of options.
    Rows,
    /// Every place is one value, never a mix of two.
    Entries,
}

fn overlay(
    items: Items,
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
                let items = match key.as_str() {
                    "battle_filters" => Items::Rows,
                    "slots" => Items::Entries,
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
                    | "channel_volumes"
                    | "ui_sounds"
                    | "battle_volumes"
                    | "panes" => Items::Places,
                    _ => Items::Whole,
                };
                match (target.get_mut(&key), before.get(&key)) {
                    (Some(target), Some(before)) => overlay(items, target, before, value),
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
        ) if items != Items::Whole
            && target.len() == before.len()
            && before.len() == after.len() =>
        {
            for ((target, before), after) in target.iter_mut().zip(before).zip(after) {
                match items {
                    Items::Entries if *before != after => *target = after,
                    Items::Entries => {}
                    Items::Rows => overlay(Items::Places, target, before, after),
                    Items::Whole | Items::Places => overlay(Items::Whole, target, before, after),
                }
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
fn a_key_stays_in_its_preset_when_another_client_switches_presets()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let id = "0009-highscores-open";
    let mut seed = PreferenceStore::load(path.clone())?;
    let mut start = seed.preferences().clone();
    start.add_hotkey_profile("Copy")?;
    start.select_hotkey_profile("Default")?;
    seed.apply(start)?;
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mut own = first.preferences().clone();
    own.rebind(id, "SUPER+SHIFT+J")?;
    first.apply(own)?;
    let mut other = second.preferences().clone();
    other.select_hotkey_profile("Copy")?;
    second.apply(other)?;
    let mut saved = PreferenceStore::read_transfer(&path)?;
    assert_eq!(saved.hotkey_contexts.selected, "Copy");
    assert_eq!(saved.keybindings.get(id), None);
    saved.select_hotkey_profile("Default")?;
    assert_eq!(
        saved.keybindings.get(id).map(String::as_str),
        Some("SUPER+SHIFT+J")
    );
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn an_unknown_item_costs_its_own_shortcut_and_no_later_save() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut store = PreferenceStore::load(path.clone())?;
    let mut edited = store.preferences().clone();
    let object = |definition| CustomAction::Object {
        definition,
        sub_type: 0,
        target: crate::play::ObjectTarget::SelfActor,
    };
    edited.custom_hotkeys.insert("F9".into(), object(u32::MAX));
    edited.custom_hotkeys.insert("F8".into(), object(1));
    edited.ui_scale = 125;
    store.apply(edited)?;
    let saved = PreferenceStore::read_transfer(&path)?;
    assert_eq!(saved.ui_scale, 125);
    assert!(!saved.custom_hotkeys.contains_key("F9"));
    assert!(saved.custom_hotkeys.contains_key("F8"));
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
fn stale_edits_of_sound_filters_archive_slots_and_panes_all_survive() -> io::Result<()> {
    let edit = |file: &ReferencePreferences,
                changes: &[(&str, serde_json::Value)]|
     -> io::Result<ReferencePreferences> {
        let mut value = serde_json::to_value(file)?;
        for (path, change) in changes {
            *value
                .pointer_mut(path)
                .ok_or_else(|| io::Error::other(path.to_string()))? = change.clone();
        }
        Ok(serde_json::from_value(value)?)
    };
    let spell = |name: &str| serde_json::json!({"kind":"Spell","spell":{"name":name,"words":""}});
    let root = tempfile::tempdir()?;
    let path = root.path().join("preferences.json");
    let mut first = PreferenceStore::load(path.clone())?;
    let mut second = PreferenceStore::load(path.clone())?;
    let mine = [
        ("/audio/battle_filters/0/0", false.into()),
        ("/archive_bindings/slots/0", spell("Light")),
        ("/hud_layout/panes/1/visible", true.into()),
    ];
    let theirs = [
        ("/audio/battle_filters/0/1", false.into()),
        ("/archive_bindings/slots/1", spell("Haste")),
        ("/hud_layout/panes/2/visible", true.into()),
    ];
    first.apply(edit(first.preferences(), &mine)?)?;
    second.apply(edit(second.preferences(), &theirs)?)?;
    let both: Vec<_> = mine.into_iter().chain(theirs).collect();
    let expected = edit(&ReferencePreferences::default(), &both)?;
    let saved = PreferenceStore::read_transfer(&path)?;
    assert_eq!(saved.audio, expected.audio);
    assert_eq!(saved.archive_bindings, expected.archive_bindings);
    assert_eq!(saved.hud_layout, expected.hud_layout);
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
