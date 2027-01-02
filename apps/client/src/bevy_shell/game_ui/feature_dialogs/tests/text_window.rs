use super::super::*;
use oteryn_client_runtime::server_modal::{
    Dialog,
    input::{DialogInput, InputKind, InputValue},
};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn render(input: Option<DialogInput>, message: &str) -> Result<World, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.update();
    let skin = app.world_mut().remove_resource::<Skins>().ok_or("skins")?;
    let mut world = World::new();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let mut commands = Commands::new(&mut queue, &world);
    let overlay = commands.spawn_empty().id();
    build::panel(
        &mut commands,
        &skin,
        overlay,
        Key {
            generation: 1,
            revision: 1,
        },
        &oteryn_client_ui::server_modal::Panel {
            active: Some(Dialog {
                id: 7,
                title: "Text".into(),
                message: message.into(),
                choices: vec![],
                buttons: vec![(1, "Ok".into())],
                default_button: None,
                cancel_button: None,
                image: None,
            }),
            active_input: input,
            ..default()
        },
        &mut Assets::default(),
    );
    queue.apply(&mut world);
    Ok(world)
}

#[test]
fn text_window_read_only() -> TestResult {
    // Metadata is supplied in the server message; the client must preserve it verbatim.
    for message in [
        "You read the following, written by Ada on 2026-11-15:\nA sign.",
        "It is empty.",
    ] {
        let mut world = render(None, message)?;
        assert!(
            world
                .query::<&Text>()
                .iter(&world)
                .any(|text| text.0 == message)
        );
        assert_eq!(world.query::<&EditableText>().iter(&world).count(), 0);
        assert_eq!(
            world
                .query::<&Action>()
                .iter(&world)
                .filter(|a| matches!(a.kind, ActionKind::Button(_)))
                .count(),
            1
        );
        assert!(
            !world
                .query::<&Text>()
                .iter(&world)
                .any(|text| text.0 == "Save")
        );
    }
    Ok(())
}

#[test]
fn text_window_writable_unchanged() -> TestResult {
    let mut world = render(
        Some(DialogInput {
            kind: InputKind::Edit,
            minimum: 0,
            maximum: 120,
            initial: Some(InputValue::Text("First\nSecond".into())),
        }),
        "You can enter new text.",
    )?;
    let editor = world.query::<&EditableText>().single(&world)?;
    assert_eq!(editor.value().to_string(), "First\nSecond");
    assert!(editor.allow_newlines);
    assert_eq!(editor.max_characters, Some(120));
    assert_eq!(editor.visible_lines, Some(20.));
    Ok(())
}

#[test]
fn the_row_of_the_answer_is_there_before_the_answer() -> TestResult {
    let mut world = render(None, "A sign.")?;
    let rows: Vec<Val> = world
        .query::<(&Text, &Node)>()
        .iter(&world)
        .filter(|(text, _)| text.0.is_empty())
        .map(|(_, node)| node.min_height)
        .collect();
    assert_eq!(rows, [px(14.)]);
    Ok(())
}
