use super::*;
use presets::Action;

fn act(app: &mut App, action: Action) -> TestResult {
    activate_kind(app, Kind::Preset(action))
}
fn field(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
}
/// Replaces the text of a field of the dialog.
fn write(app: &mut App, name: &str, value: &str) -> TestResult {
    let entity = field(app, name).ok_or("field")?;
    app.world_mut()
        .get_mut::<bevy::text::EditableText>(entity)
        .ok_or("editor")?
        .editor_mut()
        .set_text(value);
    // The field reports in one frame, the dialog answers in the next.
    app.update();
    app.update();
    Ok(())
}
fn link(app: &App) -> Result<&PlayLink, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(&owner.play.as_ref().ok_or("play")?.link)
}
/// Loads the points of a code into the draft, as a new preset with that code does.
fn import(app: &App, code: &str) -> TestResult {
    let link = link(app)?;
    link.wheel_preset_bound(&link.wheel_panel(), 5, [String::new(), code.into()]);
    Ok(())
}

#[test]
fn wheel_preset_management_is_reachable() -> TestResult {
    let mut p = model();
    let code = p.build_code();
    p.preset_book.insert("Hunt", &code)?;
    let (mut app, _commands, _outbox) = fixture(p)?;
    activate_kind(&mut app, Kind::Information(false))?;
    let labels = texts(&mut app);
    for caption in [
        "New", "Rename", "Delete", "Apply", "Import", "Export", "Name", "Points",
    ] {
        assert!(
            labels.iter().any(|text| text == caption),
            "missing {caption}"
        );
    }
    Ok(())
}

#[test]
fn wheel_preset_export_import_proposes_points_and_preserves_gems() -> TestResult {
    let mut p = model();
    p.points[14] = 7;
    let code = p.build_code();
    let (mut app, mut commands, outbox) = fixture(p)?;
    activate_kind(&mut app, Kind::Information(false))?;
    act(&mut app, Action::Export)?;
    let url = code.replacen("OW1:", "oteryn://wheel/v1/", 1);
    let state = app.world().resource::<State>();
    assert_eq!(presets::copied_line(state, 0), Some(code.as_str()));
    assert_eq!(presets::copied_line(state, 1), Some(url.as_str()));
    act(&mut app, Action::Cancel)?;
    publish(&outbox, model());
    app.update();
    let vessels = panel(&app)?.vessels;
    import(&app, &url)?;
    app.update();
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
    import(&app, "OW1:1,2")?;
    assert_eq!(panel(&app)?.points[14], 7);
    assert_eq!(panel(&app)?.preset_feedback, "Build needs 36 slots");
    Ok(())
}

/// The dialog says what is wrong while the player types, and a refused one stays open.
#[test]
fn a_new_preset_needs_a_free_name_and_a_valid_code() -> TestResult {
    const NAME: &str = "Preset names must be unique and have at least two letters.";
    const CODE: &str = "The code does not match a valid Wheel of Destiny.";
    let mut p = model();
    let code = p.build_code();
    p.preset_book.insert("Hunt", &code)?;
    let (mut app, _commands, _outbox) = fixture(p)?;
    activate_kind(&mut app, Kind::Information(false))?;
    act(&mut app, Action::New)?;
    assert!(!says(&mut app, NAME), "an untouched field is no mistake");
    for (name, refused) in [("H", true), ("Hunt", true), ("Hunt 2", false)] {
        write(&mut app, "Preset name", name)?;
        assert_eq!(says(&mut app, NAME), refused, "{name}");
    }
    write(&mut app, "Preset code", "OW1:1,2")?;
    assert!(says(&mut app, CODE));
    act(&mut app, Action::Accept)?;
    assert!(field(&mut app, "Preset name").is_some(), "still open");
    assert_eq!(panel(&app)?.preset_book.0.len(), 1);
    // A code of a paladin in the window of a knight.
    write(&mut app, "Preset code", "P0BwAH")?;
    assert!(says(
        &mut app,
        "The code does not match the vocation of your character."
    ));
    assert!(!says(&mut app, CODE));
    write(&mut app, "Preset code", &code)?;
    assert!(!says(&mut app, CODE) && !says(&mut app, NAME));
    act(&mut app, Action::Cancel)?;
    assert!(field(&mut app, "Preset name").is_none());
    Ok(())
}

#[test]
fn wheel_preset_edits_survive_preview_and_stale_actions_are_fenced() -> TestResult {
    let (mut app, _commands, outbox) = fixture(model())?;
    activate_kind(&mut app, Kind::Information(false))?;
    act(&mut app, Action::New)?;
    write(&mut app, "Preset name", "New hunting build")?;
    let mut refreshed = model();
    refreshed.diagram.feedback = "Preview refreshed".into();
    publish(&outbox, refreshed);
    app.update();
    let entity = field(&mut app, "Preset name").ok_or("field")?;
    assert!(
        app.world()
            .get::<bevy::text::EditableText>(entity)
            .is_some_and(|text| text.value() == "New hunting build")
    );
    act(&mut app, Action::Cancel)?;
    let expected = panel(&app)?;
    let mut changed = expected.clone();
    changed.points[14] = 10;
    publish(&outbox, changed);
    let changed = panel(&app)?;
    let link = link(&app)?;
    assert!(!link.wheel_preset_bound(&expected, 3, [String::new(), String::new()]));
    assert_eq!(link.wheel_panel(), changed);
    app.update();
    let _dialog = self::link(&app)?.bevy_server_modal_fixture();
    act(&mut app, Action::Export)?;
    assert!(app.world().resource::<State>().dialog.is_none());
    Ok(())
}

#[test]
fn tibia_wheel_code_round_trips_through_preset_controls() -> TestResult {
    let mut p = model();
    p.points[14] = 7;
    let (mut app, _commands, outbox) = fixture(p)?;
    activate_kind(&mut app, Kind::Information(false))?;
    act(&mut app, Action::Export)?;
    let state = app.world().resource::<State>();
    let code = presets::copied_line(state, 2)
        .ok_or("the third code")?
        .to_owned();
    assert_eq!(
        code,
        "K0ZAAHAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAD/////"
    );
    act(&mut app, Action::Cancel)?;
    publish(&outbox, model());
    app.update();
    import(&app, &code)?;
    assert_eq!(panel(&app)?.points[14], 7);
    Ok(())
}

#[test]
fn review_import_validates_source_budget_before_adapting_points() -> TestResult {
    let mut initial = model();
    initial.diagram.reply.as_mut().ok_or("metadata")?.available = 5;
    initial.points[14] = 1;
    let (app, _commands, _outbox) = fixture(initial)?;
    // The header declares six points but the first slice spends seven.
    import(&app, "K0BgAH")?;
    assert_eq!(panel(&app)?.points[14], 1);
    assert_eq!(panel(&app)?.preset_feedback, "Invalid Wheel point budget");
    // A full 255-point slice exceeds its capacity even when the local budget is five.
    import(&app, "K0/wD/")?;
    assert_eq!(panel(&app)?.points[14], 1);
    assert_eq!(panel(&app)?.preset_feedback, "Slot points exceed capacity");
    // A valid seven-point build still adapts to the local five-point budget.
    import(&app, "K0BwAH")?;
    assert_eq!(panel(&app)?.points[14], 5);
    // The dialog asks the same question before it takes the code.
    let link = link(&app)?;
    assert_eq!(
        ["K0BgAH", "K0/wD/", "K0BwAH"].map(|code| link.wheel_code_valid(code)),
        [false, false, true]
    );
    Ok(())
}

#[test]
fn official_version_one_planner_allocations_import_through_preset_controls() -> TestResult {
    let mut p = model();
    let reply = p.diagram.reply.as_mut().ok_or("diagram")?;
    reply.available = 4000;
    reply.vocation = "Monk".into();
    let (mut app, mut commands, outbox) = fixture(p)?;
    import(&app, "M1OzEtJWXaiWkp3t4pQMLIyDsFQkJEToBl_-MAAA")?;
    app.update();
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
    import(&app, "M1Y2CAAm8waQQnUkACJ6aBmOr_QUBRJuY_KgAA")?;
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
    activate_kind(&mut app, Kind::Information(false))?;
    act(&mut app, Action::New)?;
    // The name takes the first key without a click.
    let name = field(&mut app, "Preset name").ok_or("name")?;
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(name));
    for (cooldown, caption) in [(1, "Preset name"), (2, "Preset code")] {
        let entity = field(&mut app, caption).ok_or("preset field")?;
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(entity, FocusCause::Navigated);
        let mut refreshed = panel(&app)?;
        refreshed.gift_status = Some((2, cooldown));
        publish(&outbox, refreshed);
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(entity));
        assert_eq!(field(&mut app, caption), Some(entity));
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
    import(&app, &code)?;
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
