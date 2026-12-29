use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{
    asset::AssetPlugin, input_focus::InputFocus, time::TimeUpdateStrategy, ui_widgets::ValueChange,
};
use oteryn_client_runtime::{cui3::item_forge::Request, forge_preview as wire};
use std::time::Duration;
type Error = Box<dyn std::error::Error>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn item(id: u64, tier: u8) -> Result<wire::Item, Error> {
    Ok(wire::Item {
        handle: std::num::NonZeroU64::new(id).ok_or("handle")?,
        definition_ref: id as u32,
        appearance: 0,
        name: format!("Sword {id}"),
        classification: 1,
        tier,
        maximum_tier: 10,
        container: false,
    })
}
/// Two equal items of each kind and tier; the second has a handle 100 higher.
fn twins(kinds: &[(u64, u8)]) -> Result<Vec<wire::Item>, Error> {
    let mut items = Vec::new();
    for (id, tier) in kinds {
        let first = item(*id, *tier)?;
        items.push(wire::Item {
            handle: item(*id + 100, *tier)?.handle,
            ..first.clone()
        });
        items.push(first);
    }
    Ok(items)
}
fn panel() -> Result<Panel, Error> {
    let first = item(2, 1)?;
    let second = item(3, 1)?;
    let mut p = Panel {
        selected: true,
        operation: Operation::Fusion,
        first_item: 2,
        second_item: 3,
        ..Default::default()
    };
    p.preview.selected = true;
    p.preview.items = vec![second.clone(), first.clone()];
    p.preview.quote = Some(wire::Quote {
        selection: p.selection().ok_or("selection")?,
        first,
        second,
        resources: wire::Resources {
            carried_gold: 100,
            dust: 50,
            cores: 2,
            ..Default::default()
        },
        cost: wire::Cost {
            gold: 100,
            dust: 50,
            cores: 2,
        },
        target_tier: 2,
        success_percent: 65,
        protection_percent: 0,
    });
    Ok(p)
}
fn fixture(p: Panel) -> Result<Fixture, Error> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_forge_test_panel(p);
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
    super::super::modal::install(&mut app);
    super::super::install::install_scroll_memory(&mut app);
    install(&mut app);
    app.update();
    Ok((app, commands, outbox))
}
fn click(app: &mut App, kind: Kind) -> Result<(), Error> {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(id, c)| (c.0 == kind).then_some(id))
        .ok_or("control")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    Ok(())
}
/// Opens a tab with its button.
fn open(app: &mut App, tab: Tab) -> Result<(), Error> {
    let world = app.world_mut();
    let captions: Vec<_> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(text, _)| text.0 == tab.label())
        .map(|(_, parent)| parent.parent())
        .collect();
    let entity = captions
        .into_iter()
        .find(|entity| world.get::<bevy::ui_widgets::Button>(*entity).is_some())
        .ok_or("tab")?;
    world.trigger(Activate { entity });
    app.update();
    Ok(())
}
fn grid(app: &mut App, role: pair::Role) -> Result<Entity, Error> {
    app.world_mut()
        .query::<(Entity, &pair::Grid)>()
        .iter(app.world())
        .find_map(|(entity, grid)| (grid.role == role).then_some(entity))
        .ok_or_else(|| format!("no list {role:?}").into())
}
/// Reports the click on an item of a list; the cells are drawn only on a real screen.
fn choose(app: &mut App, role: pair::Role, index: usize) -> Result<(), Error> {
    let source = grid(app, role)?;
    app.world_mut().trigger(ValueChange {
        source,
        value: index,
        is_final: true,
    });
    app.update();
    Ok(())
}
/// Lets the pictures of the result run to their end and closes it.
fn close_result(app: &mut App) -> Result<(), Error> {
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(6)));
    app.update();
    app.insert_resource(TimeUpdateStrategy::Automatic);
    click(app, Kind::ResultNext)
}
fn current(app: &App) -> Result<Panel, Error> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .item_forge_panel())
}
#[test]
fn forge_submit_shows_typed_and_envelope_refusals() -> Result<(), Error> {
    use oteryn_client_runtime::{
        cui3::item_forge::RefusalReason, server_mechanic::ServerMechanicResponse,
    };
    use oteryn_session::CommandStatus;

    for (status, detail, message) in [
        (
            CommandStatus::Rejected,
            Some(RefusalReason::InsufficientDust),
            "You do not have enough Forge dust.",
        ),
        (
            CommandStatus::DuplicateReplay,
            Some(RefusalReason::WrongTier),
            "The selected item has the wrong tier.",
        ),
        (
            CommandStatus::Rejected,
            Some(RefusalReason::Busy),
            "The Forge is busy. Retry the same attempt.",
        ),
        (
            CommandStatus::Rejected,
            None,
            "The server refused the Forge action.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            None,
            "The Forge action result expired. Check Forge history before retrying.",
        ),
    ] {
        let mut p = panel()?;
        p.open = true;
        let (mut app, mut commands, outbox) = fixture(p)?;
        click(&mut app, Kind::Submit)?;
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(command) if command.command_type == 181
                && Request::decode(&command.payload).is_some_and(|r| r.operation == Operation::Fusion)
        ));
        outbox.bevy_forge_test_result(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: detail.map_or_else(Vec::new, |reason| reason.encode().to_vec()),
        });
        app.update();
        assert!(
            has_text(&mut app, message),
            "{status:?} {detail:?}: {message}"
        );
    }
    Ok(())
}

#[test]
fn forge_tabs() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, _) = fixture(p)?;
    for tab in Tab::ALL {
        open(&mut app, tab)?;
        assert_eq!(app.world().resource::<State>().tab, tab);
    }
    assert!(
        matches!(commands.try_recv()?, PlayCommand::ServerMechanic(c) if Request::decode(&c.payload).is_some_and(|r| r.operation == Operation::QueryHistory))
    );
    Ok(())
}
#[test]
fn forge_list_keeps_its_place_when_a_reply_rebuilds_it() -> Result<(), Error> {
    use bevy::{ui::ScrollPosition, ui_widgets::ScrollArea};
    let mut p = panel()?;
    p.open = true;
    p.preview.items = twins(&[(2, 1)])?;
    let (mut app, _commands, outbox) = fixture(p.clone())?;
    let list = grid(&mut app, pair::Role::Fuse)?;
    let scrolled = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(Entity, &ChildOf), With<ScrollArea>>()
            .iter(app.world())
            .find_map(|(entity, parent)| (parent.parent() == list).then_some(entity))
    };
    let before = scrolled(&mut app).ok_or("scrolled list")?;
    app.world_mut()
        .entity_mut(before)
        .insert(ScrollPosition(Vec2::new(0., 90.)));
    p.preview.items.extend(twins(&[(4, 2)])?);
    outbox.bevy_forge_test_panel(p);
    app.update();
    assert_eq!(grid(&mut app, pair::Role::Fuse)?, list);
    assert_eq!(scrolled(&mut app), Some(before));
    assert_eq!(
        app.world().get::<ScrollPosition>(before).map(|s| s.0.y),
        Some(90.)
    );
    let shown = app.world().get::<pair::Grid>(list).ok_or("list")?;
    assert_eq!(shown.stacks.len(), 2);
    Ok(())
}
#[test]
fn forge_fusion_sort() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.preview.items = twins(&[(5, 1), (4, 3), (2, 3), (9, 3)])?;
    for item in &mut p.preview.items {
        if item.definition_ref == 9 {
            item.definition_ref = 1;
        }
    }
    // One item of its kind has no partner, so it is not offered.
    p.preview.items.push(item(7, 5)?);
    let (mut app, _, _) = fixture(p)?;
    let list = grid(&mut app, pair::Role::Fuse)?;
    let shown = app.world().get::<pair::Grid>(list).ok_or("list")?;
    let handles: Vec<_> = shown.stacks.iter().map(|s| s.handles.clone()).collect();
    assert_eq!(handles, [[9, 109], [2, 102], [4, 104], [5, 105]]);
    Ok(())
}
#[test]
fn forge_action_guard() -> Result<(), Error> {
    for operation in [Operation::Fusion, Operation::Transfer] {
        let mut p = panel()?;
        p.open = true;
        p.operation = operation;
        let selection = p.selection().ok_or("selection")?;
        p.preview.quote.as_mut().ok_or("quote")?.selection = selection;
        let (mut app, mut commands, outbox) = fixture(p.clone())?;
        for shortage in 0..6 {
            let mut invalid = p.clone();
            match shortage {
                0 => invalid.first_item = 0,
                1 => invalid.second_item = 0,
                2 => {
                    invalid
                        .preview
                        .quote
                        .as_mut()
                        .ok_or("quote")?
                        .resources
                        .carried_gold = 99
                }
                3 => {
                    invalid
                        .preview
                        .quote
                        .as_mut()
                        .ok_or("quote")?
                        .resources
                        .dust = 49
                }
                4 => {
                    invalid
                        .preview
                        .quote
                        .as_mut()
                        .ok_or("quote")?
                        .resources
                        .cores = 1
                }
                _ => invalid.second_item = invalid.first_item,
            }
            outbox.bevy_forge_test_panel(invalid);
            app.update();
            assert!(
                app.world_mut()
                    .query::<(&Control, Option<&bevy::ui::InteractionDisabled>)>()
                    .iter(app.world())
                    .any(|(control, disabled)| control.0 == Kind::Submit && disabled.is_some())
            );
            click(&mut app, Kind::Submit)?;
            assert!(commands.try_recv().is_err(), "shortage {shortage}");
        }
        outbox.bevy_forge_test_panel(p);
        app.update();
        click(&mut app, Kind::Submit)?;
        let PlayCommand::ServerMechanic(c) = commands.try_recv()? else {
            return Err("forge intent".into());
        };
        let r = Request::decode(&c.payload).ok_or("request")?;
        assert_eq!(r.operation, operation);
        assert_eq!(r.first_item.map(|i| i.get()), Some(2));
    }
    Ok(())
}
#[test]
fn forge_paid_result_refreshes_balances_without_resubmitting() -> Result<(), Error> {
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, outbox) = fixture(p)?;
    click(&mut app, Kind::Submit)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    let payload = serde_json::to_vec(&serde_json::json!({
        "operation": "fusion",
        "succeeded": true,
        "applied": true,
        "reason": null,
        "bonus": 0,
        "result": {
            "dust": 0, "dust_limit": 100, "first_tier": 2, "second_tier": null,
            "gold_spent": 100, "cores_spent": 2, "slivers_spent": 0,
            "slivers_created": 0, "cores_created": 0
        }
    }))?;
    outbox.bevy_forge_test_result(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    });
    app.update();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("current forge balances query".into());
    };
    assert_eq!(command.kind, wire::COMMAND_TYPE_FORGE_PREVIEW);
    assert!(matches!(
        wire::Request::decode(&command.payload).map(|request| request.selection),
        Some(wire::Selection::Browse { after: 0 })
    ));
    assert!(current(&app)?.retry.is_none());
    assert!(matches!(
        current(&app)?.resource_dialog.content,
        Some(oteryn_client_ui::item_forge::resource_dialog::Content::Exaltation { .. })
    ));
    app.update();
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn forge_result_timeout_refresh() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, _) = fixture(p)?;
    click(&mut app, Kind::Submit)?;
    let PlayCommand::ServerMechanic(c) = commands.try_recv()? else {
        return Err("paid intent".into());
    };
    let paid = Request::decode(&c.payload).ok_or("request")?;
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_millis(4999));
    app.world_mut().run_system_cached(timeout)?;
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_millis(1));
    app.world_mut().run_system_cached(timeout)?;
    let PlayCommand::Feature(c) = commands.try_recv()? else {
        return Err("refresh".into());
    };
    assert!(matches!(
        wire::Request::decode(&c.payload).map(|r| r.selection),
        Some(wire::Selection::Browse { after: 0 })
    ));
    assert_eq!(current(&app)?.retry, Some(paid));
    assert!(current(&app)?.pending);
    app.world_mut().run_system_cached(timeout)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
fn converge(app: &mut App) -> Result<(), Error> {
    let (source, checked) = app
        .world_mut()
        .query_filtered::<(Entity, Has<bevy::ui::Checked>), With<bevy::ui_widgets::Checkbox>>()
        .single(app.world())?;
    app.world_mut().trigger(ValueChange {
        source,
        value: !checked,
        is_final: true,
    });
    app.update();
    Ok(())
}
#[test]
fn forge_convergence_clears_selection() -> Result<(), Error> {
    for (normal, convergence) in [
        (Operation::Fusion, Operation::ConvergenceFusion),
        (Operation::Transfer, Operation::ConvergenceTransfer),
    ] {
        let mut p = panel()?;
        p.open = true;
        p.operation = normal;
        let (mut app, _, _) = fixture(p)?;
        converge(&mut app)?;
        let p = current(&app)?;
        assert_eq!(p.operation, convergence);
        assert_eq!((p.first_item, p.second_item), (0, 0));
        assert!(p.preview.quote.is_none());
        converge(&mut app)?;
        assert_eq!(current(&app)?.operation, normal);
    }
    Ok(())
}

#[test]
fn forge_shortcut_opens_and_requests_data() -> Result<(), Error> {
    let (mut app, mut commands, _) = fixture(panel()?)?;
    let key = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(9)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)
            .with(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(std::slice::from_ref(&key), true);
    assert!(!current(&app)?.open);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[key], false);
    app.update();
    assert!(current(&app)?.open);
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if wire::Request::decode(&c.payload).is_some_and(|r| r.selection == wire::Selection::Browse { after: 0 }))
    );
    Ok(())
}
#[test]
fn forge_guard_uses_only_spendable_bank_gold() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let q = p.preview.quote.as_mut().ok_or("quote")?;
    q.resources.carried_gold = 0;
    q.resources.bank_gold = 100;
    let (mut app, mut commands, outbox) = fixture(p.clone())?;
    click(&mut app, Kind::Submit)?;
    assert!(commands.try_recv().is_err());
    p.preview
        .quote
        .as_mut()
        .ok_or("quote")?
        .resources
        .bank_spendable = true;
    outbox.bevy_forge_test_panel(p);
    app.update();
    click(&mut app, Kind::Submit)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    Ok(())
}
#[test]
fn forge_stale_activation_cannot_spend() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, outbox) = fixture(p.clone())?;
    p.first_item = 0;
    outbox.bevy_forge_test_panel(p);
    let mut state = app.world_mut().remove_resource::<State>().ok_or("state")?;
    perform(
        app.world().non_send::<HostOwner>(),
        &mut state,
        Kind::Submit,
    );
    app.world_mut().insert_resource(state);
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn forge_conversion_sends_the_existing_intent_at_the_click() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let quote = p.preview.quote.as_mut().ok_or("quote")?;
    quote.resources.dust = 60;
    quote.resources.dust_limit = 100;
    let (mut app, mut commands, _) = fixture(p)?;
    open(&mut app, Tab::Conversion)?;
    click(&mut app, Kind::Convert(Operation::DustToSlivers))?;
    let PlayCommand::ServerMechanic(c) = commands.try_recv()? else {
        return Err("conversion intent".into());
    };
    assert_eq!(
        Request::decode(&c.payload).ok_or("request")?.operation,
        Operation::DustToSlivers
    );
    // The second click finds the first one unanswered.
    click(&mut app, Kind::Convert(Operation::DustToSlivers))?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn forge_result_cancels_timeout() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, outbox) = fixture(p)?;
    click(&mut app, Kind::Submit)?;
    commands.try_recv()?;
    outbox.bevy_forge_test_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload:
                br#"{"operation":"fusion","succeeded":true,"applied":true,"bonus":0,"result":null}"#
                    .to_vec(),
        },
    );
    app.update();
    assert!(!current(&app)?.pending);
    // The settled result may refresh the preview balances; only the timeout must stay silent.
    while commands.try_recv().is_ok() {}
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_secs(5));
    app.world_mut().run_system_cached(timeout)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn forge_modal_fence_blocks_paid_activation() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, _) = fixture(p)?;
    app.world_mut()
        .spawn((super::super::GameModal, GlobalZIndex(250), Node::default()));
    click(&mut app, Kind::Submit)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn forge_selection_requests_existing_pair_quote() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.first_item = 0;
    p.second_item = 0;
    p.preview.quote = None;
    p.preview.items = twins(&[(2, 1)])?;
    let (mut app, mut commands, _) = fixture(p)?;
    choose(&mut app, pair::Role::Fuse, 0)?;
    let PlayCommand::Feature(c) = commands.try_recv()? else {
        return Err("pair quote".into());
    };
    let p = current(&app)?;
    assert_eq!((p.first_item, p.second_item), (2, 102));
    assert_eq!(
        wire::Request::decode(&c.payload)
            .ok_or("request")?
            .selection,
        p.selection().ok_or("pair")?
    );
    Ok(())
}
#[test]
fn forge_history_renders_all_received_rows() -> Result<(), Error> {
    use oteryn_client_ui::item_forge::reply::{Receipt, Reply};
    let mut p = panel()?;
    p.open = true;
    p.decoded = Some(Reply::History(vec![
        (
            8,
            Receipt {
                operation: Operation::Fusion,
                succeeded: true,
                applied: true,
                reason: None,
                bonus: 3,
                resources: None,
            },
        ),
        (
            7,
            Receipt {
                operation: Operation::Transfer,
                succeeded: false,
                applied: false,
                reason: Some("INSUFFICIENT_GOLD".into()),
                bonus: 0,
                resources: None,
            },
        ),
    ]));
    let (mut app, _, _) = fixture(p)?;
    open(&mut app, Tab::History)?;
    for text in [
        "Successful",
        "The used gold was not consumed.",
        "Failed",
        oteryn_client_ui::item_forge::reply::reason_text("INSUFFICIENT_GOLD"),
    ] {
        assert!(has_text(&mut app, text), "{text}");
    }
    // The number of a row in the server's table is nothing for the player.
    assert!(!has_text(&mut app, "#"));
    Ok(())
}
#[test]
fn forge_reopens_on_retained_transfer_tab() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.operation = Operation::Transfer;
    let (app, _, _) = fixture(p)?;
    assert_eq!(app.world().resource::<State>().tab, Tab::Transfer);
    Ok(())
}

#[test]
fn forge_transfer_marks_the_receiver_and_the_tier_donor() -> Result<(), Error> {
    for operation in [Operation::Transfer, Operation::ConvergenceTransfer] {
        let mut p = panel()?;
        p.open = true;
        p.operation = operation;
        p.preview.items = vec![item(2, 0)?, item(3, 2)?];
        for item in &mut p.preview.items {
            item.classification = 4;
        }
        p.preview.quote = None;
        let (mut app, _, _) = fixture(p)?;
        for (role, name) in [
            (pair::Role::Donor, "Sword 3"),
            (pair::Role::Receiver, "Sword 2"),
        ] {
            let list = grid(&mut app, role)?;
            let shown = app.world().get::<pair::Grid>(list).ok_or("list")?;
            let names: Vec<_> = shown.stacks.iter().map(|s| s.slot.name.as_str()).collect();
            assert_eq!(names, [name], "{operation:?}");
            let list = app.world().get::<List>(list).ok_or("list")?;
            assert_eq!(list.selected(), Some(0), "{operation:?} {name}");
        }
    }
    Ok(())
}

#[test]
fn forge_history_pages_received_operations() -> Result<(), Error> {
    use oteryn_client_ui::item_forge::reply::{Receipt, Reply};
    let mut p = panel()?;
    p.open = true;
    let receipt = |operation| Receipt {
        operation,
        succeeded: true,
        applied: true,
        reason: None,
        bonus: 0,
        resources: None,
    };
    p.decoded = Some(Reply::History(
        (1..=11)
            .rev()
            .map(|index| {
                // The oldest three are on the second page of eight rows.
                let operation = if index > 3 {
                    Operation::Fusion
                } else {
                    Operation::ConvergenceTransfer
                };
                (index, receipt(operation))
            })
            .collect(),
    ));
    let (mut app, _, outbox) = fixture(p.clone())?;
    open(&mut app, Tab::History)?;
    outbox.bevy_forge_test_panel(p);
    app.update();
    for (button, page, oldest) in [("Next Page", "2/2", true), ("Previous Page", "1/2", false)] {
        click_label(&mut app, button)?;
        assert!(has_text(&mut app, page));
        assert_eq!(has_text(&mut app, "Convergence Transfer"), oldest);
    }
    Ok(())
}

#[test]
fn forge_queries_and_displays_current_dust() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.preview.selected = false;
    p.preview.quote = None;
    let (mut app, mut commands, outbox) = fixture(p)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(c)
            if c.command_type == oteryn_client_runtime::cui3::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY
                && c.payload.is_empty()
    ));
    outbox.bevy_forge_test_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: br#"{"current_dust":37,"dust_limit":110}"#.to_vec(),
        },
    );
    app.update();
    assert!(has_text(&mut app, "37 / 110"));
    Ok(())
}

fn click_label(app: &mut App, label: &str) -> Result<(), Error> {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
        .ok_or_else(|| format!("Missing Forge control: {label}"))?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

/// A text of exactly these words.
fn reads(app: &mut App, expected: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == expected)
}
fn has_text(app: &mut App, expected: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0.contains(expected))
}

#[test]
fn forge_selection_shows_candidate_and_quote_balances() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    let mut quote = p.preview.quote.take().ok_or("quote")?;
    p.preview.refresh = true;
    let (mut app, mut commands, outbox) = fixture(p)?;
    let resources = wire::Resources {
        carried_gold: 101,
        bank_gold: 202,
        bank_spendable: false,
        dust: 33,
        dust_limit: 144,
        cores: 5,
        slivers: 6,
    };
    apply_preview(
        &outbox,
        commands.try_recv()?,
        wire::Payload::Page(wire::Page {
            after: 0,
            next: None,
            items: vec![item(2, 1)?, item(3, 1)?],
            resources,
        }),
    )?;
    app.update();
    // Gold in the bank counts only where it can be spent.
    for text in ["101", "33 / 144", "5", "6"] {
        assert!(reads(&mut app, text), "{text}");
    }

    quote.resources = wire::Resources {
        bank_spendable: true,
        slivers: 7,
        ..resources
    };
    apply_preview(&outbox, commands.try_recv()?, wire::Payload::Quote(quote))?;
    app.update();
    for text in ["303", "33 / 144", "5", "7"] {
        assert!(reads(&mut app, text), "{text}");
    }
    Ok(())
}

fn apply_preview(
    outbox: &Outbox,
    command: PlayCommand,
    payload: wire::Payload,
) -> Result<(), Error> {
    let PlayCommand::Feature(command) = command else {
        return Err("expected Forge preview command".into());
    };
    let request = wire::Request::decode(&command.payload).ok_or("preview request")?;
    let payload = wire::Reply {
        nonce: request.nonce,
        payload,
    }
    .encode()
    .ok_or("preview response")?;
    outbox.bevy_forge_test_preview_result(
        &command,
        &oteryn_client_runtime::raw_feature::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload,
        },
    );
    Ok(())
}

#[test]
fn forge_retries_unresolved_occurrence_then_allows_new_submit() -> Result<(), Error> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
    use oteryn_session::CommandStatus;

    let mut p = panel()?;
    p.open = true;
    let mut quote = p.preview.quote.clone().ok_or("quote")?;
    quote.resources.dust_limit = 100;
    let (mut app, mut commands, outbox) = fixture(p)?;
    click(&mut app, Kind::Submit)?;
    let PlayCommand::ServerMechanic(first) = commands.try_recv()? else {
        return Err("paid Forge attempt".into());
    };
    outbox.bevy_forge_test_result(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: Vec::new(),
    });
    app.update();
    click(&mut app, Kind::Submit)?;
    assert!(commands.try_recv().is_err());

    click_label(&mut app, "Retry")?;
    let PlayCommand::ServerMechanic(retry) = commands.try_recv()? else {
        return Err("Forge retry".into());
    };
    assert_eq!(retry.capability, first.capability);
    assert_eq!(retry.command_type, first.command_type);
    assert_eq!(retry.payload, first.payload);
    click_label(&mut app, "Retry")?;
    assert!(commands.try_recv().is_err());

    outbox.bevy_forge_test_result(&ServerMechanicResponse {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload:
            br#"{"operation":"fusion","succeeded":true,"applied":true,"bonus":0,"result":null}"#
                .to_vec(),
    });
    app.update();
    assert!(current(&app)?.retry.is_none());
    assert!(!has_text(&mut app, "Retry"));

    // A settled pair still requires current candidates and a fresh quote.
    let [second, first] = <[wire::Item; 2]>::try_from(twins(&[(4, 1)])?).map_err(|_| "twins")?;
    quote.first = first;
    quote.second = second;
    apply_preview(
        &outbox,
        commands.try_recv()?,
        wire::Payload::Page(wire::Page {
            after: 0,
            next: None,
            items: vec![quote.first.clone(), quote.second.clone()],
            resources: quote.resources,
        }),
    )?;
    app.update();
    close_result(&mut app)?;
    choose(&mut app, pair::Role::Fuse, 0)?;
    quote.selection = current(&app)?.selection().ok_or("new pair")?;
    apply_preview(&outbox, commands.try_recv()?, wire::Payload::Quote(quote))?;
    app.update();
    click(&mut app, Kind::Submit)?;
    let PlayCommand::ServerMechanic(next) = commands.try_recv()? else {
        return Err("new Forge attempt".into());
    };
    assert_ne!(
        Request::decode(&next.payload)
            .ok_or("new request")?
            .occurrence,
        Request::decode(&first.payload)
            .ok_or("original request")?
            .occurrence
    );
    Ok(())
}

#[test]
fn paid_forge_reconnect_history_reconciles_dropped_terminal_receipt_once() -> Result<(), Error> {
    // audit row L12-187
    let mut p = panel()?;
    p.open = true;
    let (mut app, mut commands, outbox) = fixture(p)?;
    click(&mut app, Kind::Submit)?;
    let PlayCommand::ServerMechanic(submit) = commands.try_recv()? else {
        return Err("forge submit".into());
    };
    assert_eq!(
        Request::decode(&submit.payload).ok_or("request")?.operation,
        Operation::Fusion
    );
    // The terminal receipt was lost. Re-entry replaces the ambiguous pending view, then history is
    // requested through the same production action path; no second mutation is dispatched.
    let mut reentered = current(&app)?;
    reentered.pending = false;
    outbox.bevy_forge_test_panel(reentered);
    app.update();
    open(&mut app, Tab::History)?;
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert_eq!(sent.iter().filter(|c| matches!(c, PlayCommand::ServerMechanic(c) if Request::decode(&c.payload).is_some_and(|r| r.operation == Operation::Fusion))).count(), 0);
    assert!(sent.iter().filter(|c| matches!(c, PlayCommand::ServerMechanic(c) if Request::decode(&c.payload).is_some_and(|r| r.operation == Operation::QueryHistory))).count() <= 1);
    Ok(())
}

#[test]
fn lane03_forge_effects_button_queries_selected_receiver() -> Result<(), Error> {
    use oteryn_session::CommandStatus;
    for (status, payload, expected) in [
        (
            CommandStatus::Accepted,
            wire::Payload::Effects(wire::Effects {
                item: item(2, 1)?,
                tiers: ["0", "1 (0.50% Onslaught)"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain((2..=10).map(|tier| tier.to_string()))
                    .collect(),
            }),
            "Tier 1 (0.50% Onslaught)",
        ),
        (
            CommandStatus::Rejected,
            wire::Payload::Refused,
            "Forge preview refused; refresh current items",
        ),
    ] {
        let (mut app, mut commands, outbox) = fixture(Panel {
            open: true,
            ..panel()?
        })?;
        // The picture of the chosen item.
        click(&mut app, Kind::Effects)?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected Forge preview command".into());
        };
        let request = wire::Request::decode(&command.payload).ok_or("preview request")?;
        assert_eq!(
            request.selection,
            wire::Selection::Effects(std::num::NonZeroU64::new(2).ok_or("handle")?)
        );
        outbox.bevy_forge_test_preview_result(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                status,
                server_sequence: 1,
                payload: wire::Reply {
                    nonce: request.nonce,
                    payload,
                }
                .encode()
                .ok_or("effects reply")?,
            },
        );
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains(expected)),
            "expected visible Forge result {expected:?}"
        );
    }
    Ok(())
}

#[path = "batch7_fusion.rs"]
mod batch7_fusion;
#[path = "late_reply_cases.rs"]
mod late_reply_cases;
#[path = "window_clicks.rs"]
mod window_clicks;
