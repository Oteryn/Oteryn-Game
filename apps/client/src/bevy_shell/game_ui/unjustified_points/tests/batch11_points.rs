//! The remaining kills and the skull timer, opened with the pointer in the whole client.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        ui::toolbar::grid::ControlButton,
    },
    combat_input::PlayCommand,
};
use oteryn_client_runtime::raw_feature::FeatureCommand;

pub(super) fn toolbar_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ControlButton)>()
        .iter(world)
        .find_map(|(entity, button)| {
            matches!(button, ControlButton::Grid(control)
                if control.id() == "shell.unjustified_points")
            .then_some(entity)
        })
}

/// The window's question for the PvP status. The client asks for the party icons with the same
/// command, without a payload, and has one question open at a time; the server answers those.
fn status_query(client: &mut Client) -> TestResult<FeatureCommand> {
    // The icons are asked for once a second and the status every two.
    for _ in 0..8 {
        let query = client.command("PvP status", |command| match command {
            PlayCommand::Feature(command) if command.kind == 155 => Some(command),
            _ => None,
        })?;
        if !query.payload.is_empty() {
            assert_eq!(query.payload, [8, 1]);
            return Ok(query);
        }
        client.outbox.bevy_pvp_result(
            &query,
            &GatedCommandResult {
                command_id: 1,
                status: oteryn_session::CommandStatus::Accepted,
                server_sequence: 1,
                payload: Vec::new(),
            },
        );
    }
    let panel = client.link()?.party_skull_panel();
    Err(format!("only questions for the icons; {panel:?}").into())
}

/// The two lines, the skull pictures on show and the filled part of each bar.
fn small_view(app: &mut App) -> (Vec<String>, usize, Vec<Val>) {
    let world = app.world_mut();
    let lines = world
        .query_filtered::<&Text, With<summary::Line>>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect();
    let skulls = world
        .query_filtered::<&Node, With<summary::Skull>>()
        .iter(world)
        .filter(|node| node.display == Display::Flex)
        .count();
    let mut bars: Vec<_> = world
        .query::<(&summary::Fill, &Node)>()
        .iter(world)
        .map(|(fill, node)| (fill.0, node.width))
        .collect();
    bars.sort_by_key(|(period, _)| *period);
    let bars = bars.into_iter().map(|(_, width)| width).collect();
    (lines, skulls, bars)
}

/// The tooltip under the pointer.
fn tooltip(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query_filtered::<&Text, With<summary::Tooltip>>()
        .iter(world)
        .next()
        .map(|text| text.0.clone())
}

/// `unjustifiedpoints.lua`: without a click the window tells the open situations, the skull and
/// its days, and fills three bars that name the kills left.
#[test]
fn the_window_tells_open_fights_skull_days_and_kills_without_details() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_pvp_initialize();
                Ok(())
            })?;
            client.click("Unjustified Points", toolbar_button)?;
            let query = status_query(&mut client)?;
            client.wait("the empty view", |app| {
                small_view(app)
                    == (
                        ["Open: 0", "0 days"].map(String::from).to_vec(),
                        3,
                        vec![percent(0.); 3],
                    )
            })?;
            let status = PvpStatus {
                points_milli: [3_000, 5_000, 15_000],
                red_limits_milli: [3_000, 5_000, 10_000],
                black_limits_milli: [6_000, 10_000, 20_000],
                skull: 4,
                remaining_ms: 25 * 3_600_000,
                situations: vec![oteryn_client_runtime::party_skull::PvpSituation {
                    incoming: true,
                    situation_id: None,
                    attacker_placement: None,
                    remaining_ms: 9000,
                }],
            };
            client.outbox.bevy_pvp_result(
                &query,
                &GatedCommandResult {
                    command_id: 1,
                    status: oteryn_session::CommandStatus::Accepted,
                    server_sequence: 1,
                    payload: status.encode().map_err(|error| format!("{error:?}"))?,
                },
            );
            client.wait("the server's numbers", |app| {
                small_view(app)
                    == (
                        ["Open: 1", "2 days"].map(String::from).to_vec(),
                        4,
                        vec![percent(50.), percent(50.), percent(75.)],
                    )
            })?;
            for (tip, says) in [
                (summary::Tip::Open, "Open PvP Situations"),
                (summary::Tip::Skull, "Remaining skull time"),
                (
                    summary::Tip::Period(0),
                    "Unjustified points gained during the last 24 hours.\n3 kills left.",
                ),
                (summary::Tip::Days, "Remaining skull time"),
                (
                    summary::Tip::Period(2),
                    "Unjustified points gained during the last 30 days.\n5 kills left.",
                ),
            ] {
                let (_, place) = client.shown("the element", |app| {
                    let world = app.world_mut();
                    world
                        .query::<(Entity, &summary::Tip)>()
                        .iter(world)
                        .find_map(|(entity, found)| (*found == tip).then_some(entity))
                })?;
                client.point_at(place.center())?;
                client.wait(says, |app| tooltip(app).as_deref() == Some(says))?;
            }
        }
        Ok(())
    })
}
