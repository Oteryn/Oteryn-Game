//! The boss tracker's cooldown runs down to ready on its own, in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, scenario},
    combat_input::PlayCommand,
};
use oteryn_client_runtime::boss_encounter::{BossCooldownEntry, encode_cooldown_list};
use oteryn_client_ui::boss_encounter::Intent;
use oteryn_session::{CommandStatus, GatedCommandResult};

const NOW: u64 = 1_700_000_000_000;
/// Long enough to be seen running, short enough to end inside one wait of the client.
const COOLDOWN: u64 = 2_500;

/// What the tracker shows behind the boss's name.
fn cooldown(app: &mut App) -> String {
    report(app)
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix("Faceless Bane: ").map(str::to_owned))
        .unwrap_or_default()
}

fn refresh_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Refresh)>()
        .iter(world)
        .find_map(|(entity, refresh)| {
            (refresh.tool == Tool::Bosses && refresh.boss == Some(Intent::Refresh))
                .then_some(entity)
        })
}

/// The part of the docked tracker that scrolls on its own; its buttons lie under the list.
fn tracker_page(app: &mut App) -> Option<Entity> {
    let mut current = refresh_button(app)?;
    let world = app.world();
    while world.get::<bevy::ui_widgets::ScrollArea>(current).is_none() {
        current = world.get::<ChildOf>(current)?.parent();
    }
    Some(current)
}

/// The first page of the cooldown list, `query_taints("")`: field 2 is on and no key is set.
fn expect_query(client: &mut Client) -> TestResult {
    let payload = client.command("boss cooldowns", |command| match command {
        PlayCommand::Feature(command) if command.kind == 133 => Some(command.payload),
        _ => None,
    })?;
    assert_eq!(payload, [16, 1]);
    Ok(())
}

fn answer(client: &Client, id: u64, status: CommandStatus, payload: Vec<u8>) {
    client.outbox.bevy_bosstiary_result(&GatedCommandResult {
        command_id: id,
        server_sequence: id,
        status,
        payload,
    });
}

/// The sidebar of the smaller window is lower than the tracker, so this runs in the larger one.
#[test]
fn a_boss_cooldown_runs_down_to_ready_and_a_refused_refresh_keeps_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            outbox.bevy_analyser_initialize();
            outbox.bevy_bosstiary_initialize();
            open(owner, Tool::Bosses);
            Ok(())
        })?;
        expect_query(&mut client)?;
        // `gameplay_transport::boss_encounter` of the server sends its clock with the list.
        let list = encode_cooldown_list(
            NOW,
            &[BossCooldownEntry {
                boss_key: "oteryn:boss.faceless_bane".into(),
                available_at_unix_ms: NOW + COOLDOWN,
            }],
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        answer(&client, 1, CommandStatus::Accepted, list);

        client.wait("the running cooldown", |app| !cooldown(app).is_empty())?;
        let first = cooldown(&mut client.app);
        assert!(!first.starts_with("Ready"), "ready at once: {first}");
        client.wait("a shorter cooldown", |app| {
            let now = cooldown(app);
            now != first && !now.starts_with("Ready")
        })?;
        client.wait("the end of the cooldown", |app| {
            cooldown(app).starts_with("Ready")
        })?;

        // The sidebar's wheel brings the tracker up, the wheel over the tracker its button.
        client.scroll_sidebar_to("the boss tracker", tracker_page)?;
        client.click_scrolled("Refresh cooldowns", refresh_button)?;
        expect_query(&mut client)?;
        answer(&client, 2, CommandStatus::Rejected, Vec::new());
        client.wait("the refusal", |app| {
            report(app).is_ok_and(|text| text.contains("The server refused the boss status query"))
        })?;
        assert!(cooldown(&mut client.app).starts_with("Ready"));
        Ok(())
    })
}
