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
fn stance_click_asks_for_that_stance_and_moves_the_pressed_state_at_once() -> TestResult {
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
                        [wanted],
                        "the pressed button follows the click"
                    );
                }
                confirm(&client.outbox, new);
                client.wait("the new stance", |app| pressed(app) == [wanted])?;
            }
        }
        Ok(())
    })
}

/// OTClient sends every click and marks the target of the last one before the server answers;
/// a refusal takes the mark back.
#[test]
fn quick_clicks_on_two_rows_are_both_sent_and_mark_the_last_target() -> TestResult {
    use oteryn_session::AttackIntentDisposition as Answer;
    /// The name and frame colours of the creature's row.
    fn colors(app: &mut App, target: oteryn_session::EntityRef) -> Option<(Color, Color)> {
        let row = attack_control(app, target)?;
        let world = app.world_mut();
        let frame = world
            .query::<(&battle::TargetFrame, &BorderColor, &ChildOf)>()
            .iter(world)
            .find_map(|(_, border, parent)| (parent.parent() == row).then_some(border.top))?;
        let name = world
            .query_filtered::<(Entity, &TextColor), With<battle::RowCaption>>()
            .iter(world)
            .find_map(|(entity, color)| {
                let line = world.get::<ChildOf>(entity)?.parent();
                (world.get::<ChildOf>(line)?.parent() == row).then_some(color.0)
            })?;
        Some((name, frame))
    }
    let red = Color::srgb_u8(255, 0, 0);
    let lit = Color::srgb_u8(255, 136, 136);
    let grey = Color::srgb_u8(136, 136, 136);
    scenario(move || {
        for size in SIZES {
            let first = row(7);
            let mut second = row(8);
            second.position.x += 1;
            second.entity.identity = [3; 16];
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_hud_fixture(&[first, second], None);
                let play = owner.play.as_mut().ok_or("play")?;
                play.view = play.view.clone().with_entities(vec![first, second])?;
                Ok(())
            })?;
            for wanted in [first, second] {
                client.click("the battle row", |app| attack_control(app, wanted.entity))?;
                let attacked = client.command("the attack", |command| match command {
                    PlayCommand::Battle(CombatCommand::Attack(target)) => Some(target),
                    _ => None,
                })?;
                assert_eq!(attacked, wanted.entity);
            }
            // The pointer is still over the second row.
            client.wait("the mark on the second row", |app| {
                colors(app, second.entity) == Some((lit, lit))
                    && colors(app, first.entity) == Some((grey, Color::NONE))
            })?;

            let state = client.link()?.battle_panel().combat.map(|mut state| {
                state.target = Some(first.entity);
                state
            });
            let answered = |client: &Client, target, answer| {
                client.outbox.battle_result(
                    crate::combat_input::CombatReport::Attack(answer),
                    state,
                    Some(CombatCommand::Attack(target)),
                );
            };
            answered(&client, first.entity, Answer::Ok);
            client.wait("still the second row", |app| {
                colors(app, second.entity) == Some((lit, lit))
            })?;
            answered(&client, second.entity, Answer::Rejected);
            client.wait("the first row again", |app| {
                colors(app, first.entity) == Some((red, red))
                    && colors(app, second.entity) == Some((Color::WHITE, Color::WHITE))
            })?;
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
