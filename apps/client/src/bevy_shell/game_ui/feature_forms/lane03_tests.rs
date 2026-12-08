use super::*;

#[test]
fn lane03_hireling_outfit_preview_is_visible_before_saving() -> TestResult {
    use oteryn_client_ui::hireling_management::wire;
    let (mut app, mut commands, outbox) = fixture()?;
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
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == 0 {
            *text = EditableText::new("1");
        }
    }
    click(&mut app, Some(0))?;
    app.update();
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .hireling_management_panel();
    assert_eq!(panel.identity, Some(hireling));
    assert!(panel.pending.is_none());
    let image = app
        .world_mut()
        .query::<(&Name, &ImageNode)>()
        .iter(app.world())
        .find_map(|(name, node)| {
            (name.as_str() == "hireling.outfit-preview").then_some(node.image.clone())
        });
    assert!(
        image.is_some(),
        "selected hireling should have an outfit image before saving"
    );
    assert!(
        app.world()
            .resource::<Assets<Image>>()
            .get(image.ok_or("image")?.id())
            .is_some()
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
