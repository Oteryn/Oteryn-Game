use oteryn_client::play::{
    CustomAction, HudAction, HudDock, HudPanel, SettingsState, UtilityAction,
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

fn press(code: KeyCode, modifiers: Modifiers) -> NormalizedInputEvent {
    NormalizedInputEvent::Key {
        code,
        modifiers,
        state: ButtonState::Pressed,
        repeat: false,
    }
}

// Tibia manual §4.1.2 and §4.1.12, captured 2026-09-28:
// https://www.tibia.com/gameguides/?subtopic=manual&section=controls
// TibiaWiki's pinned shortcut table also documents Ctrl+M and Ctrl+P:
// https://www.tibiawiki.com.br/index.php?title=Atalhos_do_Cliente&oldid=424068
// Layout choices follow Tibia manual §3 and §3.3, captured 2026-09-28:
// https://www.tibia.com/gameguides/?subtopic=manual&section=interface
#[test]
fn reference_profile_routes_keyboard_presets_and_restores_sidebar_choices()
-> Result<(), Box<dyn std::error::Error>> {
    let movement = [
        (KeyCode::new(26)?, KeyCode::ARROW_UP),   // W
        (KeyCode::new(7)?, KeyCode::ARROW_RIGHT), // D
        (KeyCode::new(22)?, KeyCode::ARROW_DOWN), // S
        (KeyCode::new(4)?, KeyCode::ARROW_LEFT),  // A
    ];
    let shortcuts = [
        (
            KeyCode::new(16)?,
            Modifier::Control,
            UtilityAction::ToggleServerMessages,
        ), // M
        (
            KeyCode::new(19)?,
            Modifier::Control,
            UtilityAction::ToggleVipWidget,
        ), // P
        (
            KeyCode::new(22)?,
            Modifier::Alt,
            UtilityAction::ToggleSkillsWidget,
        ), // S
    ];
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("preferences.json");
    let mut settings = SettingsState::new(Some(path.clone()));

    for chat_on in [true, false] {
        settings.apply_chat_preset(chat_on)?;
        for (letter, arrow) in movement {
            settings.input(&[NormalizedInputEvent::DeviceLost]);
            let input = press(letter, Modifiers::NONE);
            let expected = press(if chat_on { letter } else { arrow }, Modifiers::NONE);
            assert_eq!(
                settings.input_in_context(&[input], chat_on).0,
                [expected],
                "chat_on={chat_on}"
            );
            settings.input(&[NormalizedInputEvent::DeviceLost]);
            let input = press(arrow, Modifiers::NONE);
            assert_eq!(
                settings
                    .input_in_context(std::slice::from_ref(&input), chat_on)
                    .0,
                [input]
            );
        }

        for (code, modifier, action) in shortcuts {
            settings.input(&[NormalizedInputEvent::DeviceLost]);
            let (routed, opened_options) =
                settings.input_in_context(&[press(code, Modifiers::one(modifier))], chat_on);
            assert!(
                routed.is_empty(),
                "{action:?} also reached the feature input"
            );
            assert!(!opened_options);
            assert_eq!(
                settings.take_custom_actions(),
                [CustomAction::Utility { action }]
            );
        }
    }

    let root = [1280, 720];
    let mut edited = settings.preferences.clone();
    let panel = HudPanel::Resources;
    let scale = edited.ui_scale;
    assert!(
        edited
            .hud_layout
            .apply(HudAction::Dock(panel, HudDock::Left), root, scale)
    );
    let [left, _, width, _] = edited
        .hud_layout
        .rect(panel, root, scale)
        .ok_or("left sidebar missing")?;
    assert!(
        edited
            .hud_layout
            .apply(HudAction::Dock(panel, HudDock::Right), root, scale)
    );
    assert!(
        edited
            .hud_layout
            .apply(HudAction::Visible(panel, false), root, scale)
    );
    assert_eq!(edited.hud_layout.rect(panel, root, scale), None);
    assert!(
        edited
            .hud_layout
            .apply(HudAction::Visible(panel, true), root, scale)
    );
    settings.apply(edited);

    let reopened = SettingsState::new(Some(path));
    let layout = &reopened.preferences.hud_layout;
    assert_eq!(layout.pane(panel).dock, HudDock::Right);
    let [right, _, right_width, _] = layout
        .rect(panel, root, scale)
        .ok_or("right sidebar missing")?;
    assert_eq!(right_width, width);
    assert_eq!(left + right + width, root[0]);
    Ok(())
}
