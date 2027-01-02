//! The rune crosshair on a battle list row.
use super::*;

#[test]
fn battle_rune_crosshair_uses_clicked_creature_and_disarms() -> TestResult {
    battle_rune_crosshair(false, RuneActivation::Ready)
}

#[test]
fn battle_rune_crosshair_uses_focused_player_on_enter_and_disarms() -> TestResult {
    battle_rune_crosshair(true, RuneActivation::Ready)
}

#[test]
fn battle_rune_crosshair_ends_with_its_click_and_the_next_click_attacks() -> TestResult {
    battle_rune_crosshair(false, RuneActivation::RepeatBeforeReply)
}

#[test]
fn battle_rune_crosshair_activates_rows_while_combat_pending() -> TestResult {
    for keyboard in [false, true] {
        battle_rune_crosshair(keyboard, RuneActivation::CombatPending)?;
    }
    Ok(())
}

#[test]
fn battle_rune_crosshair_sends_monster_use_with_on_wire() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for keyboard in [false, true] {
                battle_rune_crosshair(keyboard, RuneActivation::MonsterWire)
                    .map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "Battle List wire test panicked")?
        .map_err(Into::into)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RuneActivation {
    Ready,
    RepeatBeforeReply,
    CombatPending,
    MonsterWire,
}

fn battle_rune_crosshair(keyboard: bool, scenario: RuneActivation) -> TestResult {
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
    use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};
    use oteryn_client_ui::world_interaction::menu::Menu;
    use oteryn_session::{CharacterInventory, ItemEntry};

    let (mut app, mut commands, outbox) = app()?;
    let mut target = row(7);
    if keyboard && scenario != RuneActivation::MonsterWire {
        target.kind = EntityKind::Player;
    }
    outbox.bevy_hud_fixture(&[target], None);
    let rune = ItemEntry {
        appearance_id: 3160,
        handle: 12.try_into()?,
        item_definition_ref: 3160.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            entries: vec![rune],
            ..default()
        }),
        None,
        false,
        false,
    );
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
            .with_entities(vec![target])?;
        if scenario == RuneActivation::CombatPending {
            play.link
                .battle_request(oteryn_client_ui::battle::Action::Fight(
                    FightMode::Defensive,
                ));
            assert!(matches!(
                commands.try_recv()?,
                PlayCommand::Battle(CombatCommand::Modes(_))
            ));
            assert!(play.link.battle_panel().pending);
        }
        let menu = Menu::new(Target::Item(rune.handle), true, false).with_targeting(true);
        assert!(
            play.view
                .world_context_choose(&play.link, &menu, Action::UseRune)
        );
        assert!(play.link.use_with_armed());
    }

    app.update();
    let entity = attack_control(&mut app, target.entity).ok_or("battle row")?;
    if keyboard {
        let world = app.world_mut();
        world.init_resource::<InputFocus>();
        world
            .resource_mut::<InputFocus>()
            .set(entity, FocusCause::Navigated);
        let focused = world.resource::<InputFocus>().get().ok_or("focused row")?;
        let window = world.spawn_empty().id();
        world.trigger(FocusedInput::new(
            focused,
            KeyboardInput {
                key_code: KeyCode::Enter,
                logical_key: Key::Enter,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            },
            window,
        ));
        world.flush();
    } else {
        primary_battle_click(&mut app, entity);
    }

    if scenario == RuneActivation::MonsterWire {
        let PlayCommand::WorldContext(command) = commands.try_recv()? else {
            return Err("armed Battle List row did not queue a world interaction".into());
        };
        assert!(commands.try_recv().is_err(), "no additional attack command");
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(battle_rune_wire::assert_battle_rune_wire(
                &command, rune, target,
            ));
    }

    let expected = Command {
        action: Action::UseOn(rune.handle),
        target: Target::Creature(target.entity),
        selection: Some(Selection {
            position: target.position,
            binding: None,
        }),
    };
    assert!(
        matches!(commands.try_recv()?, PlayCommand::WorldContext(command) if command == expected),
        "armed Battle List activation must emit use-on for the exact row"
    );
    assert!(commands.try_recv().is_err(), "no additional attack command");
    {
        let host = app.world().non_send::<HostOwner>();
        assert!(!host.play.as_ref().ok_or("play")?.link.use_with_armed());
    }
    if scenario == RuneActivation::RepeatBeforeReply {
        primary_battle_click(&mut app, entity);
        assert!(
            matches!(
                commands.try_recv()?,
                PlayCommand::Battle(CombatCommand::Attack(entity)) if entity == target.entity
            ),
            "a second row click is a plain attack, sent behind the rune use"
        );
        assert!(commands.try_recv().is_err(), "nothing else");
    }
    Ok(())
}
