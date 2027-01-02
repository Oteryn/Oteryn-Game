//! A mount chosen with the mouse goes out with OK, stays chosen after a refusal and
//! closes the window once the server has taken it.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
};
use oteryn_client_runtime::{
    appearance::{CAPABILITY_APPEARANCE_V1, COMMAND_TYPE_APPEARANCE_CHANGE, Change, ChangeResult},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_session::CommandStatus;

fn find(app: &mut App, wanted: impl Fn(&Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
}

/// Clicks OK and returns the command with the change it carries.
fn confirm(client: &mut Client) -> TestResult<(FeatureCommand, Change)> {
    client.click("OK", |app| find(app, |kind| matches!(kind, Kind::Ok)))?;
    let command = client.command("appearance", |command| match command {
        PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_APPEARANCE_CHANGE => {
            Some(command)
        }
        _ => None,
    })?;
    let change = Change::decode(&command.payload).map_err(|error| format!("{error:?}"))?;
    Ok((command, change))
}

/// `appearance_change::change_appearance` of the game server answers with this result.
fn answer(client: &Client, command: &FeatureCommand, id: u64, result: ChangeResult) -> TestResult {
    client.outbox.bevy_properties_result(
        command,
        &GatedCommandResult {
            command_id: id,
            server_sequence: id,
            status: CommandStatus::Accepted,
            payload: result.encode().map_err(|error| format!("{error:?}"))?,
        },
    );
    Ok(())
}

#[test]
fn a_clicked_mount_is_sent_by_ok_and_survives_a_refusal() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                let mut panel = panel();
                panel.open = true;
                outbox.bevy_outfit_test_panel(panel);
                Ok(())
            })?;
            client.option_reads("No mount")?;
            client.click("the Mount tab", |app| {
                find(app, |kind| matches!(kind, Kind::MountTab(true)))
            })?;
            client.click_scrolled("the horse", |app| {
                find(
                    app,
                    |kind| matches!(kind, Kind::Mount(key) if key == "horse"),
                )
            })?;
            client.option_reads("/ Mount: ")?;

            let (command, change) = confirm(&mut client)?;
            assert_eq!(command.capability, CAPABILITY_APPEARANCE_V1);
            assert_eq!(change.selection.mount_key.as_deref(), Some("horse"));
            assert_eq!(change.selection.outfit_key, "knight");
            assert_eq!(change.expected_root_revision, 1);
            answer(&client, &command, 1, ChangeResult::Rejected)?;
            client.option_reads("The server refused the appearance request")?;
            client.option_reads("/ Mount: ")?;

            let (command, change) = confirm(&mut client)?;
            assert_eq!(change.selection.mount_key.as_deref(), Some("horse"));
            answer(&client, &command, 2, ChangeResult::Committed(2))?;
            client.wait("the closed outfit window", |app| {
                find(app, |kind| matches!(kind, Kind::Ok)).is_none()
            })?;
        }
        Ok(())
    })
}
