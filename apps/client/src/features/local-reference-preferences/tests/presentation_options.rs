use super::*;

#[test]
fn three_rows_toggle_preserves_individual_row_choices() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarGesture, SettingsState, play_channel};

    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("action-bars.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    let (link, _, _) = play_channel();
    let mut preferences = settings.preferences.clone();
    let saved = [false, true, false, false, true, false, false, true, false];
    for (row, enabled) in preferences.bar_layout.rows.iter_mut().zip(saved) {
        row.enabled = enabled;
    }
    settings.apply(preferences);
    settings.sync_bar_actions(&link);
    assert_eq!(link.bar_layout().rows.map(|row| row.enabled), saved);

    let apply = |settings: &mut SettingsState, enabled| -> Result<(), Box<dyn std::error::Error>> {
        #[cfg(bevy_shell)]
        settings.apply_three_rows_checkbox_for_test(enabled)?;
        #[cfg(not(bevy_shell))]
        {
            let mut preferences = settings.preferences.clone();
            preferences.action_bar.three_rows = enabled;
            settings.apply(preferences);
        }
        assert_eq!(settings.preferences.action_bar.three_rows, enabled);
        settings.sync_local_preferences(&link);
        Ok(())
    };

    apply(&mut settings, true)?;
    let visible = link.bar_layout().rows;
    assert_eq!(
        visible.map(|row| row.enabled),
        [true, true, true, false, false, false, false, false, false]
    );

    // Native lock controls pass the projected visibility back in a Configure gesture.
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 2,
        dock: visible[2].dock,
        enabled: visible[2].enabled,
        locked: false,
    }));
    settings.sync_bar_actions(&link);
    let stored = SettingsState::new(Some(path.clone()));
    assert!(stored.preferences.action_bar.three_rows);
    assert_eq!(stored.preferences.bar_layout.rows.map(|row| row.enabled), saved);
    assert!(!stored.preferences.bar_layout.rows[2].locked);

    apply(&mut settings, false)?;
    settings.sync_bar_actions(&link);
    assert_eq!(link.bar_layout().rows.map(|row| row.enabled), saved);
    let stored = SettingsState::new(Some(path));
    assert!(!stored.preferences.action_bar.three_rows);
    assert_eq!(stored.preferences.bar_layout.rows.map(|row| row.enabled), saved);
    Ok(())
}

#[test]
fn console_and_action_bar_settings_reach_received_chat_and_cast_caller()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{SettingsState, play_channel};
    use oteryn_session::{ChatLine, ChatRoomSet};
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("o006.json");
    let mut state = SettingsState::new(Some(path.clone()));
    let (link, mut commands, outbox) = play_channel();
    let mut preferences = state.preferences.clone();
    preferences.console.visible[1] = false;
    preferences.action_bar.columns = 2;
    preferences.action_bar.origin = [20, 120];
    preferences.rebind("local-spell-action-bar-spell-1", "ALT+1")?;
    state.apply(preferences);
    state.sync_presentation(&link);
    outbox.chat_public_state(
        ChatRoomSet::default(),
        vec![ChatLine::Private {
            speaker_name: "Player One".into(),
            text: "A received message".into(),
        }],
    );
    let panel = link.chat_panel();
    assert!(!oteryn_client_ui::chat::panel_text(&panel).contains("A received message"));
    assert_eq!(panel.lines.len(), 1);
    let mut preferences = state.preferences.clone();
    preferences.console.visible[1] = true;
    state.apply(preferences);
    state.sync_presentation(&link);
    assert!(oteryn_client_ui::chat::panel_text(&link.chat_panel()).contains("A received message"));
    let bounds = state.preferences.action_bar.rects([960, 540]);
    assert_eq!(bounds[0][1], bounds[1][1]);
    assert!(bounds[2][1] > bounds[0][1]);
    assert!(link.spell_bar_bind(&["9".into(), "10".into(), String::new(), String::new()]));
    assert!(state.queue_bar_slot(0));
    assert!(state.queue_bar_slot(1));
    let events = state.take_window_events();
    let (events, opened) = state.input(&events);
    assert!(!opened);
    let mut hotkeys = crate::spell::SpellHotkeys::new()?;
    let mut play = view()?;
    for slot in hotkeys.route(&events) {
        play.cast(slot);
    }
    play.tick(&link).map_err(|_| "tick")?;
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(spell)) if spell.get() == 9)
    );
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(spell)) if spell.get() == 10)
    );
    assert!(commands.try_recv().is_err());
    let restored = SettingsState::new(Some(path.clone()));
    assert_eq!(restored.preferences, state.preferences);
    assert!(!state.queue_bar_slot(4));
    std::fs::remove_file(path)?;
    Ok(())
}

/// A profile saved before the player chose anything about mode labels, or saved without the
/// console section, shows the lines without them.
#[test]
fn a_profile_without_a_choice_shows_no_mode_labels() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{SettingsState, play_channel};
    use oteryn_session::{ActorPosition, ChatLine, ChatRoomSet, ChatSpeaker, ChatSpeechMode};

    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("labels.json");
    let mut saved = SettingsState::new(Some(path.clone()));
    let preferences = saved.preferences.clone();
    saved.apply(preferences);
    let text = std::fs::read_to_string(&path)?;
    let mut stored: serde_json::Value = serde_json::from_str(&text)?;
    /// Takes the choice out of the file, wherever the profile keeps it.
    fn forget(value: &mut serde_json::Value, key: &str) -> usize {
        match value {
            serde_json::Value::Object(map) => {
                let gone = usize::from(map.remove(key).is_some());
                gone + map.values_mut().map(|value| forget(value, key)).sum::<usize>()
            }
            serde_json::Value::Array(list) => list.iter_mut().map(|value| forget(value, key)).sum(),
            _ => 0,
        }
    }
    for key in ["mode_labels", "console"] {
        assert!(forget(&mut stored, key) > 0, "{key} is saved");
        std::fs::write(&path, serde_json::to_vec(&stored)?)?;
        let state = SettingsState::new(Some(path.clone()));
        assert!(!state.preferences.console.mode_labels, "without {key}");
        let (link, _, outbox) = play_channel();
        state.sync_presentation(&link);
        outbox.chat_public_state(
            ChatRoomSet::default(),
            vec![ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: [1; 16],
                    generation: std::num::NonZeroU64::MIN,
                },
                speaker_name: "Ally".into(),
                mode: ChatSpeechMode::Say,
                text: "hello".into(),
                position: ActorPosition {
                    x: 1,
                    y: 1,
                    floor: 7,
                },
            }],
        );
        let shown = oteryn_client_ui::chat::panel_text(&link.chat_panel());
        assert!(shown.contains("Ally: hello"), "{shown}");
        assert!(!shown.contains("[Say]"), "{shown}");
    }
    Ok(())
}
