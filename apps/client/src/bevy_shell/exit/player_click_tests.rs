//! Closing the window during a fight with the pointer, in the whole client.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, actor, player_keys::PlayerKey, scenario, show_actors,
        },
        owner::Phase,
    },
    combat_input::PlayCommand,
};
use oteryn_session::{ActorCombatState, EntityKind, EntityRef, FightModes};

const RAT: EntityRef = EntityRef {
    identity: [3; 16],
    generation: 4,
};

fn named(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == wanted).then_some(entity))
}

fn fighting(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        owner.settings.preferences.miscellaneous.confirm_exit = true;
        let rat = actor(EntityKind::Creature, RAT, "Rat", [101, 100]);
        show_actors(owner, vec![rat])?;
        outbox.battle_publish(
            Some(ActorCombatState {
                target: Some(RAT),
                modes: FightModes::DEFAULT,
                in_fight: true,
            }),
            Some(7),
            std::slice::from_ref(&rat),
        );
        Ok(())
    })
}

/// The window's own close button.
fn close_window(client: &mut Client) -> TestResult {
    let world = client.app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)?;
    world.write_message(WindowCloseRequested { window });
    client.shown("the exit question", |app| named(app, "exit.prompt"))?;
    assert_eq!(client.app.should_exit(), None, "nobody chose to exit yet");
    assert_eq!(
        client.app.world().non_send::<HostOwner>().phase,
        Phase::Playing
    );
    Ok(())
}

fn no_logout(client: &mut Client) {
    while let Ok(command) = client.commands.try_recv() {
        assert!(
            !matches!(command, PlayCommand::Logout),
            "logged out without being asked to"
        );
    }
}

#[test]
fn closing_the_window_in_a_fight_asks_first_and_exit_ends_the_app() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = fighting(size)?;
            close_window(&mut client)?;
            no_logout(&mut client);
            // Cancel plays on.
            client.click("cancel", |app| named(app, "exit.no"))?;
            client.wait("the closed question", |app| {
                named(app, "exit.panel").is_none()
            })?;
            assert_eq!(client.app.should_exit(), None);
            assert!(client.link().is_ok(), "cancel ended the session");
            no_logout(&mut client);

            close_window(&mut client)?;
            client.click("exit", |app| named(app, "exit.yes"))?;
            // The client asks the server for the logout before it closes.
            client.command("logout", |command| {
                matches!(command, PlayCommand::Logout).then_some(())
            })?;
            client.wait("the end of the app", |app| app.should_exit().is_some())?;
            assert_eq!(client.app.should_exit(), Some(AppExit::Success));
            let owner = client.app.world().non_send::<HostOwner>();
            assert_eq!(owner.phase, Phase::Closed);
            assert!(owner.play.is_none(), "the session is gone");
        }
        Ok(())
    })
}

/// Enter answers the question with Logout and Escape with Cancel.
#[test]
fn enter_logs_out_and_escape_plays_on_in_the_exit_question() -> TestResult {
    scenario(|| {
        let mut client = fighting(SIZES[0])?;
        for (key, logout) in [(PlayerKey::ESCAPE, false), (PlayerKey::ENTER, true)] {
            close_window(&mut client)?;
            client.player_key(key)?;
            client.wait("the closed question", |app| {
                named(app, "exit.panel").is_none()
            })?;
            assert_eq!(client.app.should_exit(), None);
            if logout {
                client.command("logout", |command| {
                    matches!(command, PlayCommand::Logout).then_some(())
                })?;
            } else {
                no_logout(&mut client);
            }
        }
        Ok(())
    })
}
