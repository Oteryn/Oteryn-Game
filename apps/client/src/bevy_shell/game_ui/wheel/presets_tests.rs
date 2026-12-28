use super::*;
#[test]
fn wheel_preset_management_is_reachable() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(model())?;
    let labels: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    for caption in [
        "Save named build",
        "Rename selected",
        "Delete selected",
        "Export code",
        "Export URL",
        "Import code / URL",
    ] {
        assert!(
            labels.iter().any(|text| text == caption),
            "missing {caption}"
        );
    }
    Ok(())
}
fn preset_action(app: &mut App, index: usize) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &presets::Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.index == index).then_some(e))
        .ok_or("preset action absent")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn preset_field(app: &mut App, index: usize, value: &str) {
    let world = app.world_mut();
    let mut query = world.query::<(&presets::Field, &mut bevy::text::EditableText)>();
    for (field, mut text) in query.iter_mut(world) {
        if field.0 == index {
            text.editor_mut().set_text(value);
        }
    }
}
#[test]
fn wheel_preset_export_import_proposes_points_and_preserves_gems() -> TestResult {
    let mut p = model();
    p.points[14] = 7;
    let code = p.build_code();
    let (mut app, mut commands, outbox) = fixture(p)?;
    preset_action(&mut app, 3)?;
    assert_eq!(panel(&app)?.preset_fields[1], code);
    preset_action(&mut app, 4)?;
    let url = code.replacen("OW1:", "oteryn://wheel/v1/", 1);
    assert_eq!(panel(&app)?.preset_fields[1], url);
    publish(&outbox, model());
    app.update();
    let vessels = panel(&app)?.vessels;
    preset_field(&mut app, 1, &url);
    preset_action(&mut app, 5)?;
    assert_eq!(panel(&app)?.points[14], 7);
    assert_eq!(panel(&app)?.vessels, vessels);
    while let Ok(command) = commands.try_recv() {
        assert!(
            matches!(command, PlayCommand::Feature(_)),
            "import must only query a preview"
        );
    }
    let mut refreshed = panel(&app)?;
    refreshed.diagram.pending = None;
    publish(&outbox, refreshed);
    app.update();
    preset_field(&mut app, 1, "OW1:1,2");
    preset_action(&mut app, 5)?;
    assert_eq!(panel(&app)?.points[14], 7);
    assert_eq!(panel(&app)?.preset_feedback, "Build needs 36 slots");
    Ok(())
}
#[test]
fn wheel_preset_edits_survive_preview_and_stale_actions_are_fenced() -> TestResult {
    let (mut app, _commands, outbox) = fixture(model())?;
    preset_field(&mut app, 0, "New hunting build");
    let mut refreshed = model();
    refreshed.diagram.feedback = "Preview refreshed".into();
    publish(&outbox, refreshed);
    app.update();
    assert!(
        app.world_mut()
            .query::<(&presets::Field, &bevy::text::EditableText)>()
            .iter(app.world())
            .any(|(field, text)| field.0 == 0 && text.value() == "New hunting build")
    );
    let expected = panel(&app)?;
    let mut changed = expected.clone();
    changed.points[14] = 10;
    publish(&outbox, changed);
    let changed = panel(&app)?;
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(!link.wheel_preset_bound(&expected, 3, [String::new(), String::new()]));
    assert_eq!(link.wheel_panel(), changed);
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    preset_action(&mut app, 3)?;
    assert!(panel(&app)?.preset_fields[1].is_empty());
    Ok(())
}

#[test]
fn tibia_wheel_code_round_trips_through_preset_controls() -> TestResult {
    let mut p = model();
    p.points[14] = 7;
    let (mut app, _commands, outbox) = fixture(p)?;
    activate_caption(&mut app, "Export Tibia code")?;
    let code = panel(&app)?.preset_fields[1].clone();
    assert_eq!(
        code,
        "K0ZAAHAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAD/////"
    );
    publish(&outbox, model());
    app.update();
    preset_field(&mut app, 1, &code);
    preset_action(&mut app, 5)?;
    assert_eq!(panel(&app)?.points[14], 7);
    Ok(())
}

#[test]
fn review_import_validates_source_budget_before_adapting_points() -> TestResult {
    let mut initial = model();
    initial.diagram.reply.as_mut().ok_or("metadata")?.available = 5;
    initial.points[14] = 1;
    let (mut app, _commands, _outbox) = fixture(initial)?;
    // The header declares six points but the first slice spends seven.
    preset_field(&mut app, 1, "K0BgAH");
    preset_action(&mut app, 5)?;
    assert_eq!(panel(&app)?.points[14], 1);
    assert_eq!(panel(&app)?.preset_feedback, "Invalid Wheel point budget");
    // A full 255-point slice exceeds its capacity even when the local budget is five.
    preset_field(&mut app, 1, "K0/wD/");
    preset_action(&mut app, 5)?;
    assert_eq!(panel(&app)?.points[14], 1);
    assert_eq!(panel(&app)?.preset_feedback, "Slot points exceed capacity");
    // A valid seven-point build still adapts to the local five-point budget.
    preset_field(&mut app, 1, "K0BwAH");
    preset_action(&mut app, 5)?;
    assert_eq!(panel(&app)?.points[14], 5);
    Ok(())
}

#[test]
fn official_version_one_planner_allocations_import_through_preset_controls() -> TestResult {
    let mut p = model();
    let reply = p.diagram.reply.as_mut().ok_or("diagram")?;
    reply.available = 4000;
    reply.vocation = "Monk".into();
    let (mut app, mut commands, outbox) = fixture(p)?;
    preset_field(&mut app, 1, "M1OzEtJWXaiWkp3t4pQMLIyDsFQkJEToBl_-MAAA");
    preset_action(&mut app, 5)?;
    assert_eq!(
        panel(&app)?.points,
        oteryn_client_ui::wheel_allocation::SLOT_CAPACITIES
    );
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected imported allocation preview".into());
    };
    let mut refreshed = panel(&app)?;
    let mut reply = refreshed.diagram.reply.clone().ok_or("preview metadata")?;
    reply.request = wire::Request::decode(&command.payload).ok_or("preview request")?;
    assert_eq!(reply.request.points, refreshed.points);
    oteryn_client_ui::wheel_allocation::diagram::apply(
        &mut refreshed,
        &command,
        &oteryn_client_runtime::raw_feature::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
            payload: reply.encode().ok_or("preview response")?,
        },
    );
    publish(&outbox, refreshed);
    app.update();
    preset_field(&mut app, 1, "M1Y2CAAm8waQQnUkACJ6aBmOr_QUBRJuY_KgAA");
    preset_action(&mut app, 5)?;
    assert!(panel(&app)?.preset_feedback.contains("gem identities"));
    assert_eq!(
        panel(&app)?.points,
        oteryn_client_ui::wheel_allocation::SLOT_CAPACITIES
    );
    Ok(())
}

/// The Gift of Life status arrives every few seconds and must not interrupt typing.
#[test]
fn crv10_typed_wheel_field_keeps_focus_when_the_panel_refreshes() -> TestResult {
    let (mut app, _commands, outbox) = fixture(model())?;
    for index in 0..2 {
        let entity = app
            .world_mut()
            .query::<(Entity, &presets::Field)>()
            .iter(app.world())
            .find_map(|(entity, field)| (field.0 == index).then_some(entity))
            .ok_or("preset field")?;
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(entity, FocusCause::Navigated);
        let mut refreshed = panel(&app)?;
        refreshed.gift_status = Some((2, index as u64 + 1));
        publish(&outbox, refreshed);
        app.update();
        let focused = app
            .world()
            .resource::<InputFocus>()
            .get()
            .ok_or("no focus after the refresh")?;
        assert_eq!(
            app.world()
                .get::<presets::Field>(focused)
                .map(|field| field.0),
            Some(index)
        );
    }
    Ok(())
}

#[test]
fn importing_a_build_keeps_the_socketed_gem() -> TestResult {
    let gem = [5; 16];
    let mut p = model();
    p.points[14] = 7;
    let code = p.build_code();
    p.points = [0; 36];
    p.vessels[1] = Some(gem);
    let vessels = p.vessels;
    p.confirmed_wheel.as_mut().ok_or("wheel")?.vessels = Some(vessels);
    p.diagram.reply.as_mut().ok_or("diagram")?.request.vessels = vessels;
    p.confirmed_atelier
        .as_mut()
        .ok_or("atelier")?
        .gems
        .push(atelier::GemView {
            id: gem,
            domain: 1,
            quality: 0,
            vessel: true,
            locked: false,
            modifiers: vec![1],
        });
    let (mut app, mut commands, _outbox) = fixture(p)?;
    preset_field(&mut app, 1, &code);
    preset_action(&mut app, 5)?;
    app.update();
    let shown = panel(&app)?;
    assert_eq!(shown.points[14], 7);
    assert_eq!(shown.vessels, vessels);
    let preview = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::Feature(command) => {
                wire::Request::decode(&command.payload).filter(|request| request.points[14] == 7)
            }
            _ => None,
        })
        .ok_or("preview of the imported build")?;
    assert_eq!(preview.vessels, vessels);
    Ok(())
}
