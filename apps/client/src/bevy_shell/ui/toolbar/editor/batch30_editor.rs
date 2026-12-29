//! The style editor of the control bar under F10 and the pointer, on the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch23_answers::toolbar,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    text::FontSize,
    ui::UiGlobalTransform,
};

const SOURCE: &str = include_str!("../../../game_ui/sidebar.otui");
const BRIGHT: Color = Color::srgb_u8(231, 231, 231);

/// The live row: the side of a button and the distance to the next one, in logical pixels.
fn row(app: &mut App) -> Option<[f32; 2]> {
    let [first, second] = ["shell.skills", "battle"].map(|id| toolbar(app, id));
    let place = |entity: Entity| {
        let node = app.world().get::<ComputedNode>(entity)?;
        let at = app.world().get::<UiGlobalTransform>(entity)?;
        let scale = node.inverse_scale_factor;
        Some((node.size().x * scale, at.translation.x * scale))
    };
    let ((side, left), (_, right)) = (place(first?)?, place(second?)?);
    Some([side, right - left])
}

/// Waits until the row of the control bar has this cell and this gap.
fn follows(client: &mut Client, cell: f32, gap: f32) -> TestResult {
    let mut last = None;
    client
        .wait("the row of the control bar", |app| {
            last = row(app);
            last.is_some_and(|[side, pitch]| {
                (side - cell).abs() < 0.5 && (pitch - cell - gap).abs() < 0.5
            })
        })
        .map_err(|error| format!("{error}: {last:?} for {cell} and {gap}").into())
}

/// Waits until a text of the client has this size, this ink and this smoothing.
fn written(client: &mut Client, size: f32, ink: Color, smooth: bool) -> TestResult {
    let mut last = String::new();
    client
        .wait("the style of the texts", |app| {
            let world = app.world_mut();
            let mut texts = world.query_filtered::<(&TextFont, &TextColor), With<Status>>();
            let Ok((font, color)) = texts.single(world) else {
                return false;
            };
            last = format!("{:?} {:?} {color:?}", font.font_size, font.font_smoothing);
            let smoothing = if smooth {
                bevy::text::FontSmoothing::AntiAliased
            } else {
                bevy::text::FontSmoothing::None
            };
            font.font_size == FontSize::Px(size)
                && font.font_smoothing == smoothing
                && color.0 == ink
        })
        .map_err(|error| format!("{error}: {last}").into())
}

fn press(client: &mut Client, caption: &str) -> TestResult {
    client.click(caption, |app| button_captioned(app, caption))
}

/// F10 for the running client.
fn f10(client: &mut Client, opens: bool) -> TestResult {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(KeyCode::F10, Key::F10, state)?;
    }
    client.wait("the editor after F10", |app| {
        button_captioned(app, "Zamknij").is_some() == opens
    })
}

/// The client with the editor that `install` adds when the variable names this file.
fn edited(size: [u32; 2], path: &Path) -> TestResult<Client> {
    let mut client = Client::new(size, |_, _| Ok(()))?;
    let style = source::Typography::default();
    client
        .app
        .insert_resource(style)
        .insert_resource(Editor {
            style,
            path: path.into(),
            original: String::new(),
            root: None,
            draft: None,
            note: "",
            history: Vec::new(),
        })
        .add_systems(PreUpdate, toggle.after(bevy::input::InputSystems))
        .add_systems(Update, refresh);
    Ok(client)
}

fn change_undo_and_save(size: [u32; 2], path: &Path) -> TestResult {
    let mut client = edited(size, path)?;
    let ink = source::TEXT_COLOR;
    f10(&mut client, true)?;
    follows(&mut client, 20., 2.)?;
    written(&mut client, 11., ink, false)?;

    // The row has no room for a larger button beside this gap.
    press(&mut client, "Ikony  +")?;
    client.option_reads("Poza zakresem")?;
    follows(&mut client, 20., 2.)?;
    press(&mut client, "Ikony  -")?;
    follows(&mut client, 19., 2.)?;
    press(&mut client, "Odstęp  +")?;
    follows(&mut client, 19., 3.)?;
    press(&mut client, "Tekst +")?;
    written(&mut client, 12., ink, false)?;
    press(&mut client, "Wygładzanie")?;
    written(&mut client, 12., ink, true)?;
    press(&mut client, "Kontrast")?;
    written(&mut client, 12., BRIGHT, true)?;
    client.option_reads("Ikony  19 px      Odstęp  3 px\nTekst +1   AA +   Kontrast +")?;
    assert_eq!(fs::read_to_string(path)?, SOURCE, "saved without Save");

    // Each Undo takes back the newest change that is left.
    press(&mut client, "Cofnij")?;
    written(&mut client, 12., ink, true)?;
    press(&mut client, "Cofnij")?;
    written(&mut client, 12., ink, false)?;
    press(&mut client, "Cofnij")?;
    written(&mut client, 11., ink, false)?;
    follows(&mut client, 19., 3.)?;
    press(&mut client, "Cofnij")?;
    follows(&mut client, 19., 2.)?;
    press(&mut client, "Cofnij")?;
    follows(&mut client, 20., 2.)?;

    // Save writes the shown values alone: no undone gap and no undone font size.
    press(&mut client, "Ikony  -")?;
    press(&mut client, "Kontrast")?;
    written(&mut client, 11., BRIGHT, false)?;
    press(&mut client, "Zapisz OTUI")?;
    client.option_reads("Zapisano układ w OTUI")?;
    let saved = fs::read_to_string(path)?;
    assert_eq!(parse(&saved), Some(Layout { cell: 19, gap: 2 }));
    let bright = source::Typography {
        bright: true,
        ..source::Typography::default()
    };
    assert!(theme(&saved) == bright);

    // F10 closes without a save: the next F10 starts from the file.
    press(&mut client, "Odstęp  +")?;
    follows(&mut client, 19., 3.)?;
    f10(&mut client, false)?;
    assert_eq!(fs::read_to_string(path)?, saved);
    f10(&mut client, true)?;
    follows(&mut client, 19., 2.)?;
    press(&mut client, "Zamknij")?;
    client.wait("the editor closed", |app| {
        button_captioned(app, "Zamknij").is_none()
    })
}

#[test]
fn the_row_follows_every_change_and_undo_and_only_save_writes_the_file() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let path = std::env::temp_dir().join(format!(
                "oteryn-style-editor-{}-{}.otui",
                std::process::id(),
                size[0]
            ));
            fs::write(&path, SOURCE)?;
            let result = change_undo_and_save(size, &path);
            fs::remove_file(&path)?;
            result?;
        }
        Ok(())
    })
}
