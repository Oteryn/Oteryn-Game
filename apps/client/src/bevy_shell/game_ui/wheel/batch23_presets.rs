//! A preset by the pointer: made, saved, found again by the next client, renamed, copied, deleted
//! and applied.
use super::{
    batch16_clicks::{slice_point, step as press_step},
    *,
};
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
        },
        game_ui::live_client_tests::batch23_answers::{text_where, toolbar},
    },
    native_login::settings_path,
};
use bevy::{
    input::keyboard::Key,
    text::{EditableText, TextEdit},
    ui::InteractionDisabled,
};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use parts::Cell;
use std::path::Path;
use std::time::{Duration, Instant};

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
    client.wait("the empty wheel", |app| left(app, 0))?;
    client.drain();
    Ok(client)
}

/// The line of the points that are left when this many are drawn.
fn left(app: &mut App, points: u16) -> bool {
    text_where(app, |text| text == format!("{} / 100", 100 - points)).is_some()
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
        panel(app).is_ok_and(|panel| panel.diagram.pending.is_none()) && left(app, points)
    })
}

fn button_of(app: &mut App, kind: Kind) -> Option<Entity> {
    control(app, kind).ok()
}
fn reads(client: &mut Client, wanted: &str) -> TestResult {
    client.wait(wanted, |app| {
        text_where(app, |text| text == wanted).is_some()
    })
}
/// Clicks a button of the preset list.
fn list_button(client: &mut Client, action: &presets::Action) -> TestResult {
    client.click(&format!("{action:?}"), |app| {
        button_of(app, Kind::Preset(action.clone()))
    })
}
fn pick_row(client: &mut Client, index: usize) -> TestResult {
    client.click("the row of the preset", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Cell)>()
            .iter(world)
            .find_map(|(entity, cell)| (cell.index() == Some(index)).then_some(entity))
    })
}
fn type_name(client: &mut Client, name: &str) -> TestResult {
    client.option_type("the preset name", |app| named(app, "Preset name"), name)
}

/// A name of one letter is refused; "boss" is made and then takes two drawn points.
fn save_build(client: &mut Client, presets: &Path) -> TestResult {
    client.click("Manage Presets", |app| {
        button_of(app, Kind::Information(false))
    })?;
    list_button(client, &presets::Action::New)?;
    type_name(client, "b")?;
    reads(
        client,
        "Preset names must be unique and have at least two letters.",
    )?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
    let accept = button_of(&mut client.app, Kind::Preset(presets::Action::Accept));
    let accept = accept.ok_or("Enter closed the dialog with a refused name")?;
    assert!(
        client
            .app
            .world()
            .get::<InteractionDisabled>(accept)
            .is_some()
    );
    assert!(!presets.exists(), "a preset without a name was written");

    type_name(client, "boss")?;
    client.click("Ok", |app| {
        button_of(app, Kind::Preset(presets::Action::Accept))
    })?;
    reads(client, "Current Preset: boss")?;
    reads(client, "boss")?;
    assert!(presets.exists(), "the preset was not written");

    let point = slice_point(client, ROOT)?;
    client.player_click_at(point)?;
    for points in 1..=2 {
        press_step(client, WheelChange::Add(1))?;
        preview(client, points)?;
    }
    list_button(client, &presets::Action::Save)?;
    client.wait("the points of the preset", |app| {
        panel(app).is_ok_and(|panel| perks::presets_of(&panel) == [("boss".to_owned(), 2)])
    })
}

/// The preset "boss" picked from the list and renamed, its copy deleted, and its points sent to
/// the server.
fn apply_build(client: &mut Client) -> TestResult {
    client.click("Manage Presets", |app| {
        button_of(app, Kind::Information(false))
    })?;
    pick_row(client, 0)?;
    preview(client, 2)?;
    reads(client, "Current Preset: boss")?;

    // Enter accepts the dialog.
    list_button(client, &presets::Action::Rename)?;
    type_name(client, "raid")?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
    reads(client, "Current Preset: raid")?;
    client.wait("the written name", |app| {
        panel(app).is_ok_and(|panel| panel.preset_book.0.contains_key("raid"))
    })?;

    // A new preset copies the current one; it is deleted only after Yes.
    list_button(client, &presets::Action::New)?;
    type_name(client, "other")?;
    client.click("Ok", |app| {
        button_of(app, Kind::Preset(presets::Action::Accept))
    })?;
    reads(client, "Current Preset: other")?;
    for (answer, current) in [
        ("No", "Current Preset: other"),
        ("Yes", "Current Preset: none"),
    ] {
        list_button(client, &presets::Action::Delete)?;
        reads(client, "Do you really want to delete the preset 'other'?")?;
        client.click(answer, |app| button_captioned(app, answer))?;
        client.wait("the end of the question", |app| {
            button_captioned(app, answer).is_none()
        })?;
        reads(client, current)?;
    }
    client.wait("the renamed preset alone", |app| {
        panel(app).is_ok_and(|panel| perks::presets_of(&panel) == [("raid".to_owned(), 2)])
    })?;
    pick_row(client, 0)?;
    reads(client, "Current Preset: raid")?;

    client.click("Apply", |app| button_of(app, Kind::Apply))?;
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

/// The preset "first" is accepted and its dialog takes the name "second" before the file is
/// written: the dialog stays with the newer name, which makes a preset of its own.
fn type_on(client: &mut Client) -> TestResult {
    let accept = |app: &mut App| {
        button_of(app, Kind::Preset(presets::Action::Accept))
            .filter(|button| app.world().get::<InteractionDisabled>(*button).is_none())
    };
    client.click("Manage Presets", |app| {
        button_of(app, Kind::Information(false))
    })?;
    list_button(client, &presets::Action::New)?;
    type_name(client, "first")?;
    client.wait("the name that can be accepted", |app| accept(app).is_some())?;
    let button = accept(&mut client.app).ok_or("Ok")?;
    let field = named(&mut client.app, "Preset name").ok_or("the name")?;
    let world = client.app.world_mut();
    world.trigger(Activate { entity: button });
    world.trigger(ValueChange::<String> {
        source: field,
        value: "second".into(),
        is_final: true,
    });
    reads(client, "Current Preset: first")?;
    client.wait("the open dialog", |app| accept(app).is_some())?;
    client.click("Ok", accept)?;
    reads(client, "Current Preset: second")?;
    client.wait("the closed dialog", |app| {
        named(app, "Preset name").is_none()
    })
}

/// Letters that come in the frame of Enter belong to the accepted name, and letters that come in
/// the frame in which the dialog would close keep it open.
fn type_late(client: &mut Client) -> TestResult {
    let insert = |client: &mut Client, text: &str| -> TestResult {
        let field = named(&mut client.app, "Preset name").ok_or("the name")?;
        client
            .app
            .world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("the field")?
            .queue_edit(TextEdit::Insert(text.into()));
        Ok(())
    };
    let accept = |app: &mut App| {
        button_of(app, Kind::Preset(presets::Action::Accept))
            .filter(|button| app.world().get::<InteractionDisabled>(*button).is_none())
    };
    list_button(client, &presets::Action::New)?;
    type_name(client, "third")?;
    client.wait("the name that can be accepted", |app| accept(app).is_some())?;
    insert(client, "2")?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
    reads(client, "Current Preset: third2")?;
    client.wait("the closed dialog", |app| {
        named(app, "Preset name").is_none()
    })?;

    list_button(client, &presets::Action::New)?;
    type_name(client, "fourth")?;
    client.wait("the name that can be accepted", |app| accept(app).is_some())?;
    let button = accept(&mut client.app).ok_or("Ok")?;
    client.app.world_mut().trigger(Activate { entity: button });
    let end = Instant::now() + Duration::from_secs(60);
    while client.link()?.wheel_presets_saving() {
        if Instant::now() > end {
            return Err("the preset was not written".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    insert(client, "2")?;
    client.wait("the open dialog with the longer name", |app| {
        named(app, "Preset name")
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|field| field.value() == "fourth2")
            && accept(app).is_some()
    })?;
    reads(client, "Current Preset: fourth")?;
    client.click("Ok", accept)?;
    reads(client, "Current Preset: fourth2")?;
    client.wait("the closed dialog", |app| {
        named(app, "Preset name").is_none()
    })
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
            drop(client);

            let mut client = opened(size).map_err(|error| format!("the last client: {error}"))?;
            type_on(&mut client)
                .and_then(|()| type_late(&mut client))
                .map_err(|error| told("the last client", &*error, &client, &presets))?;
        }
        Ok(())
    })
}
