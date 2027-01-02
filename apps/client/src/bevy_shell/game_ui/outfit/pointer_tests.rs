//! The outfit window driven by a real pointer in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{options_page::named, player_keys::creature};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
};
use oteryn_client_runtime::{
    appearance::{COMMAND_TYPE_APPEARANCE_CHANGE, Change, ChangeResult},
    raw_feature::GatedCommandResult,
};
use oteryn_session::{CommandStatus, WorldSpatialEntity, actor_motion::ActorMotion};

fn find(app: &mut App, wanted: impl Fn(&Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
}

#[test]
fn clicked_outfit_and_colour_are_sent_by_a_click_on_ok() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                let mut panel = panel();
                panel.open = true;
                outbox.bevy_outfit_test_panel(panel);
                Ok(())
            })?;
            assert!(
                named(&mut client.app, "look.portrait.130").is_some(),
                "the mage's row shows its creature"
            );
            client.click("the mage outfit", |app| {
                find(
                    app,
                    |kind| matches!(kind, Kind::Outfit(key) if key == "mage"),
                )
            })?;
            client.click("the last head colour", |app| {
                find(app, |kind| matches!(kind, Kind::Colour(0, 132)))
            })?;
            assert!(!client.link()?.appearance_panel().pending);
            client.click("OK", |app| find(app, |kind| matches!(kind, Kind::Ok)))?;
            let payload = client.command("appearance", |command| match command {
                PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_APPEARANCE_CHANGE => {
                    Some(command.payload)
                }
                _ => None,
            })?;
            let change = Change::decode(&payload).map_err(|error| format!("{error:?}"))?;
            assert_eq!(change.selection.outfit_key, "mage");
            assert_eq!(change.selection.colours, [132, 0, 0, 0]);
        }
        Ok(())
    })
}

/// The number of the command that carries the wish to ride.
const RIDE: u32 = 6242;

#[test]
fn ride_goes_out_only_after_ok_and_the_window_closes() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            let mut panel = panel();
            panel.open = true;
            outbox.bevy_outfit_test_panel(panel);
            outbox.bevy_mount_test_actor(WorldSpatialEntity {
                motion: Some(ActorMotion::default()),
                ..creature(1, 100, 100)
            });
            Ok(())
        })?;
        client.click("the Mount tab", |app| {
            find(app, |kind| matches!(kind, Kind::MountTab(true)))
        })?;
        client.click_scrolled("the horse", |app| {
            find(
                app,
                |kind| matches!(kind, Kind::Mount(key) if key == "horse"),
            )
        })?;
        client.click("Ride", |app| find(app, |kind| matches!(kind, Kind::Riding)))?;
        client.click("OK", |app| find(app, |kind| matches!(kind, Kind::Ok)))?;
        let next = |client: &mut Client| {
            client.command("the outfit or the ride", |command| match command {
                PlayCommand::Feature(command)
                    if [COMMAND_TYPE_APPEARANCE_CHANGE, RIDE].contains(&command.kind) =>
                {
                    Some(command)
                }
                _ => None,
            })
        };
        let outfit = next(&mut client)?;
        assert_eq!(outfit.kind, COMMAND_TYPE_APPEARANCE_CHANGE, "OK goes first");
        client.outbox.bevy_properties_result(
            &outfit,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: ChangeResult::Committed(2)
                    .encode()
                    .map_err(|error| format!("{error:?}"))?,
            },
        );
        client.wait("the closed outfit window", |app| {
            find(app, |kind| matches!(kind, Kind::Ok)).is_none()
        })?;
        let ride = next(&mut client)?;
        assert_eq!((ride.kind, ride.payload), (RIDE, vec![8, 1]));
        Ok(())
    })
}

#[test]
fn the_preview_choices_are_back_when_the_window_opens_again() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            owner.enter_character(Some([3; 16]));
            let mut panel = panel();
            panel.open = true;
            outbox.bevy_outfit_test_panel(panel);
            Ok(())
        })?;
        let floor = |app: &mut App| {
            find(app, |kind| {
                matches!(kind, Kind::Preview(animation::Control::Floor))
            })
        };
        client.click("Show floor", floor)?;
        client.click("Show bars", |app| {
            find(app, |kind| matches!(kind, Kind::Bars))
        })?;
        client.click("Cancel", |app| {
            find(app, |kind| matches!(kind, Kind::Close))
        })?;
        client.wait("the closed outfit window", |app| floor(app).is_none())?;
        client.link()?.appearance_open();
        client.wait("the bars of the preview", |app| {
            named(app, "outfit.preview.bars").is_some()
        })?;
        assert!(client.app.world().resource::<State>().playback.layers.floor);
        Ok(())
    })
}
