use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{
    asset::AssetPlugin,
    picking::{
        backend::HitData,
        events::{Pointer, PointerClick, PointerPress},
        pointer::{Location, PointerButton, PointerId},
    },
    ui_widgets::ValueChange,
};
use oteryn_client_runtime::wheel_presentation as wire;
use oteryn_client_ui::wheel_allocation::{atelier, wheel};
#[path = "tests/art.rs"]
mod art_tests;
#[path = "tests/atelier_rules.rs"]
mod atelier_rules;
mod batch16_clicks;
#[path = "tests/batch17_atelier.rs"]
mod batch17_atelier;
#[path = "tests/batch26_workshop.rs"]
mod batch26_workshop;
#[path = "tests/confirmed_saves.rs"]
mod confirmed_saves;
#[path = "tests/gem_cells.rs"]
mod gem_cells;
#[path = "tests/layout.rs"]
mod layout;
#[path = "tests/original.rs"]
mod original;
#[path = "tests/perk_words.rs"]
mod perk_words;
#[path = "tests/reshape.rs"]
mod reshape;
#[path = "tests/window_clicks.rs"]
mod window_clicks;

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn model() -> WheelPanel {
    let request = wire::Request {
        nonce: 1,
        wheel_revision: 2,
        atelier_revision: 3,
        points: [0; 36],
        vessels: [None; 4],
    };
    let mut p = WheelPanel {
        open: true,
        selected: true,
        synchronized: true,
        confirmed_wheel: Some(wheel::WheelAllocationReply {
            refused: false,
            revision: 2,
            points: [0; 36],
            vessels: Some([None; 4]),
        }),
        confirmed_atelier: Some(atelier::AtelierReply {
            refused: false,
            revision: 3,
            gems: vec![],
            grades: vec![],
            quality_quotes: vec![],
            grade_quotes: vec![],
        }),
        ..Default::default()
    };
    p.diagram.selected = true;
    p.diagram.last = Some(request.clone());
    p.diagram.reply = Some(wire::Reply {
        request,
        catalogue: "test@revision".into(),
        vocation: "knight".into(),
        available: 100,
        unlock_points: 100,
        removal_permitted: true,
        eligible: true,
        draft_valid: true,
        reason: String::new(),
        nodes: (0..36)
            .map(|i| wire::Node {
                domain: (i % 4) as u8,
                capacity: 50,
                minimum_points: 0,
                unlock_from: if i == 14 { vec![] } else { vec![14] },
                name: format!("Perk {}", i + 1),
                per_point: vec![],
                full_slot: vec![],
            })
            .collect(),
        revelations: (0..4)
            .map(|domain| wire::Revelation {
                domain,
                name: format!("Revelation {}", domain + 1),
                stages: [250, 500, 1000]
                    .map(|minimum_points| wire::Stage {
                        minimum_points,
                        effects: vec![],
                    })
                    .to_vec(),
            })
            .collect(),
        current: vec![],
        draft: vec![],
    });
    p
}
fn publish(outbox: &Outbox, mut p: WheelPanel) {
    if let Some(reply) = &mut p.diagram.reply {
        reply.request.points = p.points;
        p.diagram.last = Some(reply.request.clone());
    }
    outbox.bevy_wheel_state(p);
}
fn fixture(panel: WheelPanel) -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with_modal(panel, None)
}
fn fixture_with_modal(
    panel: WheelPanel,
    display: Option<Display>,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with_art(panel, display, None)
}
/// The window with the player's own pictures in `folder`.
fn fixture_with_art(
    panel: WheelPanel,
    display: Option<Display>,
    folder: Option<&std::path::Path>,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    publish(&outbox, panel);
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    if let Some(folder) = folder {
        app.insert_resource(LocalArt::at(folder));
    }
    super::super::modal::install(&mut app);
    parts::install(&mut app);
    install(&mut app);
    if let Some(display) = display {
        app.world_mut().spawn((
            GameModal,
            GlobalZIndex(999),
            Node {
                display,
                ..default()
            },
        ));
    }
    app.update();
    Ok((app, commands, outbox))
}
fn panel(app: &App) -> Result<WheelPanel, Box<dyn std::error::Error>> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .wheel_panel())
}
fn control(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, c)| (c.0 == kind).then_some(entity))
        .ok_or_else(|| format!("{kind:?} absent").into())
}
fn activate_kind(app: &mut App, kind: Kind) -> TestResult {
    let entity = control(app, kind)?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn open_tab(app: &mut App, tab: usize) {
    app.world_mut().resource_mut::<State>().show_tab(tab);
    app.update();
}
fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}
fn says(app: &mut App, part: &str) -> bool {
    texts(app).iter().any(|text| text.contains(part))
}
/// What stands behind every line of the lists with this name.
fn value(app: &mut App, name: &str) -> Vec<String> {
    let world = app.world_mut();
    let names: Vec<Entity> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(text, _)| text.0 == name)
        .map(|(_, parent)| parent.parent())
        .collect();
    names
        .into_iter()
        .filter_map(|holder| {
            let line = world.get::<ChildOf>(holder)?.parent();
            let mut beside = world.get::<Children>(line)?.iter();
            beside.find_map(|child| Some(world.get::<Text>(child)?.0.clone()))
        })
        .collect()
}
/// Reports the player's choice in the part the entity is.
fn pick<T: Send + Sync + 'static>(app: &mut App, source: Entity, value: T) {
    app.world_mut().trigger(ValueChange {
        source,
        value,
        is_final: true,
    });
    app.update();
}
/// The preset in this row of the list, which is opened first.
fn pick_preset(app: &mut App, row: usize) -> TestResult {
    activate_kind(app, Kind::Information(false))?;
    let world = app.world_mut();
    let list = world.query_filtered::<Entity, With<List>>().single(world)?;
    // No frame follows, so nothing asks for a preview yet.
    app.world_mut().trigger(ValueChange {
        source: list,
        value: row,
        is_final: true,
    });
    Ok(())
}
fn pointer() -> Pointer {
    Pointer::new(
        PointerId::Mouse,
        Location {
            target: bevy::camera::NormalizedRenderTarget::None {
                width: 100,
                height: 100,
            },
            position: Vec2::ZERO,
        },
    )
}
/// Puts the pointer on the middle of the slice.
fn point_at(app: &mut App, index: usize) -> Result<Entity, Box<dyn std::error::Error>> {
    let world = app.world_mut();
    let (entity, mut cursor) = world
        .query_filtered::<(Entity, &mut RelativeCursorPosition), With<Round>>()
        .single_mut(world)?;
    cursor.normalized = Some(round::slice_centre(index) / round::SIZE as f32 - Vec2::splat(0.5));
    Ok(entity)
}
fn click(app: &mut App, index: usize, button: PointerButton) -> TestResult {
    let entity = point_at(app, index)?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: pointer(),
        button,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    Ok(())
}
/// Chooses the slice with the left button and presses one of the buttons below its perks.
fn step(app: &mut App, index: usize, change: WheelChange) -> TestResult {
    click(app, index, PointerButton::Primary)?;
    app.update();
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &Step)>()
        .iter(world)
        .find_map(|(entity, step)| (step.0 == change).then_some(entity))
        .ok_or("step absent")?;
    world.trigger(PointerPress {
        entity,
        pointer: pointer(),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        count: 1,
    });
    Ok(())
}
const ADD: WheelChange = WheelChange::Add(1);
const REMOVE: WheelChange = WheelChange::Remove(1);

#[test]
fn wheel_ignores_hidden_modals() -> TestResult {
    for display in [Display::None, Display::Flex] {
        let mut pending_preview = model();
        pending_preview.diagram.reply = None;
        pending_preview.diagram.last = None;
        let (_app, mut commands, _outbox) = fixture_with_modal(pending_preview, Some(display))?;
        if display == Display::None {
            assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
        }
        assert!(commands.try_recv().is_err());
        let (mut app, mut commands, _outbox) = fixture_with_modal(model(), Some(display))?;
        let close = control(&mut app, Kind::Close)?;
        app.world_mut().trigger(Activate { entity: close });
        assert_eq!(panel(&app)?.open, display == Display::Flex);
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn wheel_nodes_from_model() -> TestResult {
    let mut p = model();
    p.points[14] = 7;
    let (mut app, _commands, outbox) = fixture(p)?;
    assert!(says(&mut app, "93 / 100"), "the points that are left");
    // The slice under the pointer names itself.
    assert!(!says(&mut app, "Perk 15"));
    point_at(&mut app, 14)?;
    app.update();
    assert!(says(&mut app, "Perk 15") && says(&mut app, "7 / 50"));
    point_at(&mut app, 0)?;
    app.update();
    assert!(says(&mut app, "Perk 1") && says(&mut app, "0 / 50"));
    assert!(!says(&mut app, "Perk 15"));
    let mut stale = panel(&app)?;
    stale.confirmed_wheel.as_mut().ok_or("wheel")?.revision += 1;
    publish(&outbox, stale);
    app.update();
    assert!(!says(&mut app, "Perk 1") && !says(&mut app, "93 / 100"));
    Ok(())
}
#[test]
fn wheel_allocate_rules() -> TestResult {
    let (mut app, _commands, outbox) = fixture(model())?;
    step(&mut app, 0, ADD)?;
    assert_eq!(panel(&app)?.points[0], 0);
    step(&mut app, 14, ADD)?;
    assert_eq!(panel(&app)?.points[14], 1);
    let mut p = model();
    p.points[14] = 50;
    publish(&outbox, p);
    app.update();
    step(&mut app, 14, ADD)?;
    assert_eq!(panel(&app)?.points[14], 50);
    step(&mut app, 0, ADD)?;
    assert_eq!(panel(&app)?.points[0], 1);
    let mut p = model();
    p.points[14] = 50;
    p.points[0] = 50;
    publish(&outbox, p);
    app.update();
    step(&mut app, 1, ADD)?;
    assert_eq!(panel(&app)?.points[1], 0);
    let mut p = model();
    p.points[14] = 50;
    p.diagram.reply.as_mut().ok_or("reply")?.nodes[1].minimum_points = 101;
    publish(&outbox, p);
    app.update();
    step(&mut app, 1, ADD)?;
    assert_eq!(panel(&app)?.points[1], 0);
    let mut p = model();
    p.points[0] = 50;
    p.points[1] = 49;
    let r = p.diagram.reply.as_mut().ok_or("reply")?;
    r.nodes[0].unlock_from = vec![1];
    r.nodes[1].unlock_from = vec![0];
    publish(&outbox, p);
    app.update();
    step(&mut app, 1, ADD)?;
    assert_eq!(panel(&app)?.points[1], 49);
    Ok(())
}
#[test]
fn wheel_remove_rules() -> TestResult {
    let mut p = model();
    p.points[14] = 50;
    p.points[0] = 1;
    let (mut app, _commands, outbox) = fixture(p)?;
    step(&mut app, 14, REMOVE)?;
    assert_eq!(panel(&app)?.points[14], 50);
    step(&mut app, 0, REMOVE)?;
    assert_eq!(panel(&app)?.points[0], 0);
    let mut p = model();
    p.points[14] = 50;
    p.diagram.reply.as_mut().ok_or("reply")?.removal_permitted = false;
    publish(&outbox, p);
    app.update();
    step(&mut app, 14, REMOVE)?;
    assert_eq!(panel(&app)?.points[14], 50);
    let mut p = model();
    p.points[14] = 50;
    p.diagram.reply.as_mut().ok_or("reply")?.available = 1;
    publish(&outbox, p);
    app.update();
    step(&mut app, 14, REMOVE)?;
    assert_eq!(panel(&app)?.points[14], 49);
    publish(&outbox, model());
    app.update();
    step(&mut app, 14, REMOVE)?;
    assert_eq!(panel(&app)?.points[14], 0);
    Ok(())
}
#[test]
fn wheel_preset_intents() -> TestResult {
    let mut p = model();
    let mut build = model();
    build.points[14] = 9;
    p.preset_book.insert("Hunt", &build.build_code())?;
    let (mut app, mut commands, outbox) = fixture(p)?;
    pick_preset(&mut app, 0)?;
    let mut p = panel(&app)?;
    assert_eq!(p.points[14], 9);
    assert_eq!(p.preset_fields[0], "Hunt");
    let request = wire::Request {
        points: p.points,
        ..p.diagram.reply.as_ref().ok_or("reply")?.request.clone()
    };
    p.diagram.reply.as_mut().ok_or("reply")?.request = request.clone();
    p.diagram.last = Some(request);
    publish(&outbox, p);
    app.update();
    let save = control(&mut app, Kind::Apply)?;
    app.world_mut().trigger(Activate { entity: save });
    app.world_mut().trigger(Activate { entity: save });
    app.update();
    let PlayCommand::Wheel(c) = commands.try_recv()? else {
        return Err("save command".into());
    };
    let request = wheel::decode_wheel_request(&c.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.action, 1);
    assert_eq!(request.points[14], 9);
    assert_eq!(request.expected_revision, 2);
    assert!(commands.try_recv().is_err());
    let mut allocated = model();
    allocated.points[14] = 9;
    allocated
        .confirmed_wheel
        .as_mut()
        .ok_or("allocation")?
        .points = allocated.points;
    publish(&outbox, allocated);
    app.update();
    let reset = control(&mut app, Kind::Reset)?;
    app.world_mut().trigger(Activate { entity: reset });
    assert!(
        commands.try_recv().is_err(),
        "Reset must only edit the draft"
    );
    let reset_draft = panel(&app)?;
    assert_eq!(reset_draft.points, [0; 36]);
    assert!(reset_draft.diagram.reset_requested);
    assert_eq!(
        reset_draft.confirmed_wheel.ok_or("allocation")?.points[14],
        9
    );

    app.update();
    let PlayCommand::Feature(preview) = commands.try_recv()? else {
        return Err("preview command".into());
    };
    let request = wire::Request::decode(&preview.payload).ok_or("preview request")?;
    assert_eq!(request.points, [0; 36]);
    let mut pending = panel(&app)?;
    let mut reply = pending.diagram.reply.clone().ok_or("preview metadata")?;
    reply.request = request;
    reply.revelations = (0..4)
        .map(|domain| wire::Revelation {
            domain,
            name: "Revelation".into(),
            stages: [25, 50, 100]
                .into_iter()
                .map(|minimum_points| wire::Stage {
                    minimum_points,
                    effects: vec![],
                })
                .collect(),
        })
        .collect();
    let result = oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
        payload: reply.encode().ok_or("preview reply")?,
    };
    diagram::apply(&mut pending, &preview, &result);
    publish(&outbox, pending);
    app.update();
    assert!(commands.try_recv().is_err());
    activate_kind(&mut app, Kind::Apply)?;
    let PlayCommand::Wheel(c) = commands.try_recv()? else {
        return Err("reset command".into());
    };
    let request = wheel::decode_wheel_request(&c.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.action, 2);
    assert_eq!(request.points, [0; 36]);
    Ok(())
}
#[test]
fn wheel_shortcut_and_stale_controls_are_fenced() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let mut closed = model();
    closed.open = false;
    let (mut app, mut commands, outbox) = fixture(closed)?;
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(26)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(std::slice::from_ref(&key), true);
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[key], false);
    assert!(panel(&app)?.open);
    assert!(
        panel(&app)?.diagram.last.is_none(),
        "opening must refresh the live point budget and removal permission"
    );
    let PlayCommand::Wheel(c) = commands.try_recv()? else {
        return Err("wheel query".into());
    };
    let request = wheel::decode_wheel_request(&c.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.action, 0);
    publish(&outbox, model());
    app.update();
    // A click after the newest state counts on that state, not on the drawn one.
    let mut changed = model();
    changed.points[14] = 10;
    publish(&outbox, changed);
    step(&mut app, 14, ADD)?;
    assert_eq!(panel(&app)?.points[14], 11);
    app.update();
    let _dialog = {
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        play.link.bevy_server_modal_fixture()
    };
    step(&mut app, 14, ADD)?;
    click(&mut app, 14, PointerButton::Secondary)?;
    assert_eq!(panel(&app)?.points[14], 11);
    Ok(())
}
#[test]
fn wheel_preset_shortcut_opens_closed_panel() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let mut closed = model();
    closed.open = false;
    let (mut app, mut commands, _outbox) = fixture(closed)?;
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(26)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[key], false);
    assert!(
        panel(&app)?.open,
        "the preset chord must open the Wheel panel"
    );
    let PlayCommand::Wheel(c) = commands.try_recv()? else {
        return Err("wheel query".into());
    };
    let request = wheel::decode_wheel_request(&c.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.action, 0);
    Ok(())
}
#[path = "batch23_presets.rs"]
mod batch23_presets;
#[path = "presets_tests.rs"]
mod presets_tests;

#[test]
fn wheel_atelier_and_workshop_are_tabs_of_one_window() -> TestResult {
    let (mut app, _, _) = fixture(model())?;
    for caption in ["Wheel of Destiny", "Gem Atelier", "Fragment Workshop"] {
        assert!(says(&mut app, caption), "{caption}");
    }
    let tabs = app
        .world_mut()
        .query::<(&ChildOf, &Text)>()
        .iter(app.world())
        .filter(|(_, text)| text.0 == "Gem Atelier")
        .map(|(parent, _)| parent.parent())
        .collect::<Vec<_>>();
    let [tab] = tabs[..] else {
        return Err("one Gem Atelier tab".into());
    };
    app.world_mut().trigger(Activate { entity: tab });
    app.update();
    assert!(says(&mut app, "Gem Revelation"));
    assert!(!says(&mut app, "Available Promotion Points"));
    Ok(())
}

fn quote() -> atelier::QualityQuote {
    atelier::QualityQuote {
        quality: 0,
        reveal_gold: 25000,
        switch_gold: 5000,
        fragment_kind: 0,
        fragment_min: 10,
        fragment_max: 20,
    }
}
fn loose_gem(id: u8, modifiers: Vec<u16>) -> atelier::GemView {
    atelier::GemView {
        id: [id; 16],
        quality: 0,
        domain: 0,
        locked: false,
        vessel: false,
        modifiers,
    }
}
fn mutation(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<atelier::Mutation, Box<dyn std::error::Error>> {
    let PlayCommand::Wheel(command) = commands.try_recv()? else {
        return Err("atelier command".into());
    };
    assert_eq!(command.kind, atelier::COMMAND_TYPE_ATELIER_MUTATE);
    let sent = atelier::decode_mutate(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(sent.expected_revision, 3);
    Ok(sent.mutation)
}

#[test]
fn atelier_reveals_at_once_and_destroys_a_gem_once_after_yes() -> TestResult {
    let mut p = model();
    let atelier = p.confirmed_atelier.as_mut().ok_or("atelier")?;
    atelier.quality_quotes = vec![quote()];
    atelier.gems = vec![loose_gem(1, vec![48])];
    let (mut app, mut commands, outbox) = fixture(p.clone())?;
    open_tab(&mut app, GEMS);
    // The price stands beside the button.
    assert!(says(&mut app, "25k"));
    let reveal = control(&mut app, Kind::Reveal(0))?;
    app.world_mut().trigger(Activate { entity: reveal });
    app.world_mut().trigger(Activate { entity: reveal });
    assert_eq!(
        mutation(&mut commands)?,
        atelier::Mutation::Reveal { quality: 0 }
    );
    assert!(commands.try_recv().is_err());

    publish(&outbox, p);
    app.update();
    let question = "Are you sure you want to destroy this gem?";
    activate_kind(&mut app, Kind::Destroy([1; 16]))?;
    assert!(says(&mut app, question));
    assert!(commands.try_recv().is_err());
    activate_caption(&mut app, "No")?;
    app.update();
    assert!(!says(&mut app, question));
    assert!(commands.try_recv().is_err());
    activate_kind(&mut app, Kind::Destroy([1; 16]))?;
    let world = app.world_mut();
    let yes = world
        .query::<(&ChildOf, &Text)>()
        .iter(world)
        .find_map(|(parent, text)| (text.0 == "Yes").then_some(parent.parent()))
        .ok_or("Yes")?;
    app.world_mut().trigger(Activate { entity: yes });
    app.world_mut().trigger(Activate { entity: yes });
    app.update();
    app.update();
    assert_eq!(
        mutation(&mut commands)?,
        atelier::Mutation::Dismantle { gem: [1; 16] }
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn wheel_renders_confirmed_and_draft_perk_summary() -> TestResult {
    let mut p = model();
    let reply = p.diagram.reply.as_mut().ok_or("diagram")?;
    reply.current = vec!["Maximum health: +5".into()];
    reply.draft = vec!["Maximum health: +10".into()];
    let mut changed = p.clone();
    changed.points[14] = 1;
    let (mut app, _, outbox) = fixture(p)?;
    assert_eq!(value(&mut app, "Hit Points"), ["+5"]);
    // The drawn points count as soon as the server previewed them.
    publish(&outbox, changed);
    app.update();
    assert_eq!(value(&mut app, "Hit Points"), ["+10"]);
    Ok(())
}

fn activate_caption(app: &mut App, caption: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find_map(|(entity, text)| (text.0 == caption).then_some(entity))
        .ok_or_else(|| format!("missing {caption}"))?;
    let entity = app.world().get::<ChildOf>(entity).ok_or("button")?.parent();
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn wheel_inspect_then_fill_and_empty_slice() -> TestResult {
    let (mut app, _commands, outbox) = fixture(model())?;
    click(&mut app, 14, PointerButton::Primary)?;
    app.update();
    assert!(says(&mut app, "Conviction Perk") && says(&mut app, "Perk 15"));
    assert_eq!(panel(&app)?.points, [0; 36], "the left button only chooses");
    step(&mut app, 14, WheelChange::Fill)?;
    assert_eq!(panel(&app)?.points[14], 50);
    let mut full = model();
    full.points[14] = 50;
    publish(&outbox, full);
    app.update();
    step(&mut app, 14, WheelChange::Empty)?;
    assert_eq!(panel(&app)?.points, [0; 36]);
    // The right button does both.
    publish(&outbox, model());
    app.update();
    click(&mut app, 14, PointerButton::Secondary)?;
    assert_eq!(panel(&app)?.points[14], 50);
    click(&mut app, 14, PointerButton::Secondary)?;
    assert_eq!(panel(&app)?.points, [0; 36]);
    Ok(())
}

#[test]
fn wheel_vessel_preset_restores_numbered_slot_through_replace_command() -> TestResult {
    let mut p = model();
    p.atelier_v2 = true;
    let gem = atelier::GemView {
        id: [8; 16],
        quality: 0,
        domain: 6,
        locked: false,
        vessel: true,
        modifiers: vec![],
    };
    p.confirmed_atelier
        .as_mut()
        .ok_or("atelier")?
        .gems
        .push(gem);
    let mut slots = vec![
        atelier::v2::VesselSlotView {
            quality: 0,
            open: true,
            gem: None
        };
        12
    ];
    slots[6].gem = Some([8; 16]);
    p.vessel_board = Some(oteryn_client_ui::gem_atelier::VesselBoard {
        slots,
        wheel_revision: 2,
        ..Default::default()
    });
    let saved = p.named_build_code();
    p.vessel_board.as_mut().ok_or("board")?.slots[6].gem = None;
    p.confirmed_atelier.as_mut().ok_or("atelier")?.gems[0].vessel = false;
    p.preset_book.insert("Raid", &saved)?;
    let (mut app, mut commands, _) = fixture(p)?;
    pick_preset(&mut app, 0)?;
    app.update();
    activate_caption(&mut app, "Vessel 7")?;
    let PlayCommand::Wheel(cmd) = commands.try_recv()? else {
        return Err("replace command".into());
    };
    assert_eq!(cmd.kind, 6213);
    Ok(())
}

#[test]
fn wheel_reports_gem_points_separately_from_ring_unlock_points() -> TestResult {
    let mut p = model();
    p.diagram.reply.as_mut().ok_or("reply")?.available = 105;
    let (mut app, _, outbox) = fixture(p)?;
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    let hints: Vec<_> = app
        .world_mut()
        .query::<&parts::HoverText>()
        .iter(app.world())
        .map(|hint| hint.0.clone())
        .collect();
    for part in ["Level: 0", "Tasks and pilgrimage: 100", "Enhanced mods: 5"] {
        assert!(hints.iter().any(|hint| hint.contains(part)), "{part}");
    }
    Ok(())
}

#[test]
fn loading_a_saved_empty_legacy_vessel_clears_only_the_draft() -> TestResult {
    let mut p = model();
    let code = p.named_build_code();
    p.preset_book.insert("Empty vessels", &code)?;
    p.vessels[1] = Some([5; 16]);
    p.confirmed_wheel.as_mut().ok_or("wheel")?.vessels = Some(p.vessels);
    p.diagram.reply.as_mut().ok_or("diagram")?.request.vessels = p.vessels;
    p.confirmed_atelier
        .as_mut()
        .ok_or("atelier")?
        .gems
        .push(atelier::GemView {
            id: [5; 16],
            domain: 1,
            quality: 0,
            vessel: true,
            locked: false,
            modifiers: vec![1],
        });
    let (mut app, _commands, _) = fixture(p)?;
    pick_preset(&mut app, 0)?;
    app.update();
    let result = panel(&app)?;
    assert_eq!(result.vessels, [None; 4]);
    assert_eq!(
        result
            .confirmed_wheel
            .ok_or("wheel")?
            .vessels
            .ok_or("vessels")?[1],
        Some([5; 16])
    );
    Ok(())
}

#[path = "tests_receipts.rs"]
mod receipts;
