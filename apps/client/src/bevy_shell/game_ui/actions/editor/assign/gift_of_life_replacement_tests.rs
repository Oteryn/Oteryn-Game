
use super::super::super::tests::{fixture, secondary_click, slot};
use super::super::tests::{TestResult, captioned, control};
use super::*;
use crate::play::{BarDock, play_channel};

const GIFT: &str = r#"{"kind":"Passive","ability":"GiftOfLife"}"#;

#[test]
fn gift_of_life_routed_spell_chord_reaches_tick() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (mut app, _) = fixture()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_wheel_state(oteryn_client_ui::wheel_allocation::WheelPanel {
        selected: true,
        ..Default::default()
    });
    outbox.bevy_journal_catalogue(spell_catalogue()?)?;
    assert!(link.assign_spell_slot(0, Some(71)));
    assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.play.as_mut().ok_or("play")?.link = link;
    let code = KeyCode::new(58)?;
    for _ in 0..2 {
        let keys =
            [ButtonState::Pressed, ButtonState::Released].map(|state| NormalizedInputEvent::Key {
                code,
                state,
                modifiers: Modifiers::NONE,
                repeat: false,
            });
        owner.route_input(&keys, false);
        let play = owner.play.as_mut().ok_or("play")?;
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{error:?}"))?;
    }
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Wheel(read)
            if read.kind == oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
            && read.payload.is_empty() && !read.mutation)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_can_be_replaced_by_catalogue_and_cleared_from_editor_and_menu() -> TestResult {
    let (mut app, _) = fixture()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_journal_catalogue(spell_catalogue()?)?;
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 0,
        dock: BarDock::Bottom,
        enabled: true,
        locked: false,
    }));
    assert!(link.assign_spell_slot(0, Some(71)));
    let gift: BarAction = serde_json::from_str(GIFT)?;
    assert!(link.assign_bar_action(0, gift.clone()));
    let generation = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_mut().ok_or("play")?.link = link;
        owner.generation()
    };
    app.world_mut()
        .resource_mut::<EditorState>()
        .open(0, generation);
    app.update();
    let spell = captioned(&mut app, "Mending")?;
    app.world_mut().trigger(Activate { entity: spell });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.spell_slot_tooltips()[0].contains("Mending"));
    assert!(link.assign_bar_action(0, gift.clone()));
    let clear = control(&mut app, |edit| matches!(edit, Edit::Clear))?;
    app.world_mut().trigger(Activate { entity: clear });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.spell_slot_tooltips()[0].contains("Gift of Life"));
    assert!(!link.spell_slot_tooltips()[0].contains("Mending"));
    assert!(link.assign_spell_slot(0, Some(71)));
    assert!(link.assign_bar_action(0, gift));
    let close = control(&mut app, |edit| matches!(edit, Edit::Close))?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    let tile = slot(&mut app, 0)?;
    app.world_mut().trigger(secondary_click(tile));
    app.update();
    let clear = app
        .world_mut()
        .query::<(Entity, &MenuEntry)>()
        .iter(app.world())
        .find_map(|(entity, entry)| (entry.choice == MenuChoice::Clear).then_some(entity))
        .ok_or("Clear menu entry")?;
    app.world_mut().trigger(Activate { entity: clear });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.spell_slot_tooltips()[0].contains("Gift of Life"));
    assert!(!link.spell_slot_tooltips()[0].contains("Mending"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_journal_assign_replaces_passive() -> TestResult {
    use crate::bevy_shell::game_ui::{lifecycle_app, lifecycle_open_journal};
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_journal_catalogue(spell_catalogue()?)?;
    assert!(link.spell_catalog_select(71));
    assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
    let mut app = lifecycle_app(link, true).map_err(|error| error.to_string())?;
    lifecycle_open_journal(&mut app);
    // The archive assigns the spell that the player chose in its list.
    let list = app
        .world_mut()
        .query_filtered::<Entity, With<crate::bevy_shell::game_ui::parts::List>>()
        .single(app.world())
        .map_err(|error| format!("{error:?}"))?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: list,
        value: 0_usize,
        is_final: true,
    });
    let assign = captioned(&mut app, "Slot 1")?;
    app.world_mut().trigger(Activate { entity: assign });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.spell_slot_tooltips()[0].contains("Mending"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_item_drop_replaces_passive_on_an_unlocked_row() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerDragDrop},
        pointer::{Location, PointerId},
    };
    let (mut app, _) = fixture()?;
    let (link, mut commands, outbox) = play_channel();
    let item = oteryn_session::ItemEntry {
        appearance_id: 0,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 3.try_into()?,
        sub_type: 7,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            main_backpack: None,
            entries: vec![item],
            equipment: Vec::new(),
        }),
        Some(Default::default()),
        true,
        true,
    );
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 0,
        dock: BarDock::Bottom,
        enabled: true,
        locked: false,
    }));
    assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
    let generation = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_mut().ok_or("play")?.link = link;
        owner.generation()
    };
    app.update();
    let tile = slot(&mut app, 0)?;
    let source = app
        .world_mut()
        .spawn(crate::bevy_shell::game_ui::ItemDragSource { generation, item })
        .id();
    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().trigger(PointerDragDrop {
        entity: tile,
        dropped: source,
        button: PointerButton::Primary,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::Window(
                    bevy::window::WindowRef::Entity(window)
                        .normalize(None)
                        .ok_or("window")?,
                ),
                position: Vec2::ZERO,
            },
        ),
        hit: HitData::new(window, 0., None, None),
    });
    // The drop opens the object window; nothing changes before the player confirms it.
    app.update();
    let row = captioned(&mut app, "With crosshair")?;
    app.world_mut().trigger(Activate { entity: row });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .spell_slot_tooltips()[0]
            .contains("Gift of Life")
    );
    let ok = control(&mut app, |edit| matches!(edit, Edit::Ok))?;
    app.world_mut().trigger(Activate { entity: ok });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.spell_slot_tooltips()[0].contains("Use 42"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_options_row_clear_preserves_other_rows() -> TestResult {
    use crate::bevy_shell::{
        game_ui::options,
        owner::{ActivePlay, Phase},
    };
    let (link, mut commands, _) = play_channel();
    let gift: BarAction = serde_json::from_str(GIFT)?;
    assert!(link.assign_bar_action(0, gift.clone()));
    assert!(link.assign_bar_action(50, gift));
    let mut owner = HostOwner::new(None)?;
    owner.settings.sync_bar_actions(&link);
    owner.play = Some(ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.phase = Phase::Playing;
    owner.show_hotkey_options();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<InputFocus>()
    .add_message::<bevy::input::keyboard::KeyboardInput>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    options::install(&mut app);
    app.update();
    let named = |app: &mut App, name: &str| {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, label)| (label.as_str() == name).then_some(entity))
            .ok_or_else(|| format!("missing {name}"))
    };
    // Mount the advanced navigation before dispatching its page action.
    app.update();
    let interface = named(&mut app, "options.page.Interface")?;
    app.world_mut().trigger(Activate { entity: interface });
    app.update();
    let action_bars = named(&mut app, "options.page.ActionBars")?;
    app.world_mut().trigger(Activate {
        entity: action_bars,
    });
    app.update();
    let clear = named(&mut app, "action_bars.clear_bottom_1")?;
    app.world_mut().trigger(Activate { entity: clear });
    // Clear Bar edits the draft; OK accepts it and the next frame projects it on the bars.
    let ok = named(&mut app, "options.ok")?;
    app.world_mut().trigger(Activate { entity: ok });
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        let play = owner.play.as_ref().ok_or("play")?;
        owner.settings.sync_bar_actions(&play.link);
    }
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let labels = link.spell_slot_tooltips();
    assert!(!labels[0].contains("Gift of Life"));
    assert!(labels[50].contains("Gift of Life"));
    assert!(commands.try_recv().is_err());
    Ok(())
}
