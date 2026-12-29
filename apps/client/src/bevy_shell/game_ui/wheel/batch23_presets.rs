//! A named wheel build by the pointer: saved, found again by the next client and applied.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::live_client_tests::batch23_answers::{text_where, toolbar},
    },
    native_login::settings_path,
};
use bevy::text::EditableText;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use std::path::Path;

/// The slot without a predecessor, "Perk 15".
const ROOT: usize = 14;

/// A client in the game whose player opened the Wheel of Destiny with the pointer.
fn opened(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, outbox| {
        owner.settings.preferences.toolbar_order = Some(vec!["wheel".into()]);
        let mut closed = model();
        closed.open = false;
        publish(outbox, closed);
        Ok(())
    })?;
    client.click("the Wheel button", |app| toolbar(app, "wheel"))?;
    client.wait("the open Wheel", |app| {
        panel(app).is_ok_and(|panel| panel.open && panel.presets_open)
    })?;
    // The allocation the server confirms, over the presets the client read from its file.
    let read = client.link()?.wheel_panel();
    let mut confirmed = model();
    confirmed.presets_open = true;
    confirmed.preset_book = read.preset_book;
    publish(&client.outbox, confirmed);
    client.wait("the empty first perk", |app| perk(app, 0))?;
    client.drain();
    Ok(client)
}

/// The first perk shows this many points.
fn perk(app: &mut App, points: u16) -> bool {
    text_where(app, |text| text == format!("Perk 15\n{points} / 50")).is_some()
}

/// Answers the preview of the changed points, as `gameplay_transport/wheel_presentation.rs` of
/// dispatch-progression does: it repeats the request next to the unchanged perks.
fn preview(client: &mut Client, points: u16) -> TestResult {
    let query = client.command("the preview of the points", |command| match command {
        PlayCommand::Feature(command) if command.kind == 6119 => Some(command),
        _ => None,
    })?;
    let request = wire::Request::decode(&query.payload).ok_or("the preview request")?;
    assert_eq!(request.points[ROOT], points);
    let mut shown = client.link()?.wheel_panel();
    let mut reply = shown.diagram.reply.clone().ok_or("the perks")?;
    reply.request = request;
    diagram::apply(
        &mut shown,
        &query,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: reply.encode().ok_or("the preview reply")?,
        },
    );
    assert!(shown.diagram.pending.is_none() && shown.diagram.reply.is_some());
    client.outbox.bevy_wheel_state(shown);
    client.wait("the previewed points", |app| {
        panel(app).is_ok_and(|panel| panel.diagram.pending.is_none()) && perk(app, points)
    })
}

/// Clicks "Save named build".
fn save_named(client: &mut Client) -> TestResult {
    client.click_scrolled("Save named build", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &presets::Action)>()
            .iter(world)
            .find_map(|(entity, action)| (action.index == 0).then_some(entity))
    })
}

fn name_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &presets::Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == 0).then_some(entity))
}

/// Two points previewed, refused without a name and then saved as "boss".
fn save_build(client: &mut Client, presets: &Path) -> TestResult {
    for points in 1..=2 {
        client.click_scrolled("the first perk", |app| control(app, Kind::Node(ROOT)).ok())?;
        preview(client, points)?;
    }

    save_named(client)?;
    client.wait("the refusal of an empty name", |app| {
        text_where(app, |text| text == "Use a preset name of 1 to 64 bytes").is_some()
    })?;
    assert!(!presets.exists(), "a build without a name was written");

    client.click_scrolled("the preset name", name_field)?;
    client.wait("the focus of the preset name", |app| {
        let field = name_field(app);
        field.is_some() && app.world().resource::<InputFocus>().get() == field
    })?;
    client.type_text(&[
        (KeyCode::KeyB, "b"),
        (KeyCode::KeyO, "o"),
        (KeyCode::KeyS, "s"),
        (KeyCode::KeyS, "s"),
    ])?;
    client.wait("the typed name", |app| {
        name_field(app)
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|text| text.value() == "boss")
    })?;
    save_named(client)?;
    client.wait("the saved build in the list", |app| {
        control(app, Kind::Preset("boss".into())).is_ok()
    })?;
    assert!(presets.exists(), "the build was not written");
    Ok(())
}

/// The build "boss" picked from the list, previewed and sent to the server.
fn apply_build(client: &mut Client) -> TestResult {
    client.click_scrolled("the build boss", |app| {
        control(app, Kind::Preset("boss".into())).ok()
    })?;
    preview(client, 2)?;
    assert!(text_where(&mut client.app, |text| text == "Selected: boss").is_some());
    client.click_scrolled("Save", |app| control(app, Kind::Save).ok())?;
    let saved = client.command("the allocation", |command| match command {
        PlayCommand::Wheel(command) => Some(command),
        _ => None,
    })?;
    let saved =
        wheel::decode_wheel_request(&saved.payload).map_err(|error| format!("{error:?}"))?;
    let mut points = [0; 36];
    points[ROOT] = 2;
    assert_eq!(
        (saved.action, saved.expected_revision, saved.points),
        (1, 2, points)
    );
    Ok(())
}

/// The failure with what the Wheel and the preset file held at that moment.
fn told(who: &str, error: &dyn std::error::Error, client: &Client, presets: &Path) -> String {
    let wheel = client.link().map(|link| {
        let panel = link.wheel_panel();
        format!(
            "open {}, ready {}, pending {:?}, preview pending {}, points {:?}, book {:?}, \
             fields {:?}, feedback {:?} {:?} {:?}",
            panel.open,
            panel.ready(),
            panel.pending,
            panel.diagram.pending.is_some(),
            panel.points,
            panel.preset_book,
            panel.preset_fields,
            panel.feedback,
            panel.diagram.feedback,
            panel.preset_feedback,
        )
    });
    let file = std::fs::read_to_string(presets);
    format!("{who}: {error}; the Wheel: {wheel:?}; the preset file: {file:?}")
}

/// Holds the folder of the settings in the process that runs the scenario: the presets belong to
/// the user's configuration folder, which only the environment of a process can move.
const CHILD: &str = "OTERYN_TEST_WHEEL_PRESETS";
const NAME: &str = "bevy_shell::game_ui::wheel::tests::batch23_presets::a_named_build_is_applied_by_the_next_client";

#[test]
fn a_named_build_is_applied_by_the_next_client() -> TestResult {
    let Some(folder) = std::env::var_os(CHILD) else {
        let folder = tempfile::tempdir()?;
        let mut child = std::process::Command::new(std::env::current_exe()?);
        for name in [CHILD, "XDG_CONFIG_HOME", "HOME", "LOCALAPPDATA"] {
            child.env(name, folder.path());
        }
        let output = child.args(["--exact", NAME, "--nocapture"]).output()?;
        let text = String::from_utf8_lossy(&output.stdout);
        if output.status.success() && text.contains("1 passed") {
            return Ok(());
        }
        // The harness prints an error escaped on one line, which a log may cut: the child's own
        // lines go out as they are, and its error or panic comes first in the error too.
        let errors = String::from_utf8_lossy(&output.stderr);
        for line in errors.lines().chain(text.lines()) {
            eprintln!("child: {line}");
        }
        let ended = output.status;
        return Err(format!("the child ended with {ended}: {errors}{text}").into());
    };
    scenario(move || {
        let presets = settings_path()?.with_file_name("wheel-presets.json");
        if !presets.starts_with(Path::new(&folder)) {
            return Err(format!("{presets:?} is outside of {folder:?}").into());
        }
        std::fs::create_dir_all(presets.parent().ok_or("the settings folder")?)?;
        for size in SIZES {
            if presets.exists() {
                std::fs::remove_file(&presets)?;
            }
            let mut client = opened(size).map_err(|error| format!("the first client: {error}"))?;
            save_build(&mut client, &presets)
                .map_err(|error| told("the first client", &*error, &client, &presets))?;
            drop(client);

            let mut client = opened(size).map_err(|error| format!("the next client: {error}"))?;
            apply_build(&mut client)
                .map_err(|error| told("the next client", &*error, &client, &presets))?;
        }
        Ok(())
    })
}
