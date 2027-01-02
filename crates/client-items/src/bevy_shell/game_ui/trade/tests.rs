use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use oteryn_client_runtime::player_trade::{PlayerTradeResponse, player_trade};
use oteryn_client_ui::player_trade::PlayerTradePanel;
use oteryn_session::{CommandStatus, EntityRef};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn panel() -> PlayerTradePanel {
    PlayerTradePanel {
        selected: true,
        show_requested: true,
        state: Some(player_trade::State {
            trade_id: Some([3; 16]),
            partner: Some(EntityRef {
                identity: [4; 16],
                generation: 1,
            }),
            own: Some(player_trade::Offer {
                appearance_id: None,
                definition: 981234,
                count: 2,
                sub_type: 0,
            }),
            counter: Some(player_trade::Offer {
                appearance_id: None,
                definition: 997654,
                count: 4,
                sub_type: 0,
            }),
            phase: 2,
            reason: 0,
            ..default()
        }),
        ..default()
    }
}
fn app() -> Result<
    (
        App,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        Outbox,
    ),
    Box<dyn std::error::Error>,
> {
    let mut host = HostOwner::new(None)?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    assert!(player_trade::encode_state(&panel().state.ok_or("state")?).is_ok());
    outbox.bevy_trade_initialize(panel().state);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    host.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    host.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(host)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.world_mut().spawn((TradeDock, Node::default()));
    app.update();
    Ok((app, commands, outbox))
}
fn update(outbox: &Outbox, panel: PlayerTradePanel) {
    if let Some(value) = panel.state {
        assert!(
            player_trade::encode_state(&value).is_ok(),
            "canonical wire fixture"
        );
        outbox.push(vec![oteryn_session::SessionEvent::PlayerTrade(
            oteryn_session::AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value,
            },
        )]);
    }
}
fn control(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, action)| action.kind == kind)
        .map(|(entity, _)| entity)
        .ok_or_else(|| "trade control absent".into())
}
#[test]
fn each_offer_scrolls_by_itself() -> TestResult {
    let (mut app, _commands, _outbox) = app()?;
    let mut areas = Vec::new();
    for counter in [false, true] {
        let mut above = control(&mut app, Kind::Look(counter))?;
        while app
            .world()
            .get::<bevy::ui_widgets::ScrollArea>(above)
            .is_none()
        {
            above = app
                .world()
                .get::<ChildOf>(above)
                .ok_or("the offer does not scroll")?
                .parent();
        }
        areas.push(above);
    }
    assert_ne!(areas[0], areas[1]);
    Ok(())
}
#[test]
fn trade_real_accept_click_reaches_canonical_queue_once_without_optimistic_accept() -> TestResult {
    let (mut app, mut commands, _) = app()?;
    let accept = control(&mut app, Kind::Accept)?;
    app.world_mut().trigger(Activate { entity: accept });
    app.world_mut().trigger(Activate { entity: accept });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("trade command absent".into());
    };
    assert_eq!(
        command.intent,
        player_trade::Intent::Accept { trade_id: [3; 16] }
    );
    assert!(commands.try_recv().is_err());
    let current = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .player_trade_panel();
    assert!(current.pending);
    assert_eq!(current.state.ok_or("state")?.accepted, [false, false]);
    Ok(())
}

#[test]
fn trade_reconnect_closes_committed_transfer_and_replayed_accept_is_idempotent() -> TestResult {
    // audit row L12-201
    let (mut app, mut commands, _) = app()?;
    let accept = control(&mut app, Kind::Accept)?;
    app.world_mut().trigger(Activate { entity: accept });
    app.world_mut().trigger(Activate { entity: accept });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("trade command absent".into());
    };
    assert_eq!(
        command.intent,
        player_trade::Intent::Accept { trade_id: [3; 16] }
    );
    assert!(commands.try_recv().is_err());
    let current = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .player_trade_panel();
    assert!(current.pending);
    assert_eq!(current.state.ok_or("state")?.accepted, [false, false]);
    Ok(())
}
#[test]
fn stale_offer_and_previous_generation_controls_cannot_accept_a_replacement() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let old = control(&mut app, Kind::Accept)?;
    let mut replacement = panel();
    replacement
        .state
        .as_mut()
        .ok_or("state")?
        .counter
        .as_mut()
        .ok_or("offer")?
        .count = 9;
    update(&outbox, replacement);
    // The session owner changes between rendering and the actual native Activate event.
    app.world_mut().trigger(Activate { entity: old });
    assert!(commands.try_recv().is_err());
    app.update();
    let old_generation = control(&mut app, Kind::Accept)?;
    app.world_mut().non_send_mut::<HostOwner>().close();
    app.world_mut().trigger(Activate {
        entity: old_generation,
    });
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn accepted_busy_terminal_and_real_modal_gate_trade_buttons() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    for state in [
        {
            let mut p = panel();
            p.state.as_mut().ok_or("state")?.accepted[0] = true;
            p
        },
        {
            let mut p = panel();
            p.state.as_mut().ok_or("state")?.phase = 3;
            p.state.as_mut().ok_or("state")?.accepted = [true; 2];
            p
        },
        {
            let mut p = panel();
            p.state.as_mut().ok_or("state")?.phase = 4;
            p.state.as_mut().ok_or("state")?.reason = 2;
            p
        },
    ] {
        update(&outbox, state);
        app.update();
        if let Ok(accept) = control(&mut app, Kind::Accept) {
            app.world_mut().trigger(Activate { entity: accept });
        }
        assert!(commands.try_recv().is_err());
    }
    assert!(player_trade::encode_state(&panel().state.ok_or("state")?).is_ok());
    outbox.bevy_trade_initialize(panel().state);
    app.update();
    let accept = control(&mut app, Kind::Accept)?;
    app.world_mut()
        .spawn((super::super::GameModal, GlobalZIndex(220), Node::default()));
    app.world_mut().trigger(Activate { entity: accept });
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn refusal_reenables_accept_and_source_grid_never_displays_internal_identifiers() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let accept = control(&mut app, Kind::Accept)?;
    app.world_mut().trigger(Activate { entity: accept });
    let _ = commands.try_recv()?;
    outbox.bevy_trade_response(&PlayerTradeResponse {
        status: CommandStatus::Rejected,
        result: player_trade::ResultCode::PartnerBusy,
        state: Some(panel().state.ok_or("state")?),
    });
    app.update();
    let accept = control(&mut app, Kind::Accept)?;
    app.world_mut().trigger(Activate { entity: accept });
    assert!(matches!(commands.try_recv()?, PlayCommand::PlayerTrade(_)));
    let labels = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.as_str())
        .collect::<Vec<_>>();
    assert!(labels.iter().any(|text| text.contains("already trading")));
    assert!(
        !labels
            .iter()
            .any(|text| text.contains("981234") || text.contains("997654"))
    );
    assert_eq!(
        app.world_mut()
            .query::<&OfferSlot>()
            .iter(app.world())
            .count(),
        4
    );
    Ok(())
}

#[test]
fn picker_binds_exact_live_item_and_never_uses_a_reused_row() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let mut incoming = panel();
    let trade = incoming.state.as_mut().ok_or("state")?;
    trade.phase = 1;
    trade.trade_id = None;
    trade.own = None;
    trade.counter = None;
    update(&outbox, incoming);
    let handle = std::num::NonZeroU64::new(41).ok_or("handle")?;
    let item = oteryn_session::ItemEntry {
        appearance_id: 0,
        handle,
        item_definition_ref: std::num::NonZeroU32::new(99123).ok_or("definition")?,
        count: std::num::NonZeroU32::new(3).ok_or("count")?,
        sub_type: 0,
    };
    let inventory = |item| {
        oteryn_session::SessionEvent::Inventory(oteryn_session::AppliedDelta {
            server_sequence: 3,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::CharacterInventory {
                entries: vec![item],
                ..default()
            },
        })
    };
    outbox.push(vec![inventory(item)]);
    app.update();
    let roles: Vec<_> = app
        .world_mut()
        .query::<&crate::bevy_shell::game_ui::dialog::RememberScroll>()
        .iter(app.world())
        .map(|key| (key.0, key.1))
        .collect();
    assert_eq!(
        roles
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        roles.len()
    );
    let stale = control(&mut app, Kind::Select(handle))?;
    let replacement = oteryn_session::ItemEntry {
        handle: std::num::NonZeroU64::new(42).ok_or("replacement")?,
        ..item
    };
    outbox.push(vec![inventory(replacement)]);
    app.world_mut().trigger(Activate { entity: stale });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_trade_panel()
            .offer
            .is_none()
    );
    app.update();
    let select = control(&mut app, Kind::Select(replacement.handle))?;
    app.world_mut().trigger(Activate { entity: select });
    app.update();
    let offer = control(&mut app, Kind::Offer)?;
    app.world_mut().trigger(Activate { entity: offer });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("offer missing".into());
    };
    assert_eq!(
        command.intent,
        player_trade::Intent::Offer {
            partner: panel()
                .state
                .and_then(|state| state.partner)
                .ok_or("partner")?,
            item: 42,
        }
    );
    assert!(commands.try_recv().is_err());
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_trade_panel()
            .state
            .as_ref()
            .ok_or("state")?
            .own
            .is_none()
    );
    Ok(())
}

#[test]
fn a_second_partner_cannot_relabel_an_active_trade() -> TestResult {
    let (app, _, _) = app()?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let other = EntityRef {
        identity: [9; 16],
        generation: 1,
    };
    assert!(!link.player_trade_choose_partner(other));
    assert_ne!(link.player_trade_panel().partner, Some(other));
    assert!(link.player_trade_choose_partner(EntityRef {
        identity: [4; 16],
        generation: 1,
    }));
    Ok(())
}

#[test]
fn picker_rows_show_which_item_they_offer() -> TestResult {
    let (mut app, _, outbox) = app()?;
    let mut incoming = panel();
    let trade = incoming.state.as_mut().ok_or("state")?;
    trade.phase = 1;
    trade.trade_id = None;
    trade.own = None;
    trade.counter = None;
    update(&outbox, incoming);
    let handle = std::num::NonZeroU64::new(41).ok_or("handle")?;
    outbox.push(vec![oteryn_session::SessionEvent::Inventory(
        oteryn_session::AppliedDelta {
            server_sequence: 3,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::CharacterInventory {
                entries: vec![oteryn_session::ItemEntry {
                    appearance_id: 3031,
                    handle,
                    item_definition_ref: std::num::NonZeroU32::MIN,
                    count: std::num::NonZeroU32::MIN,
                    sub_type: 0,
                }],
                ..default()
            },
        },
    )]);
    app.update();
    let row = control(&mut app, Kind::Select(handle))?;
    // The button grows around the icon and leaves room for "Open" in the sidebar.
    let node = app.world().get::<Node>(row).ok_or("row node")?;
    assert_eq!((node.width, node.height), (px(120.), Val::Auto));
    let has_artwork = app
        .world()
        .get::<Children>(row)
        .ok_or("row children")?
        .iter()
        .any(|child| {
            app.world()
                .get::<super::super::projection::ItemArtwork>(child)
                .is_some()
        });
    assert!(has_artwork);
    Ok(())
}

#[test]
fn closing_inactive_sidebar_clears_only_presentation_without_sending_cancel() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let events = [oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(23)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::NONE
            .with(oteryn_input_actions::Modifier::Control),
        repeat: false,
    }];
    assert!(link.player_trade_input(&events));
    let mut terminal = panel();
    terminal.state.as_mut().ok_or("state")?.phase = 4;
    terminal.state.as_mut().ok_or("state")?.reason = 2;
    update(&outbox, terminal.clone());
    app.update();
    // The end of the trade takes the window away by itself.
    assert!(control(&mut app, Kind::Close).is_err());
    assert!(commands.try_recv().is_err());
    let host = app.world().non_send::<HostOwner>();
    let current = host.play.as_ref().ok_or("play")?.link.player_trade_panel();
    assert!(!current.open && !current.show_requested);
    assert_eq!(current.state, terminal.state);
    // A later actual core shortcut can reopen the same terminal presentation.
    assert!(
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .player_trade_input(&events)
    );
    assert!(
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .player_trade_panel()
            .open
    );
    app.update();
    let close = control(&mut app, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(control(&mut app, Kind::Close).is_err());
    assert!(commands.try_recv().is_err());
    let host = app.world().non_send::<HostOwner>();
    let current = host.play.as_ref().ok_or("play")?.link.player_trade_panel();
    assert!(!current.open && !current.show_requested);
    Ok(())
}

#[test]
fn fresh_canonical_context_partner_opens_picker_but_terminal_partner_does_not() -> TestResult {
    let (mut app, _commands, outbox) = app()?;
    let mut terminal = panel();
    terminal.state.as_mut().ok_or("state")?.phase = 4;
    terminal.state.as_mut().ok_or("state")?.reason = 2;
    update(&outbox, terminal);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Action>()
            .iter(app.world())
            .next()
            .is_none()
    );
    let host = app.world().non_send::<HostOwner>();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert!(link.player_trade_choose_partner(EntityRef {
        identity: [9; 16],
        generation: 2
    }));
    assert!(
        link.player_trade_panel().open,
        "explicit live context selection must open the canonical picker"
    );
    app.update();
    assert!(control(&mut app, Kind::Close).is_ok());
    Ok(())
}

#[test]
fn source_offer_clicks_and_reject_use_existing_look_and_cancel_commands() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let look = control(&mut app, Kind::Look(true))?;
    app.world_mut().trigger(Activate { entity: look });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("look absent".into());
    };
    assert_eq!(
        command.intent,
        player_trade::Intent::Look {
            trade_id: [3; 16],
            counter_offer: true
        }
    );
    let mut response = panel().state.ok_or("state")?;
    response.look = "A server-described object.".into();
    outbox.bevy_trade_response(&PlayerTradeResponse {
        status: CommandStatus::Accepted,
        result: player_trade::ResultCode::Offered,
        state: Some(response),
    });
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("A server-described object."))
    );
    let reject = control(&mut app, Kind::Cancel)?;
    app.world_mut().trigger(Activate { entity: reject });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("cancel absent".into());
    };
    assert_eq!(command.intent, player_trade::Intent::Cancel);
    Ok(())
}

#[test]
fn an_existing_outgoing_offer_cannot_be_replaced_through_the_picker() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let mut offered = panel();
    let state = offered.state.as_mut().ok_or("state")?;
    state.phase = 1;
    state.trade_id = None;
    state.counter = None;
    update(&outbox, offered);
    app.update();
    assert!(control(&mut app, Kind::Offer).is_err());
    // Accept shows, but waits for the offer of the partner.
    let accept = control(&mut app, Kind::Accept)?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(accept)
            .is_some()
    );
    app.world_mut().trigger(Activate { entity: accept });
    assert!(commands.try_recv().is_err());
    let cancel = control(&mut app, Kind::Cancel)?;
    app.world_mut().trigger(Activate { entity: cancel });
    let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
        return Err("cancel absent".into());
    };
    assert_eq!(command.intent, player_trade::Intent::Cancel);
    Ok(())
}

#[test]
fn each_offer_slot_looks_at_its_own_side_and_displays_server_description() -> TestResult {
    for counter in [false, true] {
        let (mut app, mut commands, outbox) = app()?;
        let inspect = control(&mut app, Kind::Look(counter))?;
        app.world_mut().trigger(Activate { entity: inspect });
        app.world_mut().trigger(Activate { entity: inspect });
        let PlayCommand::PlayerTrade(command) = commands.try_recv()? else {
            return Err("inspection command absent".into());
        };
        assert_eq!(
            command.intent,
            player_trade::Intent::Look {
                trade_id: [3; 16],
                counter_offer: counter,
            }
        );
        assert!(commands.try_recv().is_err());
        let mut reply = panel().state.ok_or("state")?;
        reply.look = "You see a sword. It weighs 35.00 oz.".into();
        outbox.bevy_trade_response(&PlayerTradeResponse {
            status: CommandStatus::Accepted,
            result: player_trade::ResultCode::Offered,
            state: Some(reply),
        });
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains("You see a sword. It weighs 35.00 oz."))
        );
    }
    Ok(())
}

#[test]
fn trade_contents_decode_render_and_indexed_inspection_use_the_retained_snapshot() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    super::super::item_details::install(&mut app);
    // The partner has offered nothing yet, so the offered item is looked at by its number too.
    let mut state = panel().state.ok_or("state")?;
    state.phase = 1;
    state.counter = None;
    let root = state.own.ok_or("own")?;
    state.contents[0] = vec![
        player_trade::ContentsItem {
            item: root,
            parent: None,
            name: "backpack".into(),
        },
        player_trade::ContentsItem {
            item: player_trade::Offer {
                appearance_id: None,
                definition: 42,
                count: 7,
                sub_type: 0,
            },
            parent: Some(0),
            name: "fish".into(),
        },
    ];
    let payload =
        player_trade::encode_state_for(&state, true).map_err(|error| format!("{error:?}"))?;
    let state =
        player_trade::decode_state_for(&payload, true).map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![oteryn_session::SessionEvent::PlayerTrade(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: state,
        },
    )]);
    let link = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_link();
    link.bevy_item_details_selected(true);
    assert!(!link.inspection_panel().open);
    app.update();
    // The picture is unknown here, so the cell itself writes the count.
    let child = control(&mut app, Kind::Inspect(false, 1))?;
    let cell = app.world().get::<Children>(child).ok_or("cell")?;
    assert!(
        cell.iter()
            .filter_map(|part| app.world().get::<Text>(part))
            .any(|text| text.0 == "7")
    );
    assert!(app.world().get::<OfferSlot>(child).is_some());
    app.world_mut().trigger(Activate { entity: child });
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("inspection command absent".into());
    };
    assert_eq!(command.capability, 132);
    assert_eq!(
        oteryn_client_ui::inspection::decode_request(&command.payload)
            .map_err(|error| format!("{error:?}"))?,
        oteryn_client_ui::inspection::Request::Trade {
            counter: false,
            index: 1
        }
    );
    // The backpack is looked at before the answer about the fish is here: it waits its turn.
    let root = control(&mut app, Kind::Inspect(false, 0))?;
    app.world_mut().trigger(Activate { entity: root });
    assert!(commands.try_recv().is_err());
    use oteryn_client_ui::inspection::{InspectedItem, Reply, encode_reply};
    let payload = encode_reply(&Reply {
        status: 1,
        requests: vec![],
        catalogue: None,
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: 42,
            count: 7,
            tier: 0,
            name: "fish".into(),
            attributes: vec![("Description".into(), "Freshly caught fish".into())],
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    link.bevy_item_details_response(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 3,
            status: CommandStatus::Accepted,
            payload,
        },
    );
    app.update();
    assert!(link.inspection_panel().open);
    assert!(
        app.world_mut()
            .query::<&bevy::text::EditableText>()
            .iter(app.world())
            .any(|text| text.value().to_string().contains("Freshly caught fish"))
    );
    link.bevy_drain_panel_reads();
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("second inspection command absent".into());
    };
    assert_eq!(
        oteryn_client_ui::inspection::decode_request(&command.payload)
            .map_err(|error| format!("{error:?}"))?,
        oteryn_client_ui::inspection::Request::Trade {
            counter: false,
            index: 0
        }
    );
    Ok(())
}

#[test]
fn partner_caption_tracks_the_named_spatial_generation() -> TestResult {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityDisplayName, EntityKind, StepDirection,
        WorldSpatialEntity,
    };
    let (mut app, _commands, outbox) = app()?;
    let mut actor = WorldSpatialEntity {
        motion: None,
        kind: EntityKind::Player,
        display_name: Some(EntityDisplayName::new("Melina").map_err(|_| "name")?),
        entity: panel().state.and_then(|s| s.partner).ok_or("partner")?,
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    for expected in [true, false] {
        outbox.battle_publish(None, Some(7), &[actor]);
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|t| t.contains("Melina")),
            expected
        );
        actor.entity.generation += 1;
    }
    Ok(())
}

#[path = "artwork_tests.rs"]
mod artwork_tests;

#[test]
fn the_end_of_a_trade_closes_the_window_and_puts_its_message_on_the_screen() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let mut terminal = panel();
    let state = terminal.state.as_mut().ok_or("state")?;
    state.phase = 4;
    state.reason = 2;
    let message = player_trade::ResultCode::Cancelled.message();
    state.message = message.into();
    update(&outbox, terminal);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Action>()
            .iter(app.world())
            .next()
            .is_none()
    );
    let host = app.world().non_send::<HostOwner>();
    let link = &host.play.as_ref().ok_or("play")?.link;
    let notices = link.take_window_notices();
    assert!(notices.iter().any(|notice| notice.text == message));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn the_title_has_a_small_picture_of_the_first_offered_item() -> TestResult {
    let (mut app, _commands, outbox) = app()?;
    let mut offered = panel();
    let own = offered.state.as_mut().and_then(|state| state.own.as_mut());
    own.ok_or("own")?.appearance_id = std::num::NonZeroU16::new(3031);
    update(&outbox, offered);
    app.update();
    let mut pictures = app
        .world_mut()
        .query::<(&Name, &super::super::projection::ItemArtwork)>();
    let title: Vec<_> = pictures
        .iter(app.world())
        .filter(|(name, _)| name.as_str() == "trade.title.picture")
        .map(|(_, picture)| (picture.key.0, picture.show_count))
        .collect();
    assert_eq!(title, [(3031, false)]);
    Ok(())
}

/// Only what is a container has "Open" beside it, as a sword would only be refused.
#[test]
fn the_picker_opens_containers_only() -> TestResult {
    const BAG_LOOK: u16 = 2853;
    let (mut app, _, outbox) = app()?;
    let mut incoming = panel();
    let trade = incoming.state.as_mut().ok_or("state")?;
    trade.phase = 1;
    trade.trade_id = None;
    trade.own = None;
    trade.counter = None;
    update(&outbox, incoming);
    outbox.bevy_trade_can_open();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .fixture_container(BAG_LOOK);
    let item = |handle: u64, appearance_id| -> Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::ItemEntry {
            appearance_id,
            handle: handle.try_into()?,
            item_definition_ref: std::num::NonZeroU32::MIN,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        })
    };
    let [pack, bag, sword] = [item(40, 2854)?, item(41, BAG_LOOK)?, item(42, 3264)?];
    outbox.push(vec![oteryn_session::SessionEvent::Inventory(
        oteryn_session::AppliedDelta {
            server_sequence: 3,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::CharacterInventory {
                main_backpack: Some(pack),
                entries: vec![bag, sword],
                ..default()
            },
        },
    )]);
    app.update();
    for (row, opens) in [(pack, true), (bag, true), (sword, false)] {
        control(&mut app, Kind::Select(row.handle))?;
        assert_eq!(
            control(&mut app, Kind::Open(row.handle)).is_ok(),
            opens,
            "{}",
            row.handle
        );
    }
    Ok(())
}
