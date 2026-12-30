//! The stance buttons and the battle list under a real pointer in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use bevy::ui::Checked;
use oteryn_client_runtime::world_interaction::{
    Action, Command as WorldCommand, Selection, Target,
};
use oteryn_client_ui::world_interaction::menu::Menu;
use oteryn_session::{ActorCombatState, CharacterInventory, FightModes, ItemEntry};

/// The stance buttons shown as pressed.
fn pressed(app: &mut App) -> Vec<FightMode> {
    let world = app.world_mut();
    world
        .query_filtered::<&HudAction, With<Checked>>()
        .iter(world)
        .filter_map(|action| match action.command {
            Command::Fight(mode) => Some(mode),
            _ => None,
        })
        .collect()
}

fn stance(app: &mut App, wanted: FightMode) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action.command, Command::Fight(mode) if mode == wanted).then_some(entity)
        })
}

/// The server confirms the fight modes.
fn confirm(outbox: &crate::play::Outbox, modes: FightModes) {
    outbox.battle_publish(
        Some(ActorCombatState {
            target: None,
            modes,
            in_fight: false,
        }),
        Some(7),
        &[],
    );
}

#[test]
fn stance_click_asks_for_that_stance_and_the_server_moves_the_pressed_state() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (before, wanted) in [
                (FightMode::Balanced, FightMode::Offensive),
                (FightMode::Offensive, FightMode::Balanced),
                (FightMode::Balanced, FightMode::Defensive),
            ] {
                let old = FightModes {
                    fight_mode: before,
                    ..FightModes::DEFAULT
                };
                let new = FightModes {
                    fight_mode: wanted,
                    ..old
                };
                let mut client = Client::new(size, |_, outbox| {
                    confirm(outbox, old);
                    Ok(())
                })?;
                client.wait("the confirmed stance", |app| pressed(app) == [before])?;
                client.click(&format!("{wanted:?}"), |app| stance(app, wanted))?;
                let asked = client.command("fight modes", |command| match command {
                    PlayCommand::Battle(CombatCommand::Modes(modes)) => Some(modes),
                    _ => None,
                })?;
                assert_eq!(asked, new);
                for _ in 0..3 {
                    client.app.update();
                    assert_eq!(
                        pressed(&mut client.app),
                        [before],
                        "the pressed button waits for the server"
                    );
                }
                confirm(&client.outbox, new);
                client.wait("the new stance", |app| pressed(app) == [wanted])?;
            }
        }
        Ok(())
    })
}

#[test]
fn armed_rune_clicked_on_a_battle_row_names_that_creature() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let near = row(7);
            let mut wanted = row(8);
            wanted.position.x += 1;
            wanted.entity.identity = [3; 16];
            let rune = ItemEntry {
                appearance_id: 3160,
                handle: 12.try_into()?,
                item_definition_ref: 3160.try_into()?,
                count: 1.try_into()?,
                sub_type: 0,
            };
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_hud_fixture(&[near, wanted], None);
                crate::play::PlayLink::bevy_items_fixture(
                    outbox,
                    Some(CharacterInventory {
                        entries: vec![rune],
                        ..default()
                    }),
                    None,
                    false,
                    false,
                );
                let play = owner.play.as_mut().ok_or("play")?;
                play.view = play.view.clone().with_entities(vec![near, wanted])?;
                Ok(())
            })?;
            {
                let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
                let play = owner.play.as_mut().ok_or("play")?;
                let menu = Menu::new(Target::Item(rune.handle), true, false).with_targeting(true);
                assert!(
                    play.view
                        .world_context_choose(&play.link, &menu, Action::UseRune)
                );
            }
            assert!(client.link()?.use_with_armed());
            client.click("the second battle row", |app| {
                attack_control(app, wanted.entity)
            })?;
            let mut attacked = false;
            let used = client.command("rune use", |command| match command {
                PlayCommand::WorldContext(command) => Some(command),
                PlayCommand::Battle(CombatCommand::Attack(_)) => {
                    attacked = true;
                    None
                }
                _ => None,
            })?;
            assert!(!attacked, "the armed rune replaces the attack");
            assert_eq!(
                used,
                WorldCommand {
                    action: Action::UseOn(rune.handle),
                    target: Target::Creature(wanted.entity),
                    selection: Some(Selection {
                        position: wanted.position,
                        binding: None,
                    }),
                }
            );
            assert!(!client.link()?.use_with_armed(), "one click, one use");
        }
        Ok(())
    })
}
