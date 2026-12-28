//! The outfit window driven by a real pointer in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
};
use oteryn_client_runtime::appearance::{COMMAND_TYPE_APPEARANCE_CHANGE, Change};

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
