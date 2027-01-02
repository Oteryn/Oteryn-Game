use super::*;
#[test]
fn configured_preference_utilities_reach_settings_owner() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::play::{CustomAction, UtilityAction};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, _outbox) = crate::play::play_channel();
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    link.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut preferences = owner.settings.preferences.clone();
    preferences.add_hotkey_profile("Zeta")?;
    preferences.hud_npc_names = Some(true);
    owner.settings.apply(preferences);
    for action in [
        UtilityAction::ToggleCreatureHuds,
        UtilityAction::ToggleCreatureHuds,
        UtilityAction::ToggleFpsLagIndicator,
        UtilityAction::NextHotkeyPreset,
    ] {
        let before = owner.settings.preferences.clone();
        let mut preferences = before.clone();
        preferences.custom_hotkeys.remove("CTRL+SHIFT+F9");
        preferences.assign_custom_hotkey("CTRL+SHIFT+F9", CustomAction::Utility { action })?;
        owner.settings.apply(preferences);
        owner.route_input(
            &[NormalizedInputEvent::Key {
                code: KeyCode::new(66)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
                repeat: false,
            }],
            false,
        );
        let after = &owner.settings.preferences;
        match action {
            UtilityAction::ToggleCreatureHuds => {
                assert_eq!(after.creature_bars, !before.creature_bars);
                assert_eq!(after.hud_names, [after.creature_bars; 3]);
                assert_eq!(after.hud_npc_names, Some(after.creature_bars));
            }
            UtilityAction::ToggleFpsLagIndicator => {
                assert_ne!(after.performance.show_fps, before.performance.show_fps)
            }
            UtilityAction::NextHotkeyPreset => assert_ne!(
                after.hotkey_contexts.selected,
                before.hotkey_contexts.selected
            ),
            _ => return Err("unexpected utility".into()),
        }
        owner.route_input(&[NormalizedInputEvent::DeviceLost], false);
    }
    Ok(())
}

#[test]
fn the_toggle_sound_hotkey_silences_the_client_and_is_saved()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{CustomAction, SettingsState, UtilityAction};
    use oteryn_input_actions::{KeyCode, Modifier};
    use oteryn_session::{AppliedDelta, SessionEvent};
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let mut host = HostOwner::new(Some(path.clone()))?;
    let (link, _commands, outbox) = play_channel();
    let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    install(&mut host, view, link);
    let action = UtilityAction::ToggleSound;
    // The hotkey page offers it, and no key has it until the player gives it one.
    let offered = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .custom_hotkey_choices();
    let choice = CustomAction::Utility { action };
    assert!(offered.contains(&(action.label().into(), choice.clone())));
    let mut preferences = host.settings.preferences.clone();
    assert!(
        !preferences
            .custom_hotkeys
            .values()
            .any(|key| *key == choice)
    );
    preferences.assign_custom_hotkey("CTRL+SHIFT+F9", choice)?;
    host.settings.apply(preferences);
    for muted in [true, false] {
        host.route_input(
            &[NormalizedInputEvent::Key {
                code: KeyCode::new(66)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
                repeat: false,
            }],
            false,
        );
        host.route_input(&[NormalizedInputEvent::DeviceLost], false);
        assert_eq!(host.settings.preferences.audio.muted, muted);
        // The play view takes the settings on the next frame and gives none of its own back.
        let play = host.play.as_mut().ok_or("play")?;
        host.settings.restore(&mut play.view, [960, 720])?;
        host.settings.capture(&mut play.view)?;
        assert_eq!(play.view.preferences().audio.gain() == 0., muted);
        outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::ChatLine::Private {
                speaker_name: "Bryn".into(),
                text: "Hello".into(),
            },
        })]);
        play.view.tick(&play.link).map_err(|_| "tick")?;
        assert_eq!(play.view.take_ui_sounds().is_empty(), muted);
        let saved = SettingsState::new(Some(path.clone()));
        assert_eq!(saved.preferences.audio.muted, muted);
    }
    Ok(())
}

use crate::play::{PlayView, play_channel};
use oteryn_input_actions::{
    ButtonState, Modifiers, MouseButton, PointerCoordinate, PointerDelta, PointerMotion,
    PointerPosition,
};
use oteryn_renderer::TileCoord;

fn install(host: &mut HostOwner, mut view: PlayView, link: crate::play::PlayLink) {
    view.use_shared_frontend();
    link.use_shared_frontend();
    host.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    host.phase = crate::bevy_shell::owner::Phase::Playing;
}

#[test]
fn autowalk_bevy_left_ground_release_sends_native_target() -> Result<(), Box<dyn std::error::Error>>
{
    let mut host = HostOwner::new(None)?;
    let view = PlayView::new(TileCoord::new(100, 100), -3, &[])?;
    let tile = crate::input::click_tile(view.scene().view(), 48.0, 48.0).ok_or("map tile")?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_target_walk_selected();
    install(&mut host, view, link);
    host.route_input(
        &[
            NormalizedInputEvent::PointerMoved {
                position: PointerPosition::new(
                    PointerCoordinate::new(48)?,
                    PointerCoordinate::new(48)?,
                ),
                motion: PointerMotion::new(PointerDelta::new(0)?, PointerDelta::new(0)?),
            },
            NormalizedInputEvent::MouseButton {
                button: MouseButton::PRIMARY,
                state: ButtonState::Pressed,
                modifiers: Modifiers::NONE,
            },
        ],
        false,
    );
    host.route_input(
        &[NormalizedInputEvent::MouseButton {
            button: MouseButton::PRIMARY,
            state: ButtonState::Released,
            modifiers: Modifiers::NONE,
        }],
        false,
    );
    let play = host.play.as_mut().ok_or("play")?;
    play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::TargetWalk(oteryn_session::ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: -3
        })
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn autowalk_bevy_wasd_and_arrows_cancel_before_manual_step()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::KeyCode;
    for code in [
        KeyCode::ARROW_UP,
        KeyCode::ARROW_RIGHT,
        KeyCode::ARROW_DOWN,
        KeyCode::ARROW_LEFT,
        KeyCode::new(26)?,
        KeyCode::new(7)?,
        KeyCode::new(22)?,
        KeyCode::new(4)?,
    ] {
        let mut host = HostOwner::new(None)?;
        let mut prefs = host.settings.preferences.clone();
        prefs.controls.movement = crate::play::MovementKeys::ArrowsAndWasd;
        host.settings.apply(prefs);
        let mut view = PlayView::new(TileCoord::new(100, 100), -3, &[])?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_target_walk_selected();
        outbox.battle_publish(
            Some(oteryn_session::ActorCombatState {
                target: Some(oteryn_session::EntityRef {
                    identity: [7; 16],
                    generation: 1,
                }),
                modes: oteryn_session::FightModes::DEFAULT,
                in_fight: true,
            }),
            Some(-3),
            &[],
        );
        view.primary_click(TileCoord::new(98, 100), &link)?;
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        assert!(matches!(
            commands.try_recv()?,
            crate::combat_input::PlayCommand::TargetWalk(_)
        ));
        view.primary_click(TileCoord::new(97, 100), &link)?;
        install(&mut host, view, link);
        host.route_input(
            &[NormalizedInputEvent::Key {
                code,
                state: ButtonState::Pressed,
                modifiers: Modifiers::NONE,
                repeat: false,
            }],
            false,
        );
        let crate::combat_input::PlayCommand::ServerMechanic(stop) = commands.try_recv()? else {
            return Err("stop before step".into());
        };
        assert_eq!(stop.payload, [16, 1]);
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
        assert!(
            play.link
                .fixture_step_command(commands.try_recv()?)
                .is_some()
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
#[test]
fn manual_turn_keeps_the_active_attack() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{KeyCode, Modifier};
    for (name, modifier) in [
        ("CTRL", Modifier::Control),
        ("ALT", Modifier::Alt),
        ("SHIFT", Modifier::Shift),
    ] {
        let mut host = HostOwner::new(None)?;
        let mut prefs = host.settings.preferences.clone();
        prefs.rotation_modifier = name.into();
        host.settings.apply(prefs);
        let mut view = PlayView::new(TileCoord::new(100, 100), -7, &[])?;
        view.set_preferences(host.settings.preferences.clone())?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_target_walk_selected();
        outbox.battle_publish(
            Some(oteryn_session::ActorCombatState {
                target: Some(oteryn_session::EntityRef {
                    identity: [7; 16],
                    generation: 1,
                }),
                modes: oteryn_session::FightModes::DEFAULT,
                in_fight: true,
            }),
            Some(-7),
            &[],
        );
        install(&mut host, view, link);
        host.route_input(
            &[NormalizedInputEvent::Key {
                code: KeyCode::ARROW_UP,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(modifier),
                repeat: false,
            }],
            false,
        );
        let crate::combat_input::PlayCommand::ServerMechanic(turn) = commands.try_recv()? else {
            return Err("turn must preserve combat".into());
        };
        assert_eq!(turn.payload, [26, 2, 8, 1]);
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn alt_arrows_on_visible_minimap_do_not_step_or_cancel_walking()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{KeyCode, Modifier};
    let mut host = HostOwner::new(None)?;
    assert!(host.settings.preferences.panel_visible("minimap"));
    let mut view = PlayView::new(TileCoord::new(100, 100), -3, &[])?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_target_walk_selected();
    view.primary_click(TileCoord::new(98, 100), &link)?;
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::TargetWalk(_)
    ));
    let goal = link.target_walk_state().goal.ok_or("active walk goal")?;
    install(&mut host, view, link);
    for code in [
        KeyCode::ARROW_RIGHT,
        KeyCode::ARROW_LEFT,
        KeyCode::ARROW_UP,
        KeyCode::ARROW_DOWN,
    ] {
        host.route_input(
            &[NormalizedInputEvent::Key {
                code,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Alt),
                repeat: false,
            }],
            false,
        );
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
        assert!(commands.try_recv().is_err());
        assert_eq!(play.link.target_walk_state().goal, Some(goal));
    }
    Ok(())
}

#[test]
fn an_action_on_alt_arrow_runs_beside_the_visible_minimap() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::play::{CustomAction, UtilityAction};
    use oteryn_input_actions::{KeyCode, Modifier};
    let mut host = HostOwner::new(None)?;
    assert!(host.settings.preferences.panel_visible("minimap"));
    let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    let (link, _commands, _outbox) = play_channel();
    install(&mut host, view, link);
    let action = UtilityAction::ToggleFpsLagIndicator;
    host.settings
        .preferences
        .assign_custom_hotkey("ALT+ARROWLEFT", CustomAction::Utility { action })?;
    let before = host.settings.preferences.performance.show_fps;
    host.route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::ARROW_LEFT,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Alt),
            repeat: false,
        }],
        false,
    );
    assert_ne!(host.settings.preferences.performance.show_fps, before);
    Ok(())
}

/// The same key while the player writes: the message field has no use for it.
#[test]
fn an_action_on_alt_arrow_runs_while_the_player_writes() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{CustomAction, UtilityAction};
    use oteryn_input_actions::{KeyCode, Modifier};
    let mut host = HostOwner::new(None)?;
    let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    let (link, _commands, _outbox) = play_channel();
    install(&mut host, view, link);
    let action = UtilityAction::ToggleFpsLagIndicator;
    host.settings
        .preferences
        .assign_custom_hotkey("ALT+ARROWLEFT", CustomAction::Utility { action })?;
    let before = host.settings.preferences.performance.show_fps;
    let press = |host: &mut HostOwner, code| {
        crate::bevy_shell::input::route_keyboard(
            host,
            NormalizedInputEvent::Key {
                code,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Alt),
                repeat: false,
            },
            false,
            Some(true),
        );
    };
    press(&mut host, KeyCode::ARROW_RIGHT);
    assert_eq!(host.settings.preferences.performance.show_fps, before);
    press(&mut host, KeyCode::ARROW_LEFT);
    assert_ne!(host.settings.preferences.performance.show_fps, before);
    Ok(())
}

#[test]
fn corpse_looting_schemes_route_the_selected_mouse_gesture()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
    for (scheme, button, modifiers) in [
        (1, MouseButton::SECONDARY, Modifiers::NONE),
        (
            2,
            MouseButton::SECONDARY,
            Modifiers::one(oteryn_input_actions::Modifier::Shift),
        ),
        (3, MouseButton::PRIMARY, Modifiers::NONE),
    ] {
        let mut host = HostOwner::new(None)?;
        let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
        let tile = view.click_tile(48., 48.).ok_or("map tile")?;
        let id = [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1];
        view = view.with_entities(vec![WorldSpatialEntity {
            motion: None,
            entity: EntityRef {
                identity: id,
                generation: 1,
            },
            kind: EntityKind::Corpse,
            position: ActorPosition {
                x: tile.x,
                y: tile.y,
                floor: 7,
            },
            display_name: None,
            detail: EntityDetail::Object {
                item_definition_ref: 42,
                quantity: 1,
                item_handle: None,
            },
        }])?;
        host.settings.preferences.gameplay.loot_click = scheme;
        if scheme == 1 {
            host.settings.preferences.controls.scheme = crate::play::MouseScheme::Classic;
        }
        view.set_preferences(host.settings.preferences.clone())?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_quick_loot_selected(true);
        install(&mut host, view, link);
        host.route_input(
            &[
                NormalizedInputEvent::PointerMoved {
                    position: PointerPosition::new(
                        PointerCoordinate::new(48)?,
                        PointerCoordinate::new(48)?,
                    ),
                    motion: PointerMotion::new(PointerDelta::new(0)?, PointerDelta::new(0)?),
                },
                NormalizedInputEvent::MouseButton {
                    button,
                    state: ButtonState::Pressed,
                    modifiers,
                },
            ],
            false,
        );
        host.route_input(
            &[NormalizedInputEvent::MouseButton {
                button,
                state: ButtonState::Released,
                modifiers,
            }],
            false,
        );
        let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("wrong routed action".into());
        };
        assert_eq!(command.capability, 98);
        assert_eq!(
            oteryn_client_ui::quick_loot::decode_quick_loot_request(&command.payload)
                .map_err(|e| format!("{e:?}"))?
                .corpse,
            Some(id)
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn the_ground_container_key_opens_the_selected_container() -> Result<(), Box<dyn std::error::Error>>
{
    let handle = 42.try_into()?;
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    let view = PlayView::bevy_ground_container(&outbox, handle)?;
    install(&mut host, view, link);
    while commands.try_recv().is_ok() {}
    host.route_input(
        &[NormalizedInputEvent::Key {
            code: oteryn_input_actions::KeyCode::new(14)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
            repeat: false,
        }],
        false,
    );
    assert_eq!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ContainerView(
            oteryn_session::container_tree::ContainerViewIntent::Open {
                handle,
                replace_view: None
            }
        )
    );
    Ok(())
}

/// The loyalty bonus has no key until the player gives it one; it then shows the skills widget.
#[test]
fn a_chosen_loyalty_key_toggles_the_skills_widget() -> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, _outbox) = play_channel();
    let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    install(&mut host, view, link);
    let mut preferences = host.settings.preferences.clone();
    preferences.rebind("0274-loyalty-skills-open", "CTRL+ALT+SHIFT+F7")?;
    host.settings.apply(preferences);
    host.route_input(
        &[NormalizedInputEvent::Key {
            code: oteryn_input_actions::KeyCode::new(64)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control)
                .with(Modifier::Alt)
                .with(Modifier::Shift),
            repeat: false,
        }],
        false,
    );
    let play = host.play.as_ref().ok_or("play")?;
    assert_eq!(host.settings.take_skills_toggles(&play.link), 1);
    Ok(())
}

/// F3 has no default action and F1 is given away here: both still equip their items, and the
/// new key of the first bar slot does not.
#[test]
fn an_item_key_works_on_a_function_key_without_another_action()
-> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    outbox.bevy_equip_capabilities(false);
    outbox.bevy_hotkey_equip_items(vec![256, 512]);
    assert!(link.hotkey_equip_assign(0, 256));
    assert!(link.hotkey_equip_assign(2, 512));
    install(&mut host, view, link);
    let mut preferences = host.settings.preferences.clone();
    preferences.rebind("local-spell-action-bar-spell-1", "CTRL+ALT+SHIFT+F7")?;
    host.settings.apply(preferences);
    let mut press = |code: u16, modifiers: Modifiers| -> Result<_, Box<dyn std::error::Error>> {
        host.route_input(
            &[NormalizedInputEvent::Key {
                code: oteryn_input_actions::KeyCode::new(code)?,
                state: ButtonState::Pressed,
                modifiers,
                repeat: false,
            }],
            false,
        );
        let mut equipped = Vec::new();
        while let Ok(command) = commands.try_recv() {
            if let crate::combat_input::PlayCommand::ServerMechanic(command) = command
                && command.capability == 179
            {
                equipped.push(command.payload);
            }
        }
        outbox.bevy_hotkey_equip_result(
            &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
                command_id: 1,
                status: oteryn_client_runtime::server_mechanic::CommandStatus::Accepted,
                server_sequence: 1,
                payload: vec![8, 1],
            },
        );
        Ok(equipped)
    };
    assert_eq!(press(60, Modifiers::NONE)?, [[0, 0, 2, 0]]);
    assert_eq!(press(58, Modifiers::NONE)?, [[0, 0, 1, 0]]);
    let moved = Modifiers::one(Modifier::Control)
        .with(Modifier::Alt)
        .with(Modifier::Shift);
    assert!(press(64, moved)?.is_empty());
    Ok(())
}
