//! A bug reported with Ctrl+Z, the keyboard and the mouse in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};

const BUG: &str = "the stairs lead nowhere";

fn button(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
}

fn field(app: &mut App, index: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == index).then_some(entity))
}

/// Opens the window with the chord, writes the report and sends it.
fn report(
    size: [u32; 2],
    category: usize,
    position: &str,
) -> TestResult<wire::PlayerReportRequest> {
    let mut client = Client::new(size, |_, outbox| {
        outbox.bevy_bug_report_selected();
        Ok(())
    })?;
    client.press_chord("CTRL+Z")?;
    if category != 3 {
        client.option_press("Details", |app| button(app, Kind::Details))?;
        client.option_press("the category", |app| button(app, Kind::Category(category)))?;
    }
    if !position.is_empty() {
        client.option_type("the position", |app| field(app, 0), position)?;
    }
    client.option_type("the description", |app| field(app, 1), BUG)?;
    client.drain();
    client.option_press("Send", |app| button(app, Kind::Send))?;
    let report = client.command("bug report", |command| match command {
        PlayCommand::Feature(command) if command.kind == wire::COMMAND_TYPE_PLAYER_REPORT => {
            Some(wire::decode_player_report_request(&command.payload))
        }
        _ => None,
    })?;
    Ok(report.map_err(|error| format!("{error:?}"))?)
}

#[test]
fn a_typed_bug_report_carries_its_category_and_the_position_of_a_map_bug() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (category, position, expected) in [
                (0, "32369,32241,7", (32369, 32241, 7)),
                (1, "", (0, 0, 0)),
                (3, "", (0, 0, 0)),
            ] {
                let report = report(size, category, position)
                    .map_err(|error| format!("category {category}: {error}"))?;
                assert_eq!(report.kind, wire::KIND_BUG);
                assert_eq!(usize::from(report.category), category);
                assert_eq!((report.map_x, report.map_y, report.map_floor), expected);
                assert_eq!(report.comment, BUG);
            }
        }
        Ok(())
    })
}
