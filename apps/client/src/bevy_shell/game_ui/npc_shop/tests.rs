use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, EntityRef, SessionEvent, npc_service};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
fn fixture() -> std::result::Result<
    (
        HostOwner,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        crate::play::Outbox,
    ),
    Box<dyn std::error::Error>,
> {
    let mut host = HostOwner::new(None)?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_npc_shop_supported();
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    host.phase = crate::bevy_shell::owner::Phase::Playing;
    publish(&outbox, 7, 12);
    Ok((host, commands, outbox))
}
fn publish(outbox: &crate::play::Outbox, revision: u64, price: u32) {
    outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
        server_sequence: revision,
        base_revision: 0,
        new_revision: revision,
        value: npc_service::NpcTradeWindow {
            details: Vec::new(),
            open: Some((
                EntityRef {
                    identity: [9; 16],
                    generation: 2,
                },
                revision,
            )),
            offers: vec![npc_service::NpcOffer {
                item_definition_ref: 42,
                side: NpcTradeSide::Buy,
                count: 3,
                unit_price: price,
            }],
        },
    })]);
}
#[test]
fn idle_shop_frame_skips_catalogue_formatting() -> Result {
    test_large_buy_catalogue(None, "", 1024)
}

#[test]
fn regression_unrelated_inventory_delta_keeps_buy_offer_entities() -> Result {
    test_large_buy_catalogue(Some(1025), "", 1024)
}

#[test]
fn regression_hidden_offer_inventory_delta_keeps_search_results() -> Result {
    test_large_buy_catalogue(Some(1), "item #1024", 1)
}

#[test]
fn regression_carried_search_rebuild_filters_catalogue_once() -> Result {
    test_large_buy_catalogue(Some(1), "carried 0", 1024)
}

fn test_large_buy_catalogue(
    inventory_item: Option<u32>,
    query: &str,
    initial_rows: usize,
) -> Result {
    use std::hint::black_box;
    let (host, _, outbox) = fixture()?;
    let mut window = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live
        .window;
    window.offers = (1..=1024)
        .map(|item| npc_service::NpcOffer {
            item_definition_ref: item,
            ..window.offers[0]
        })
        .collect();
    outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
        server_sequence: 8,
        base_revision: 7,
        new_revision: 8,
        value: window,
    })]);
    let backpack = oteryn_session::ItemEntry {
        appearance_id: 0,
        handle: 6.try_into()?,
        item_definition_ref: 1026.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    if inventory_item.is_some() {
        outbox.push(vec![SessionEvent::Inventory(AppliedDelta {
            server_sequence: 8,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::CharacterInventory {
                main_backpack: Some(backpack),
                entries: vec![],
                equipment: vec![],
            },
        })]);
    }
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let shop = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live;
    assert_eq!(shop.window.offers.len(), 1024);
    let offers = |app: &mut App| {
        app.world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .filter_map(|(e, action)| matches!(action.kind, Kind::Select(_)).then_some(e))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = offers(&mut app);
    assert_eq!(before.len(), 1024);
    if let Some(item) = inventory_item {
        let before = if query.is_empty() {
            before
        } else {
            let world = app.world_mut();
            let (_, mut editor) = world
                .query::<(&Field, &mut EditableText)>()
                .iter_mut(world)
                .find(|(field, _)| **field == Field::Search)
                .ok_or("search field")?;
            editor.editor_mut().set_text(query);
            app.update();
            let filtered = offers(&mut app);
            assert_eq!(filtered.len(), initial_rows);
            filtered
        };
        outbox.push(vec![SessionEvent::Inventory(AppliedDelta {
            server_sequence: 9,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::CharacterInventory {
                main_backpack: Some(backpack),
                entries: vec![oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: 7.try_into()?,
                    item_definition_ref: item.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                }],
                equipment: vec![],
            },
        })]);
        CATALOGUE_PASSES.with(|passes| passes.set(0));
        app.update();
        if query == "carried 0" {
            let rows = app
                .world_mut()
                .query::<&Action>()
                .iter(app.world())
                .filter_map(|action| match action.kind {
                    Kind::Select(quote) => Some(quote.item),
                    _ => None,
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(rows, (2..=1024).collect());
            assert_eq!(CATALOGUE_PASSES.with(std::cell::Cell::get), 1);
            return Ok(());
        }
        assert!(
            offers(&mut app) == before,
            "inventory delta rebuilt offer rows"
        );
        return Ok(());
    }
    let toggle = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, action)| matches!(action.kind, Kind::IgnoreCapacity).then_some(e))
        .ok_or("ignore capacity")?;
    app.world_mut().trigger(Activate { entity: toggle });
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_shop_panel()
            .live
            .options
            .ignore_capacity
    );
    assert!(
        offers(&mut app) == before,
        "option toggle rebuilt offer rows"
    );
    // Idle frames must not rebuild the catalogue. Counting passes is exact;
    // a wall-clock comparison against one formatting pass depended on how
    // many other systems the frame runs.
    black_box(shop.filtered_quotes(Some(NpcTradeSide::Buy), ""));
    CATALOGUE_PASSES.with(|passes| passes.set(0));
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(
        CATALOGUE_PASSES.with(std::cell::Cell::get),
        0,
        "idle frames rebuilt the offer catalogue"
    );
    Ok(())
}
#[test]
fn npc_shop_actual_activate_emits_exact_retained_trade_and_pending_blocks_repeats() -> Result {
    let (host, mut commands, _) = fixture()?;
    let mut app = open_trade(host)?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_selected(true);
    let inspect = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| matches!(a.kind, Kind::Cyclopedia).then_some(e))
        .ok_or("cyclopedia")?;
    app.world_mut().trigger(Activate { entity: inspect });
    let inspected = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .inspection_panel();
    assert!(inspected.catalogue_open);
    assert_eq!(
        inspected.last_request,
        Some(oteryn_client_ui::inspection::Request::Catalogue(42))
    );
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    submit_trade(&mut app, &mut commands, 1)
}

#[test]
fn npc_shop_slider_and_modifier_steps_reach_native_trade_command() -> Result {
    let (host, mut commands, _) = fixture()?;
    let mut app = open_trade(host)?;
    let slider = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "npc-shop.quantity-slider").then_some(entity))
        .ok_or("quantity slider missing")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: slider,
        value: 17.0_f32,
        is_final: true,
    });
    app.update();
    for (key, direction, wanted) in [
        (None, "increase", "18"),
        (Some(KeyCode::ShiftLeft), "increase", "28"),
        (Some(KeyCode::ControlRight), "increase", "100"),
        (Some(KeyCode::ShiftRight), "decrease", "90"),
    ] {
        let name = format!("npc-shop.quantity-{direction}");
        let entity = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(e, n)| (n.as_str() == name).then_some(e))
            .ok_or("quantity step missing")?;
        if let Some(key) = key {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
        }
        app.world_mut().trigger(Activate { entity });
        if let Some(key) = key {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .release(key);
        }
        let (_, editor) = app
            .world_mut()
            .query::<(&Field, &EditableText)>()
            .iter(app.world())
            .find(|(field, _)| **field == Field::Amount)
            .ok_or("amount editor missing")?;
        assert_eq!(editor.value().to_string(), wanted);
        app.update();
    }
    submit_trade(&mut app, &mut commands, 90)
}

#[test]
fn npc_shop_focused_arrows_accumulate_before_projection() -> Result {
    use bevy::{
        input::{
            ButtonState,
            keyboard::{Key, KeyboardInput},
        },
        input_focus::dispatch_focused_input,
        window::PrimaryWindow,
    };

    for (keys, quantity) in [
        ([KeyCode::ArrowRight; 2], 19),
        ([KeyCode::ArrowLeft; 2], 15),
        ([KeyCode::ArrowRight, KeyCode::ArrowLeft], 17),
        ([KeyCode::ArrowLeft, KeyCode::ArrowRight], 17),
    ] {
        let (host, mut commands, _) = fixture()?;
        let mut app = open_trade(host)?;
        let slider = slider_at(&mut app, 17.)?;
        app.add_message::<KeyboardInput>()
            .add_systems(PreUpdate, dispatch_focused_input::<KeyboardInput>);
        let window = app.world_mut().spawn(PrimaryWindow).id();
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(slider, bevy::input_focus::FocusCause::Navigated);
        for key_code in keys {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key: if key_code == KeyCode::ArrowRight {
                    Key::ArrowRight
                } else {
                    Key::ArrowLeft
                },
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            });
        }
        app.world_mut().run_schedule(PreUpdate);
        submit_trade(&mut app, &mut commands, quantity)?;
    }
    Ok(())
}

#[test]
fn npc_shop_pending_trade_preserves_disabled_slider_quantity() -> Result {
    use bevy::{
        ui::InteractionDisabled,
        ui_widgets::{SliderRange, SliderThumb, SliderValue},
    };

    let (host, mut commands, _) = fixture()?;
    let mut app = open_trade(host)?;
    let slider = slider_at(&mut app, 90.)?;
    let range = *app
        .world()
        .get::<SliderRange>(slider)
        .ok_or("slider range")?;
    submit_trade(&mut app, &mut commands, 90)?;
    app.update();
    assert!(app.world().get::<InteractionDisabled>(slider).is_some());
    assert_eq!(
        app.world()
            .get::<SliderValue>(slider)
            .ok_or("slider value")?
            .0,
        90.
    );
    assert_eq!(
        *app.world()
            .get::<SliderRange>(slider)
            .ok_or("slider range")?,
        range
    );
    let thumb = app
        .world_mut()
        .query_filtered::<&Node, With<SliderThumb>>()
        .single(app.world())?;
    assert_eq!(thumb.left, percent(100. * range.thumb_position(90.)));
    Ok(())
}

fn slider_at(app: &mut App, value: f32) -> std::result::Result<Entity, Box<dyn std::error::Error>> {
    let slider = app
        .world_mut()
        .query_filtered::<Entity, With<bevy::ui_widgets::Slider>>()
        .single(app.world())?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: slider,
        value,
        is_final: true,
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<bevy::ui_widgets::SliderValue>(slider)
            .ok_or("slider value")?
            .0,
        value
    );
    Ok(slider)
}

fn submit_trade(
    app: &mut App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    quantity: u32,
) -> Result {
    let buy = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, action)| matches!(action.kind, Kind::Trade))
        .map(|(e, _)| e)
        .ok_or("trade button")?;
    app.world_mut().trigger(Activate { entity: buy });
    let command = commands.try_recv()?;
    let PlayCommand::NpcTrade(intent) = command else {
        return Err(format!("expected NPC trade, received {command:?}").into());
    };
    assert_eq!(intent.catalogue_revision, 7);
    assert_eq!(intent.offer_index, 0);
    assert_eq!(intent.expected_unit_price, 12);
    assert_eq!(intent.quantity, quantity);
    app.world_mut().trigger(Activate { entity: buy });
    assert!(commands.try_recv().is_err());
    Ok(())
}
fn open_trade(host: HostOwner) -> std::result::Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::ui_widgets::SliderPlugin,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .init_resource::<ButtonInput<KeyCode>>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    let select = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, action)| matches!(action.kind, Kind::Select(_)))
        .map(|(e, _)| e)
        .ok_or("offer row")?;
    app.world_mut().trigger(Activate { entity: select });
    app.update();
    Ok(app)
}

#[test]
fn refreshed_quote_and_session_generation_reject_old_selection_and_buttons() -> Result {
    let (mut host, mut commands, outbox) = fixture()?;
    let quote = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live
        .quotes()[0];
    let mut state = State {
        selection: Some(quote),
        generation: Some(host.generation()),
        ..default()
    };
    let action = Action {
        generation: host.generation(),
        kind: Kind::Trade,
    };
    publish(&outbox, 8, 15);
    assert!(!perform(&mut host, &mut state, action, "1"));
    assert!(commands.try_recv().is_err());
    let stale = Action {
        generation: host.generation() + 1,
        kind: Kind::Select(quote),
    };
    assert!(!perform(&mut host, &mut state, stale, "1"));
    state.selection = Some(
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_shop_panel()
            .live
            .quotes()[0],
    );
    for invalid in ["0", "101", "abc"] {
        assert!(!perform(&mut host, &mut state, action, invalid));
        assert!(state.feedback.contains("limit"));
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn close_updates_retained_owner_without_sending_or_inventing_trade() -> Result {
    let (mut host, mut commands, _) = fixture()?;
    let mut state = State::default();
    let action = Action {
        generation: host.generation(),
        kind: Kind::Close,
    };
    assert!(perform(&mut host, &mut state, action, "1"));
    assert!(!host.play.as_ref().ok_or("play")?.link.npc_shop_is_open());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn floating_shop_remains_nonmodal_and_actual_controls_respect_higher_modal() -> Result {
    let (host, mut commands, _) = fixture()?;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    let panel = app
        .world_mut()
        .query_filtered::<Entity, With<Panel>>()
        .single(app.world())?;
    assert!(app.world().get::<super::super::GameModal>(panel).is_none());
    let option = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, action)| matches!(action.kind, Kind::IgnoreCapacity))
        .map(|(e, _)| e)
        .ok_or("capacity option")?;
    app.world_mut().trigger(Activate { entity: option });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_shop_panel()
            .live
            .options
            .ignore_capacity
    );
    app.world_mut()
        .spawn((super::super::GameModal, GlobalZIndex(180), Node::default()));
    app.world_mut().trigger(Activate { entity: option });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_shop_panel()
            .live
            .options
            .ignore_capacity,
        "higher modal must prevent underlying option mutation"
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[path = "conversation_tests.rs"]
mod conversation_tests;
#[path = "tests/replies.rs"]
mod replies;
#[path = "text_tests.rs"]
mod text_tests;

#[test]
fn sell_only_catalogue_initially_selects_available_side() -> Result {
    let (host, _, outbox) = fixture()?;
    outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
        server_sequence: 8,
        base_revision: 7,
        new_revision: 8,
        value: npc_service::NpcTradeWindow {
            details: Vec::new(),
            open: Some((
                EntityRef {
                    identity: [9; 16],
                    generation: 2,
                },
                8,
            )),
            offers: vec![npc_service::NpcOffer {
                item_definition_ref: 42,
                side: NpcTradeSide::Sell,
                count: 1,
                unit_price: 12,
            }],
        },
    })]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    assert_eq!(
        app.world().resource::<State>().side,
        Some(NpcTradeSide::Sell)
    );
    assert!(app.world_mut().query::<&Action>().iter(app.world()).any(
        |action| matches!(action.kind, Kind::Select(quote) if quote.side == NpcTradeSide::Sell)
    ));
    Ok(())
}

#[test]
fn npc_shop_explains_backpack_purchase_contract_limit() -> Result {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .add_systems(Startup, crate::bevy_shell::ui::setup)
        .add_systems(Update, |mut commands: Commands, skins: Res<Skins>| {
            widgets::build(&mut commands, &skins, 1, false);
        });
    app.update();
    assert!(app.world_mut().query::<&Text>().iter(app.world()).any(|text|
        text.0 == "Buy in backpacks: unavailable from this server. Purchases use your existing backpack."));
    Ok(())
}

#[test]
fn npc_dialog_uses_global_geometry() -> Result {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<crate::bevy_shell::ui::window_layout::WindowLayouts>()
        .add_systems(Startup, crate::bevy_shell::ui::setup)
        .add_systems(Update, |mut commands: Commands, skins: Res<Skins>| {
            widgets::build(&mut commands, &skins, 1, false);
        })
        .add_systems(PostUpdate, crate::bevy_shell::ui::window_layout::project);
    app.update();
    let dialog = app
        .world_mut()
        .query::<(&Name, &Node)>()
        .iter(app.world())
        .find_map(|(name, node)| (name.as_str() == "npc-shop.dialog").then(|| node.clone()))
        .ok_or("npc dialog")?;
    // NpcDialog.qml: width 600, resizable from a 350px minimum height.
    assert_eq!(
        (dialog.width, dialog.height, dialog.min_height),
        (px(600.), Val::Auto, px(350.))
    );
    let trade = app
        .world_mut()
        .query::<(&Name, &Node)>()
        .iter(app.world())
        .find_map(|(name, node)| (name.as_str() == "npc-shop.trade").then_some(node.width))
        .ok_or("trade addon")?;
    assert_eq!(trade, px(180.));
    assert!(
        !app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "NPC response")
    );
    Ok(())
}

#[test]
fn npc_shop_decoded_names_and_extended_amounts_reach_rows_and_commands() -> Result {
    let (host, mut commands, outbox) = fixture()?;
    let mut window = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live
        .window;
    window.details = vec![npc_service::NpcQuoteDetails {
        name: "meat".into(),
        packed: None,
        maximum_quantity: 150,
    }];
    let payload = npc_service::encode_npc_trade_window_for(&window, true)
        .map_err(|error| format!("{error:?}"))?;
    let value = npc_service::decode_npc_trade_window_for(&payload, true)
        .map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
        server_sequence: 8,
        base_revision: 7,
        new_revision: 8,
        value,
    })]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "meat")
    );
    let select = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, action)| matches!(action.kind, Kind::Select(_)))
        .map(|(entity, _)| entity)
        .ok_or("select")?;
    app.world_mut().trigger(Activate { entity: select });
    app.update();
    let selection = app
        .world()
        .resource::<State>()
        .selection
        .ok_or("selection")?;
    let mut state = State {
        selection: Some(selection),
        ..default()
    };
    let generation = app.world().non_send::<HostOwner>().generation();
    let action = Action {
        generation,
        kind: Kind::Trade,
    };
    assert!(!perform(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        &mut state,
        action,
        "151"
    ));
    assert!(perform(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        &mut state,
        action,
        "150"
    ));
    let PlayCommand::NpcTrade(intent) = commands.try_recv()? else {
        return Err("trade command".into());
    };
    assert_eq!(intent.quantity, 150);
    Ok(())
}

#[test]
fn price_button_sorts_rows_without_changing_quote_identity() -> Result {
    let (host, _commands, outbox) = fixture()?;
    let mut window = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live
        .window;
    window.offers.push(npc_service::NpcOffer {
        unit_price: 2,
        item_definition_ref: 43,
        ..window.offers[0]
    });
    window.details = ["apple", "Zebra"]
        .map(|name| npc_service::NpcQuoteDetails {
            name: name.into(),
            packed: None,
            maximum_quantity: 10,
        })
        .into();
    outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
        server_sequence: 8,
        base_revision: 7,
        new_revision: 8,
        value: window,
    })]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    for (by_price, expected) in [(true, [1, 0]), (false, [0, 1])] {
        let button = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(e, a)| {
                matches!(
                    (a.kind, by_price),
                    (Kind::SortPrice, true) | (Kind::SortName, false)
                )
                .then_some(e)
            })
            .ok_or("sort by price")?;
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        let state = app.world().resource::<State>();
        let parent = state.widgets.ok_or("widgets")?.rows;
        let indices: Vec<_> = app
            .world()
            .get::<Children>(parent)
            .ok_or("rows")?
            .iter()
            .filter_map(|e| match app.world().get::<Action>(e)?.kind {
                Kind::Select(q) => Some(q.offer_index),
                _ => None,
            })
            .collect();
        assert_eq!(indices, expected);
    }
    Ok(())
}

include!("tests/bulk_sales.rs");

#[test]
fn shop_weight_sort_and_capacity_use_inspected_weight_and_live_free_capacity() -> Result {
    inspected_purchase(false)
}

#[test]
fn paying_coins_can_free_capacity_for_the_purchased_goods() -> Result {
    inspected_purchase(true)
}

fn inspected_purchase(pays_with_coins: bool) -> Result {
    use oteryn_client_ui::inspection::{InspectedItem, Reply, encode_reply};
    let (host, mut commands, outbox) = fixture()?;
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.bevy_item_details_selected(true);
    let mut window = link.npc_shop_panel().live.window;
    window.offers.push(npc_service::NpcOffer {
        item_definition_ref: 43,
        ..window.offers[0]
    });
    outbox.push(vec![
        SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: 8,
            base_revision: 7,
            new_revision: 8,
            value: window,
        }),
        SessionEvent::InventoryCapacity(AppliedDelta {
            server_sequence: 9,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::inventory_capacity::InventoryCapacity {
                capacity: 5000,
                free: 900,
            },
        }),
    ]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let click = |app: &mut App, which: fn(Kind) -> bool| -> Result {
        let e = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(e, a)| which(a.kind).then_some(e))
            .ok_or("button")?;
        app.world_mut().trigger(Activate { entity: e });
        app.update();
        Ok(())
    };
    click(&mut app, |k| matches!(k, Kind::SortWeight))?;
    for (item, weight) in [(42, "4.20 oz"), (43, "1.12 oz")] {
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("weight request".into());
        };
        assert_eq!(
            oteryn_client_ui::inspection::decode_request(&command.payload)
                .map_err(|_| "request")?,
            oteryn_client_ui::inspection::Request::Catalogue(item)
        );
        if item == 42 {
            click(&mut app, |k| matches!(k,Kind::Select(q) if q.item==42))?;
            click(&mut app, |k| matches!(k, Kind::Trade))?;
            assert!(
                commands.try_recv().is_err(),
                "capacity check is waiting for the requested weight"
            );
        }
        let payload = encode_reply(&Reply {
            status: 1,
            catalogue: None,
            requests: vec![],
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: item,
                count: 1,
                tier: 0,
                name: "Goods".into(),
                attributes: vec![("Weight".into(), weight.into())],
            }],
        })
        .map_err(|_| "reply")?;
        outbox.trade_inspection_result(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload,
            },
        );
        app.update();
    }
    assert_eq!(
        app.world()
            .resource::<State>()
            .rendered
            .as_ref()
            .ok_or("rows")?
            .rows[0]
            .item,
        43
    );
    click(&mut app, |k| matches!(k,Kind::Select(q) if q.item==42))?;
    click(&mut app, |k| matches!(k, Kind::Trade))?;
    assert!(commands.try_recv().is_err());
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.contains("12.60 oz") && text.contains("9.00 oz"))
    );
    if pays_with_coins {
        let coin = oteryn_session::ItemEntry {
            appearance_id: 3031,
            handle: 17.try_into()?,
            item_definition_ref: 1.try_into()?,
            count: 100.try_into()?,
            sub_type: 0,
        };
        outbox.push(vec![
            SessionEvent::InventoryCapacity(AppliedDelta {
                server_sequence: 11,
                base_revision: 1,
                new_revision: 2,
                value: oteryn_session::inventory_capacity::InventoryCapacity {
                    capacity: 5000,
                    free: 1259,
                },
            }),
            SessionEvent::Inventory(AppliedDelta {
                server_sequence: 12,
                base_revision: 0,
                new_revision: 1,
                value: oteryn_session::CharacterInventory {
                    entries: vec![coin],
                    main_backpack: None,
                    equipment: vec![],
                },
            }),
        ]);
        app.update();
    } else {
        click(&mut app, |k| matches!(k, Kind::IgnoreCapacity))?;
    }
    click(&mut app, |k| matches!(k, Kind::Trade))?;
    assert!(matches!(commands.try_recv()?, PlayCommand::NpcTrade(_)));
    Ok(())
}

#[path = "tests/options.rs"]
mod options;

#[path = "trade_refusal_tests.rs"]
mod refusal_tests;
