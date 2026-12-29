use super::*;
use crate::bevy_shell::controls::ContainerTool;
use oteryn_session::{
    AppliedDelta, CommandStatus, GatedCommandResult, SessionEvent,
    browse_field::{BrowseFieldIntent, BrowseFieldPage, decode_browse_field_intent},
    container_tree::{
        ContainerViewIntent as Intent, ContainerViewOutcome as Outcome,
        encode_container_view_result,
    },
    item_view::WorldTilePosition,
};

const TILE: WorldTilePosition = WorldTilePosition {
    x: 100,
    y: 100,
    floor: 0,
};

fn link(app: &App) -> Result<&PlayLink> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

fn fields() -> Result<ContainerViews> {
    let mut views = views()?;
    for view in &mut views.views {
        view.capacity = 30;
        view.browse = Some(BrowseFieldPage {
            position: WorldTilePosition {
                x: TILE.x + i32::from(view.view_id),
                ..TILE
            },
            index: 0,
            total: 61,
        });
    }
    Ok(views)
}

fn push(outbox: &crate::play::Outbox, views: ContainerViews) {
    outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 3,
        base_revision: 2,
        new_revision: 3,
        value: views,
    })]);
}

fn reply(outbox: &crate::play::Outbox, outcome: Outcome) {
    outbox.bevy_browse_field_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_container_view_result(outcome),
    });
}

fn command(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<BrowseFieldIntent> {
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("field command".into());
    };
    assert_eq!((command.capability, command.command_type), (230, 440));
    Ok(decode_browse_field_intent(&command.payload).map_err(|e| format!("{e:?}"))?)
}

fn text_control(app: &mut App, name: &str) -> Result<Entity> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == name).then_some(parent.parent()))
        .ok_or_else(|| format!("missing {name}").into())
}

fn tool(clicked: bool) -> Result<(Fixture, WorldTilePosition)> {
    let (mut app, commands, outbox) = app()?;
    outbox.bevy_browse_field_supported();
    crate::bevy_shell::game_ui::install::install_container_tools(&mut app);
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let (x, y, floor) = owner.play.as_ref().ok_or("play")?.view.satellite_player();
    let position = WorldTilePosition {
        x: x + i32::from(clicked),
        y,
        floor,
    };
    assert!(owner.request_container_tool(
        ContainerTool::BrowseField,
        clicked.then_some((position.x, position.y, position.floor)),
        None,
    ));
    app.update();
    Ok(((app, commands, outbox), position))
}

fn tool_open(clicked: bool) -> Result {
    let ((mut app, mut commands, outbox), expected) = tool(clicked)?;
    let button = text_control(&mut app, "Browse selected tile")?;
    app.world_mut().trigger(Activate { entity: button });
    assert_eq!(
        command(&mut commands)?,
        BrowseFieldIntent::Open { position: expected }
    );
    assert!(link(&app)?.browse_field_panel().pending);
    reply(&outbox, Outcome::Opened);
    app.update();
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    let mut view = fields()?;
    view.views.truncate(1);
    view.views[0].browse.as_mut().ok_or("field")?.position = expected;
    push(&outbox, view);
    app.update();
    assert_eq!(
        link(&app)?.browse_field_panel().feedback.as_deref(),
        Some("Opened")
    );
    Ok(())
}

#[test]
fn browse_tool_opens_the_selected_tile() -> Result {
    tool_open(false)
}

#[test]
fn browse_world_context_opens_the_clicked_tile() -> Result {
    tool_open(true)
}

#[test]
fn browse_tool_seek_retains_field_identity() -> Result {
    let ((mut app, mut commands, outbox), _) = tool(false)?;
    let view = fields()?;
    push(&outbox, view.clone());
    app.update();
    let button = text_control(&mut app, "Next page")?;
    app.world_mut().trigger(Activate { entity: button });
    let BrowseFieldIntent::Seek { view_id, index } = command(&mut commands)? else {
        return Err("field Seek".into());
    };
    assert_eq!(index, 30);
    reply(&outbox, Outcome::Stale);
    let retained = view
        .views
        .into_iter()
        .filter(|view| view.view_id != view_id)
        .collect();
    push(&outbox, ContainerViews { views: retained });
    app.update();
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    Ok(())
}

#[test]
fn inventory_page_seek_retains_field_identity() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_browse_field_supported();
    let mut view = fields()?;
    push(&outbox, view.clone());
    app.update();
    click(&mut app, "inventory.container.1.next")?;
    assert_eq!(
        command(&mut commands)?,
        BrowseFieldIntent::Seek {
            view_id: 1,
            index: 30
        }
    );
    view.views[1].browse.as_mut().ok_or("field page")?.index = 30;
    push(&outbox, view);
    reply(&outbox, Outcome::Stale);
    app.update();
    assert_eq!(
        link(&app)?.browse_field_panel().feedback.as_deref(),
        Some("Container is no longer visible")
    );
    Ok(())
}

fn up_request(
    app: &mut App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result {
    let button = ground_up(app, 0).ok_or("ground Up")?;
    app.world_mut().trigger(Activate { entity: button });
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("Up command".into());
    };
    assert_eq!(
        oteryn_session::container_tree::decode_container_view_intent(&command.payload),
        Ok(Intent::Up { view_id: 0 })
    );
    Ok(())
}

#[test]
fn ground_up_binds_only_the_requested_slot() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_browse_field_supported();
    app.update();
    up_request(&mut app, &mut commands)?;
    let mut other = fields()?;
    other.views[0] = views()?.views.remove(0);
    push(&outbox, other);
    reply(&outbox, Outcome::Opened);
    app.update();
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    push(&outbox, fields()?);
    app.update();
    assert_eq!(
        link(&app)?.browse_field_panel().feedback.as_deref(),
        Some("Opened")
    );
    Ok(())
}

#[test]
fn ground_up_opened_waits_for_projection() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_browse_field_supported();
    app.update();
    up_request(&mut app, &mut commands)?;
    reply(&outbox, Outcome::Opened);
    app.update();
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    push(&outbox, fields()?);
    app.update();
    assert!(has_text(&mut app, "Opened"));
    Ok(())
}

#[test]
fn browse_stale_controls_send_nothing() -> Result {
    let (mut app, commands, outbox) = app()?;
    outbox.bevy_browse_field_supported();
    let mut old = fields()?;
    old.views[0].browse.as_mut().ok_or("field")?.index = 30;
    push(&outbox, old.clone());
    app.update();
    old.views[0].browse.as_mut().ok_or("field")?.index = 0;
    push(&outbox, old);
    click(&mut app, "inventory.container.0.previous")?;
    assert!(commands.is_empty());
    Ok(())
}

fn filled() -> Result<(Fixture, ContainerViews)> {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_browse_field_supported();
    let view = fields()?;
    push(&outbox, view.clone());
    app.update();
    click(&mut app, "inventory.container.0.next")?;
    assert_eq!(
        command(&mut commands)?,
        BrowseFieldIntent::Seek {
            view_id: 0,
            index: 30
        }
    );
    reply(&outbox, Outcome::Opened);
    app.update();
    assert!(has_text(&mut app, "Opened"));
    Ok(((app, commands, outbox), view))
}

fn nested(app: &mut App, separate: bool) -> Result {
    let slot = app
        .world_mut()
        .query::<&Slot>()
        .iter(app.world())
        .find(|slot| slot.item.is_some_and(|item| item.handle.get() == 11))
        .copied()
        .ok_or("field item slot")?;
    app.world_mut().resource_mut::<InventoryUi>().menu = Some((slot, Vec2::ZERO));
    app.update();
    let button = text_control(
        app,
        if separate {
            "Open in New Window"
        } else {
            "Open"
        },
    )?;
    app.world_mut().trigger(Activate { entity: button });
    Ok(())
}

#[test]
fn browse_nested_open_retires_feedback_through_bag_close() -> Result {
    let ((mut app, mut commands, outbox), mut field) = filled()?;
    nested(&mut app, false)?;
    let intent = Intent::Open {
        handle: 11_u64.try_into()?,
        replace_view: Some(0),
    };
    assert_eq!(commands.try_recv()?, PlayCommand::ContainerView(intent));
    outbox.bevy_container_opened(intent);
    field.views[0] = views()?.views.remove(0);
    field.views[0].container_handle = 11_u64.try_into()?;
    push(&outbox, field.clone());
    app.update();
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    assert_eq!(link(&app)?.container_panel().feedback, Some("Opened"));
    assert!(
        !app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|t| t.0 == "Opened"),
        "the inventory shows no status text"
    );
    let close = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control, Control::Close { view: 0, .. }).then_some(entity)
        })
        .ok_or("bag close")?;
    app.world_mut().trigger(Activate { entity: close });
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ContainerView(Intent::Close { view_id: 0 })
    );
    outbox.bevy_container_closed(0);
    field.views.remove(0);
    push(&outbox, field);
    app.update();
    assert!(!has_text(&mut app, "Opened"));
    Ok(())
}

#[test]
fn browse_open_separate_keeps_source_feedback() -> Result {
    let ((mut app, mut commands, outbox), mut field) = filled()?;
    nested(&mut app, true)?;
    let intent = Intent::Open {
        handle: 11_u64.try_into()?,
        replace_view: None,
    };
    assert_eq!(commands.try_recv()?, PlayCommand::ContainerView(intent));
    outbox.bevy_container_opened(intent);
    let mut bag = views()?.views.remove(0);
    bag.view_id = 2;
    bag.container_handle = 11_u64.try_into()?;
    field.views.push(bag);
    push(&outbox, field);
    app.update();
    assert_eq!(
        link(&app)?.browse_field_panel().feedback.as_deref(),
        Some("Opened")
    );
    Ok(())
}

#[test]
fn browse_explicit_close_clears_before_projection() -> Result {
    let ((mut app, mut commands, outbox), _) = filled()?;
    click(&mut app, "inventory.container.0.next")?;
    assert_eq!(
        command(&mut commands)?,
        BrowseFieldIntent::Seek {
            view_id: 0,
            index: 30
        }
    );
    let close = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control, Control::Close { view: 0, .. }).then_some(entity)
        })
        .ok_or("field close")?;
    app.world_mut().trigger(Activate { entity: close });
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ContainerView(Intent::Close { view_id: 0 })
    );
    outbox.bevy_container_closed(0);
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    reply(&outbox, Outcome::Opened);
    assert!(link(&app)?.browse_field_panel().feedback.is_none());
    Ok(())
}
