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

/// The texts of the window's details that the player sees.
fn details(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let Ok(children) = world
        .query_filtered::<&Children, With<Details>>()
        .single(world)
    else {
        return Vec::new();
    };
    children
        .iter()
        .filter(|line| {
            world
                .get::<ComputedNode>(*line)
                .is_some_and(|node| node.size().cmpgt(Vec2::ZERO).all())
        })
        .filter_map(|line| world.get::<Text>(line))
        .map(|text| text.0.clone())
        .collect()
}

/// The seconds that the red skull still lasts.
fn red_seconds(app: &mut App) -> Option<u64> {
    details(app).iter().find_map(|line| {
        line.strip_prefix("Red skull: ")?
            .strip_suffix("s remaining")?
            .parse()
            .ok()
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

/// OTClient's `game_unjustifiedpoints` shows the kills left of each period and the skull time.
#[test]
fn the_server_reply_sets_the_remaining_kills_and_the_skull_timer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_pvp_initialize();
                Ok(())
            })?;
            client.click("Unjustified Points", toolbar_button)?;
            let query = status_query(&mut client)?;
            let status = PvpStatus {
                points_milli: [1_000, 3_000, 9_000],
                red_limits_milli: [3_000, 5_000, 10_000],
                black_limits_milli: [6_000, 10_000, 20_000],
                skull: 4,
                remaining_ms: 3_600_000,
                situations: Vec::new(),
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
            client.click("Details", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<Toggle>>()
                    .iter(world)
                    .next()
            })?;
            if let Err(error) =
                client.wait("the red skull's time", |app| red_seconds(app).is_some())
            {
                let shown = details(&mut client.app);
                let panel = client.link()?.party_skull_panel();
                return Err(format!("{error}; details {shown:?}, {panel:?}").into());
            }
            let left: Vec<String> = details(&mut client.app)
                .into_iter()
                .filter(|line| line.contains(" points left "))
                .collect();
            assert_eq!(
                left,
                [
                    "Daily Red: 2.000 points left / 3.000",
                    "Daily Black: 5.000 points left / 6.000",
                    "Weekly Red: 2.000 points left / 5.000",
                    "Weekly Black: 7.000 points left / 10.000",
                    "Monthly Red: 1.000 points left / 10.000",
                    "Monthly Black: 11.000 points left / 20.000",
                ]
            );
            let first = red_seconds(&mut client.app).ok_or("no skull time")?;
            // An hour, less the time that the test itself has taken.
            assert!((3_540..=3_600).contains(&first), "{first}");
            client.wait("the time running down", |app| {
                red_seconds(app).is_some_and(|now| now < first)
            })?;
        }
        Ok(())
    })
}
