use super::*;

#[test]
fn lane03_hireling_outfit_preview_is_visible_before_saving() -> TestResult {
    use oteryn_client_runtime::appearance::{Catalogue, Context};
    use oteryn_client_ui::hireling_management::wire;

    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_outfit_test_panel(oteryn_client_ui::appearance::Panel {
        catalogue: Some(Catalogue {
            context: Context {
                content_generation: [1; 32],
                cosmetics_digest: [2; 32],
            },
            root_revision: 1,
            selected: None,
            palette: vec![
                [255, 0, 0],
                [0, 0, 255],
                [0, 255, 0],
                [0, 0, 0],
                [255, 255, 255],
            ],
            outfits: vec![],
            mounts: vec![],
        }),
        ..Default::default()
    });
    outbox.bevy_hireling_management_selected();
    press(
        &mut app,
        11,
        Modifiers::one(Modifier::Control).with(Modifier::Shift),
    )?;
    let _ = commands.try_recv()?;
    let mut hireling = [1; 16];
    hireling[6] = 0x70;
    hireling[8] = 0x80;
    outbox.bevy_hireling_management_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        status: oteryn_session::CommandStatus::Accepted,
        server_sequence: 1,
        payload: wire::Reply::State(vec![wire::Entry {
            hireling,
            name: "Alice".into(),
            sex: 2,
            look_type: 1107,
            colors: [1, 2, 3, 4],
            skills: 1,
            outfits: 1,
            position: Some((7, 9, 7)),
        }])
        .encode_wire()
        .ok_or("hireling state")?,
    });
    app.update();
    edit(&mut app, 0, "1")?;
    click(&mut app, Some(0))?;
    app.update();
    let (initial, initial_pixels) = preview(&mut app)?;
    assert_eq!(initial.look_type, 1107);
    edit(&mut app, 1, "2")?;
    let (outfit, outfit_pixels) = preview(&mut app)?;
    assert_eq!(outfit.look_type, 1109);
    assert!(
        initial_pixels != outfit_pixels,
        "outfit edit must redraw the portrait"
    );

    edit(&mut app, 2, "0")?;
    let (coloured, coloured_pixels) = preview(&mut app)?;
    assert_eq!(coloured.look_type, outfit.look_type);
    assert_eq!(coloured.colours.ok_or("preview colours")?[0], [255, 0, 0]);
    assert!(
        outfit_pixels != coloured_pixels,
        "colour edit must redraw the portrait"
    );

    let owner = app.world().non_send::<HostOwner>();
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .hireling_management_panel();
    assert_eq!(panel.identity, Some(hireling));
    assert!(panel.pending.is_none());
    assert_eq!(panel.entries[0].look_type, 1107);
    assert_eq!(panel.entries[0].colors, [1, 2, 3, 4]);
    assert!(commands.try_recv().is_err());
    Ok(())
}

fn edit(app: &mut App, index: usize, value: &str) -> TestResult {
    let world = app.world_mut();
    let (_, mut text) = world
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(world)
        .find(|(field, _)| field.0 == index)
        .ok_or("hireling field")?;
    *text = EditableText::new(value);
    app.update();
    Ok(())
}

fn preview(app: &mut App) -> Result<(HirelingPreview, Vec<u8>), Box<dyn std::error::Error>> {
    let (preview, image) = app
        .world_mut()
        .query::<(&HirelingPreview, &ImageNode)>()
        .iter(app.world())
        .next()
        .map(|(preview, node)| (*preview, node.image.id()))
        .ok_or("selected hireling should have an outfit image before saving")?;
    let pixels = app
        .world()
        .resource::<Assets<Image>>()
        .get(image)
        .and_then(|image| image.data.clone())
        .ok_or("outfit pixels")?;
    Ok((preview, pixels))
}
