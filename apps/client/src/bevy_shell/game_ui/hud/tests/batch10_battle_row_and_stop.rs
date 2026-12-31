//! The row menu of the battle list and the Stop button under a real pointer in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors};
use oteryn_session::target_move::{
    COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, decode_target_move_intent,
};

const NEAR: EntityRef = EntityRef {
    identity: [2; 16],
    generation: 3,
};
const WANTED: EntityRef = EntityRef {
    identity: [3; 16],
    generation: 3,
};

/// Two actors of the kind in view and in the battle list, and a server that offers following.
fn meet(kind: EntityKind, size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        let rows = [
            actor(kind, NEAR, "Near", [101, 100]),
            actor(kind, WANTED, "Wanted", [102, 100]),
        ];
        outbox.bevy_hud_fixture(&rows, None);
        outbox.bevy_target_walk_selected();
        show_actors(owner, rows.to_vec())
    })
}

#[test]
fn follow_in_the_menu_of_a_player_row_follows_that_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = meet(EntityKind::Player, size)?;
            client
                .player_right_click("the second battle row", |app| attack_control(app, WANTED))?;
            client.choose("Follow")?;
            let mut attacked = false;
            let followed = client.command("follow", |command| match command {
                PlayCommand::ServerMechanic(command)
                    if command.command_type == COMMAND_TYPE_TARGET_MOVE_INTENT =>
                {
                    decode_target_move_intent(&command.payload).ok()
                }
                PlayCommand::Battle(_) | PlayCommand::Combat(_) => {
                    attacked = true;
                    None
                }
                _ => None,
            })?;
            assert_eq!(followed, TargetMoveIntent::Follow(WANTED));
            assert!(!attacked, "a right click on the row only opens its menu");
        }
        Ok(())
    })
}

/// Whether the row of `target` draws the red frame of the attacked creature, which is lighter
/// under the pointer (`CreatureButtonColors.onTargeted`).
fn framed(app: &mut App, target: EntityRef) -> bool {
    let row = attack_control(app, target);
    let world = app.world_mut();
    world
        .query_filtered::<(&ChildOf, &BorderColor), With<battle::TargetFrame>>()
        .iter(world)
        .any(|(parent, border)| {
            Some(parent.parent()) == row
                && [(255, 0, 0), (255, 136, 136)]
                    .iter()
                    .any(|(r, g, b)| *border == BorderColor::all(Color::srgb_u8(*r, *g, *b)))
        })
}

fn stop_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| matches!(action.command, Command::Stop).then_some(entity))
}

#[test]
fn stop_button_cancels_the_attack_and_clears_the_red_frame_at_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = meet(EntityKind::Creature, size)?;
            client.click("the second battle row", |app| attack_control(app, WANTED))?;
            let target = client.command("attack", |command| match command {
                PlayCommand::Battle(CombatCommand::Attack(target)) => Some(target),
                _ => None,
            })?;
            assert_eq!(target, WANTED);
            client.outbox.bevy_hud_attack_reply(WANTED);
            client.wait("the red frame", |app| framed(app, WANTED))?;
            client.drain();

            client.click("Stop", stop_button)?;
            client.command("stop", |command| {
                matches!(command, PlayCommand::Battle(CombatCommand::Stop)).then_some(())
            })?;
            client.wait("the frame to go with the click", |app| !framed(app, WANTED))?;
            client.outbox.bevy_hud_fixture(
                &[
                    actor(EntityKind::Creature, NEAR, "Near", [101, 100]),
                    actor(EntityKind::Creature, WANTED, "Wanted", [102, 100]),
                ],
                None,
            );
            client.wait("the row without a frame", |app| {
                attack_control(app, WANTED).is_some() && !framed(app, WANTED)
            })?;
        }
        Ok(())
    })
}

#[test]
fn enter_on_a_focused_battle_row_attacks_and_leaves_the_chat_off() -> TestResult {
    scenario(|| {
        let mut client = meet(EntityKind::Creature, SIZES[0])?;
        client.enter_on("the second battle row", |app| attack_control(app, WANTED))?;
        let target = client.command("attack", |command| match command {
            PlayCommand::Battle(CombatCommand::Attack(target)) => Some(target),
            _ => None,
        })?;
        assert_eq!(target, WANTED);
        client.enter_opens_chat()
    })
}

#[test]
fn space_on_a_focused_battle_row_attacks_it_and_runs_no_hotkey() -> TestResult {
    use crate::{
        bevy_shell::click_harness::player_keys::PlayerKey,
        play::{CustomAction, SpecialAction},
    };
    scenario(|| {
        let mut client = meet(EntityKind::Creature, SIZES[0])?;
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            let mut preferences = owner.settings.preferences.clone();
            preferences.assign_custom_hotkey(
                "SPACE",
                CustomAction::Special {
                    action: SpecialAction::AttackNext,
                },
            )?;
            owner.settings.apply(preferences);
        }
        client
            .link()?
            .chat_set_mode(oteryn_client_ui::chat::ComposerMode::Off);
        client.wait("the second battle row", |app| {
            attack_control(app, WANTED).is_some()
        })?;
        let row = attack_control(&mut client.app, WANTED).ok_or("row")?;
        client
            .app
            .world_mut()
            .resource_mut::<bevy::input_focus::InputFocus>()
            .set(row, bevy::input_focus::FocusCause::Navigated);
        client.drain();
        client.player_key(PlayerKey::SPACE)?;
        let target = client.command("attack", |command| match command {
            PlayCommand::Battle(CombatCommand::Attack(target)) => Some(target),
            _ => None,
        })?;
        assert_eq!(target, WANTED, "the hotkey attacked the next creature");
        Ok(())
    })
}
