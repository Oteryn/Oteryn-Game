use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use oteryn_client_ui::depot::{DepotAction, DepotOutcome, DepotReply, Intent};
#[path = "tests/names.rs"]
mod names;
#[path = "tests/player_withdrawal.rs"]
mod player_withdrawal;
type TestResult = Result<(), Box<dyn std::error::Error>>;
/// The caption of the stack of `reply` before the server has named the item.
fn stack(rest: &str) -> String {
    let name = item_facts::label(&item_facts::Names::default(), 9);
    format!("{name} ×3{rest}")
}
fn reply() -> DepotReply {
    DepotReply {
        outcome: DepotOutcome::Opened,
        town: Some(2),
        box_number: 17,
        page: 0,
        total: 33,
        entries: vec![oteryn_client_runtime::depot::DepotEntry {
            ordinal: 81,
            definition: 9,
            count: 3,
        }],
    }
}
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_depot_initialize(true);
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    app.world_mut().non_send_mut::<HostOwner>().route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::new(15)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE
                .with(Modifier::Control)
                .with(Modifier::Shift),
            repeat: false,
        }],
        false,
    );
    app.update();
    Ok((app, commands, outbox))
}
fn control(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, c)| (c.kind == kind).then_some(entity))
        .ok_or_else(|| "missing control".into())
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = control(app, kind)?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
#[test]
fn depot_shortcut_projects_seventeen_boxes_and_pages_confirmed_contents() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let PlayCommand::Depot(initial, None) = commands.try_recv()? else {
        return Err("missing initial browse".into());
    };
    assert_eq!(
        (
            initial.box_number,
            initial.page,
            initial.town,
            initial.action
        ),
        (1, 0, None, DepotAction::Browse)
    );
    assert_eq!(
        app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .filter(|c| matches!(c.kind, Kind::Request(Intent::Browse { page: 0, .. })))
            .count(),
        17
    );
    // Pending requests cannot be duplicated even by a synthetic Activate.
    click(
        &mut app,
        Kind::Request(Intent::Browse {
            box_number: 17,
            page: 0,
        }),
    )?;
    assert!(commands.try_recv().is_err());
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|t| t.0.contains(&stack("")))
    );
    click(
        &mut app,
        Kind::Request(Intent::Browse {
            box_number: 17,
            page: 1,
        }),
    )?;
    let PlayCommand::Depot(next, None) = commands.try_recv()? else {
        return Err("missing next page".into());
    };
    assert_eq!((next.box_number, next.page, next.town), (17, 1, Some(2)));
    let mut last = reply();
    last.page = 1;
    last.entries.clear();
    outbox.bevy_depot_result(Some(last));
    app.update();
    let says = |app: &mut App, words: &str| {
        let world = app.world_mut();
        world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0 == words)
    };
    assert!(says(&mut app, "This page is empty"));
    assert!(!says(&mut app, "This depot box is empty"));
    let next = control(
        &mut app,
        Kind::Request(Intent::Browse {
            box_number: 17,
            page: 2,
        }),
    )?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(next)
            .is_some()
    );
    click(&mut app, Kind::Close)?;
    assert_eq!(
        app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}
#[test]
fn depot_withdraw_uses_displayed_ordinal_and_rejects_changed_snapshot() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    let old = control(&mut app, Kind::Request(Intent::Withdraw(0)))?;
    let mut changed = reply();
    changed.entries[0].ordinal = 82;
    outbox.bevy_depot_result(Some(changed));
    app.world_mut().trigger(Activate { entity: old });
    assert!(commands.try_recv().is_err());
    app.update();
    click(&mut app, Kind::Request(Intent::Withdraw(0)))?;
    let PlayCommand::Depot(withdraw, None) = commands.try_recv()? else {
        return Err("missing withdrawal".into());
    };
    assert_eq!(withdraw.action, DepotAction::Withdraw(82));
    outbox.bevy_depot_result(None);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|t| t.0.contains("refused"))
    );
    assert!(control(&mut app, Kind::Request(Intent::Withdraw(0))).is_err());
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}

#[test]
fn depot_withdraw_rejects_replacement_session_with_the_same_snapshot() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let initial = commands.try_recv()?;
    assert!(matches!(initial, PlayCommand::Depot(..)));
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    let kind = Kind::Request(Intent::Withdraw(0));
    let stale = control(&mut app, kind)?;

    let (replacement, mut replacement_commands, replacement_outbox) = play_channel();
    replacement.use_shared_frontend();
    replacement_outbox.bevy_depot_initialize(true);
    replacement.open_depot();
    let initial = replacement_commands.try_recv()?;
    assert!(matches!(initial, PlayCommand::Depot(..)));
    replacement_outbox.bevy_depot_result(Some(reply()));
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let active = owner.play.as_mut().ok_or("missing depot session")?;
        assert_eq!(active.link.depot_panel(), replacement.depot_panel());
        active.link = replacement;
        owner.enter_character(Some([7; 16]));
    }

    app.world_mut().trigger(Activate { entity: stale });
    assert!(replacement_commands.try_recv().is_err());
    assert!(commands.try_recv().is_err());
    app.update();
    click(&mut app, kind)?;
    let PlayCommand::Depot(withdraw, None) = replacement_commands.try_recv()? else {
        return Err("missing withdrawal from replacement session".into());
    };
    assert_eq!(withdraw.action, DepotAction::Withdraw(81));
    Ok(())
}

/// Tibia Global's Manual Sort Mode (Shift+S, capability 510) in the depot: the deposit button
/// holds the item, and the clicked box row sends the deposit with that row's box slot.
#[test]
fn manual_sort_mode_deposits_at_the_clicked_depot_row_slot() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    crate::play::PlayLink::bevy_manual_sort_fixture(&outbox, true);
    let handle = std::num::NonZeroU64::MIN;
    let mut items = oteryn_client_runtime::depot::Items::default();
    items.inventory.main_backpack = Some(oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    });
    outbox.bevy_depot_items(items);
    let mut page = reply();
    page.page = 1;
    outbox.bevy_depot_result(Some(page));
    app.update();
    // Without the mode a deposit goes out at once, at the first slot.
    click(&mut app, Kind::Request(Intent::Deposit(handle)))?;
    let PlayCommand::Depot(plain, None) = commands.try_recv()? else {
        return Err("missing plain deposit".into());
    };
    assert_eq!(plain.action, DepotAction::Deposit(handle));
    let mut page = reply();
    page.page = 1;
    outbox.bevy_depot_result(Some(page));
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.toggle_container_manual_sort());
    app.update();
    click(&mut app, Kind::Request(Intent::Deposit(handle)))?;
    assert!(commands.try_recv().is_err());
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|t| t.0.contains(&stack(" — place here")))
    );
    click(&mut app, Kind::Request(Intent::Withdraw(0)))?;
    let PlayCommand::Depot(slotted, Some(slot)) = commands.try_recv()? else {
        return Err("missing slotted deposit".into());
    };
    assert_eq!(
        (slotted.action, slotted.page, slot),
        (DepotAction::Deposit(handle), 1, 32)
    );
    Ok(())
}

/// Turning Manual Sort Mode off (Shift+S, the same toggle as the sort menu's checkbox) drops a
/// held deposit: the rows offer withdrawal again and no row still says "place here".
#[test]
fn turning_manual_sort_off_drops_the_held_depot_deposit() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    crate::play::PlayLink::bevy_manual_sort_fixture(&outbox, true);
    let handle = std::num::NonZeroU64::MIN;
    let mut items = oteryn_client_runtime::depot::Items::default();
    items.inventory.main_backpack = Some(oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    });
    outbox.bevy_depot_items(items);
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    let toggle = |app: &App| -> Result<bool, Box<dyn std::error::Error>> {
        Ok(app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .utility_action(crate::play::UtilityAction::ToggleManualSortMode))
    };
    let rows = |app: &mut App, caption: &str| {
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|t| t.0.contains(caption))
    };
    assert!(toggle(&app)?);
    app.update();
    click(&mut app, Kind::Request(Intent::Deposit(handle)))?;
    assert!(commands.try_recv().is_err());
    app.update();
    assert!(rows(&mut app, &stack(" — place here")));
    assert!(toggle(&app)?);
    app.update();
    assert!(
        !rows(&mut app, "place here"),
        "no held deposit after the mode is off"
    );
    assert!(rows(&mut app, &stack(" — withdraw stack")));
    assert!(toggle(&app)?);
    app.update();
    click(&mut app, Kind::Request(Intent::Deposit(handle)))?;
    let mut far = reply();
    far.page = 16;
    far.total = 513;
    outbox.bevy_depot_result(Some(far));
    app.update();
    assert!(!rows(&mut app, "place here"));
    outbox.bevy_depot_items(Default::default());
    app.update();
    assert!(rows(&mut app, &stack(" — withdraw stack")));
    click(&mut app, Kind::Request(Intent::Withdraw(0)))?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Depot(intent, None) if matches!(intent.action, DepotAction::Withdraw(_)))
    );
    Ok(())
}

#[test]
fn depot_opens_another_town_and_keeps_it_when_paging() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    outbox.bevy_depot_cross_town();
    outbox.bevy_depot_result(Some(reply()));
    app.update();

    let field = app
        .world_mut()
        .query_filtered::<Entity, With<bevy::text::EditableText>>()
        .iter(app.world())
        .next()
        .ok_or("missing depot town field")?;
    app.world_mut()
        .entity_mut(field)
        .insert(bevy::text::EditableText::new("3"));
    let button = app
        .world_mut()
        .query::<(Entity, &Children, &Control)>()
        .iter(app.world())
        .find_map(|(entity, children, _)| {
            children
                .iter()
                .any(|child| {
                    app.world()
                        .get::<Text>(child)
                        .is_some_and(|text| text.0 == "Open town")
                })
                .then_some(entity)
        })
        .ok_or("missing Open town button")?;
    app.world_mut().trigger(Activate { entity: button });
    use oteryn_protocol_oteryn::depot::{
        CAPABILITY_CROSS_TOWN_DEPOT_V1, CAPABILITY_DEPOT_V1, COMMAND_TYPE_DEPOT_INTENT,
        decode_depot_request,
    };
    let request = |command| -> Result<oteryn_session::DepotRequest, Box<dyn std::error::Error>> {
        let PlayCommand::Feature(command) = command else {
            return Err("missing explicit depot request".into());
        };
        assert_eq!(
            (command.capability, command.kind),
            (CAPABILITY_DEPOT_V1, COMMAND_TYPE_DEPOT_INTENT)
        );
        Ok(
            decode_depot_request(&command.payload, &[CAPABILITY_CROSS_TOWN_DEPOT_V1])
                .map_err(|error| format!("{error:?}"))?,
        )
    };
    let open = request(commands.try_recv()?)?;
    assert!(open.cross_town);
    assert_eq!(
        (open.intent.town, open.intent.box_number, open.intent.page),
        (Some(3), 17, 0)
    );
    let mut remote = reply();
    remote.town = Some(3);
    outbox.bevy_depot_result(Some(remote));
    app.update();
    click(
        &mut app,
        Kind::Request(Intent::Browse {
            box_number: 17,
            page: 1,
        }),
    )?;
    let next = request(commands.try_recv()?)?;
    assert!(next.cross_town);
    assert_eq!((next.intent.town, next.intent.page), (Some(3), 1));
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    click(&mut app, Kind::Request(Intent::BrowseLocal))?;
    let PlayCommand::Depot(local, None) = commands.try_recv()? else {
        return Err("missing local browse".into());
    };
    assert_eq!(local.town, None);
    Ok(())
}

#[test]
fn depot_inbox_button_sends_the_received_mail_container_command() -> TestResult {
    use oteryn_session::container_tree::{
        CAPABILITY_INBOX_CONTAINER_V1, COMMAND_TYPE_INBOX_CONTAINER_OPEN,
    };
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    outbox.bevy_depot_inbox();
    outbox.bevy_depot_result(Some(reply()));
    app.update();

    let button = app
        .world_mut()
        .query::<(Entity, &Children, &Control)>()
        .iter(app.world())
        .find_map(|(entity, children, _)| {
            children
                .iter()
                .any(|child| {
                    app.world()
                        .get::<Text>(child)
                        .is_some_and(|text| text.0 == "Inbox")
                })
                .then_some(entity)
        })
        .ok_or("missing depot Inbox button")?;
    app.world_mut().trigger(Activate { entity: button });
    let PlayCommand::Feature(open) = commands.try_recv()? else {
        return Err("missing Inbox open command".into());
    };
    assert_eq!(open.capability, CAPABILITY_INBOX_CONTAINER_V1);
    assert_eq!(open.kind, COMMAND_TYPE_INBOX_CONTAINER_OPEN);
    assert!(open.payload.is_empty());
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn depot_picker_only_offers_towns_with_shipped_depot_bindings() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    outbox.bevy_depot_cross_town();
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    let offered: std::collections::BTreeSet<_> = app
        .world_mut()
        .query::<&Control>()
        .iter(app.world())
        .filter_map(|control| match control.kind {
            Kind::Request(oteryn_client_ui::depot::Intent::BrowseTown(Some(town))) => Some(town),
            _ => None,
        })
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bound = oteryn_client_assets::world::depot_town_ids(&root)?;
    assert!(offered.contains(&6));
    assert!(offered.is_subset(&bound));
    Ok(())
}

#[test]
fn a_rebuild_keeps_the_typed_town_and_the_scroll_offsets() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    outbox.bevy_depot_cross_town();
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    let field = app
        .world_mut()
        .query_filtered::<Entity, With<TownField>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new("4"));
    let mut areas = 0;
    for mut scroll in app
        .world_mut()
        .query_filtered::<&mut ScrollPosition, With<bevy::ui_widgets::ScrollArea>>()
        .iter_mut(app.world_mut())
    {
        scroll.0.y = 12.;
        areas += 1;
    }
    // Not box 17: "Previous" on its first page is a disabled button with the same request.
    click(
        &mut app,
        Kind::Request(Intent::Browse {
            box_number: 1,
            page: 0,
        }),
    )?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Depot(..)));
    app.update();
    let (rebuilt, text) = app
        .world_mut()
        .query_filtered::<(Entity, &EditableText), With<TownField>>()
        .single(app.world())?;
    assert_ne!(rebuilt, field, "the dialog was rebuilt");
    assert_eq!(text.value().to_string(), "4");
    let offsets: Vec<f32> = app
        .world_mut()
        .query_filtered::<&ScrollPosition, With<bevy::ui_widgets::ScrollArea>>()
        .iter(app.world())
        .map(|scroll| scroll.0.y)
        .collect();
    assert!(areas >= 3, "the dialog has its lists");
    assert_eq!(offsets, vec![12.; areas]);
    Ok(())
}

#[test]
fn closing_the_depot_drops_a_deposit_that_waits_for_its_slot() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    crate::play::PlayLink::bevy_manual_sort_fixture(&outbox, true);
    let handle = std::num::NonZeroU64::MIN;
    let mut items = oteryn_client_runtime::depot::Items::default();
    items.inventory.main_backpack = Some(oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    });
    outbox.bevy_depot_items(items);
    outbox.bevy_depot_result(Some(reply()));
    fn link(app: &App) -> Result<&crate::play::PlayLink, &'static str> {
        let play = app.world().non_send::<HostOwner>().play.as_ref();
        Ok(&play.ok_or("play")?.link)
    }
    assert!(link(&app)?.toggle_container_manual_sort());
    app.update();
    click(&mut app, Kind::Request(Intent::Deposit(handle)))?;
    assert!(commands.try_recv().is_err());
    click(&mut app, Kind::Close)?;
    link(&app)?.open_depot();
    outbox.bevy_depot_result(Some(reply()));
    while commands.try_recv().is_ok() {}
    app.update();
    click(&mut app, Kind::Request(Intent::Withdraw(0)))?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Depot(intent, None) if matches!(intent.action, DepotAction::Withdraw(_))),
        "the row takes its stack out again"
    );
    Ok(())
}
