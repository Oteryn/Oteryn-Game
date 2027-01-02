use super::*;
use oteryn_client_ui::imbue::imbuement;
use std::num::NonZeroU64;
fn panel() -> ImbuePanel {
    ImbuePanel {
        selected: true,
        open: true,
        item: Some(NonZeroU64::MIN),
        success_selected: true,
        success: vec![75],
        window: Some(imbuement::ImbuementWindow {
            slot_count: 2,
            applied: vec![imbuement::AppliedImbuement {
                slot: 0,
                family: 3,
                tier: 2,
                remaining_ms: 123_000,
            }],
            offers: vec![imbuement::ImbuementOffer {
                family: 1,
                tier: 2,
                gold: 500,
                requires_premium: false,
            }],
            clear_gold: 100,
        }),
        ..Default::default()
    }
}
#[test]
fn imbuing_slots_from_model() {
    let slots = slot_rows(&panel());
    assert_eq!(slots.len(), 2);
    assert!(slots[0].contains("123 seconds"));
    assert!(slots[1].contains("empty"));
}
#[test]
fn imbuing_list_costs() {
    let p = panel();
    let rows = offer_rows(&p, Some(2));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, 0);
    assert!(rows[0].1.contains("500 gold"));
    assert!(rows[0].1.contains("75%"));
    assert!(offer_rows(&p, Some(3)).is_empty());
}
#[test]
fn imbuing_clear_needs_confirm() {
    let p = panel();
    let mut selection = Selection::default();
    assert_eq!(selection.intent(&p, Kind::Clear), None);
    assert_eq!(selection.intent(&p, Kind::Confirm), Some(Intent::Clear));
    assert_eq!(selection.intent(&p, Kind::Confirm), None);
    selection.intent(&p, Kind::Clear);
    let mut changed = p.clone();
    changed.slot = 1;
    assert_eq!(selection.intent(&changed, Kind::Confirm), None);
}
#[test]
fn imbuing_apply_guard() {
    let mut p = panel();
    let mut selection = Selection::default();
    assert_eq!(selection.intent(&p, Kind::Apply), None);
    p.slot = 1;
    assert_eq!(selection.intent(&p, Kind::Apply), None);
    selection.slot = Some(1);
    selection.offer = Some(0);
    assert_eq!(selection.intent(&p, Kind::Apply), None);
    assert_eq!(selection.intent(&p, Kind::Confirm), Some(Intent::Apply));
    p.pending = true;
    assert_eq!(selection.intent(&p, Kind::Apply), None);
}
#[test]
fn imbuing_widgets_render_model_and_disable_apply_until_selected()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.update();
    let mut shown = panel();
    shown.feedback = Some("Insufficient funds");
    app.insert_resource(TestPanel(shown));
    app.add_systems(Update, render_fixture);
    app.update();
    let world = app.world_mut();
    let text: Vec<_> = world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect();
    assert!(text.iter().any(|text| text.contains("123 seconds")));
    assert!(
        text.iter()
            .any(|text| text.contains("500 gold") && text.contains("75%"))
    );
    assert!(text.iter().any(|text| text == "Insufficient funds"));
    assert!(
        text.iter().any(|text| text
            == "+15% critical extra damage, +5% critical hit chance. Success rate: 75%.")
    );
    for technical in [
        "Apply total",
        "requirements, not",
        "Protection:",
        "Balance:",
        "session",
    ] {
        assert!(
            text.iter().all(|text| !text.contains(technical)),
            "{technical}"
        );
    }
    let mut controls = world.query::<(&Control, Option<&bevy::ui::InteractionDisabled>)>();
    assert!(
        controls
            .iter(world)
            .any(|(control, disabled)| matches!(control.kind, Kind::Apply) && disabled.is_some())
    );
    Ok(())
}
#[derive(Resource)]
struct TestPanel(ImbuePanel);
fn render_fixture(mut commands: Commands, skins: Res<Skins>, panel: Res<TestPanel>) {
    let (_, window) = widgets::shell(&mut commands, &skins);
    widgets::build(
        &mut commands,
        &skins,
        window,
        (0, 1),
        (&panel.0, None),
        &[],
        &Selection {
            offer: Some(panel.0.offer),
            ..Default::default()
        },
    );
}

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    HostOwner,
    tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    crate::play::Outbox,
);
fn host() -> Result<Fixture, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    outbox.bevy_imbue_initialize();
    Ok((owner, commands, outbox))
}
fn publish(outbox: &crate::play::Outbox, panel: &ImbuePanel) {
    outbox.bevy_imbue_result(&oteryn_client_runtime::imbue::ImbueResponse {
        status: oteryn_client_runtime::imbue::CommandStatus::Accepted,
        success: panel.success.clone(),
        reply: Some(imbuement::ImbuementReply {
            result: imbuement::ImbuementResult::Ok,
            window: panel.window.clone(),
        }),
    });
}
fn current(owner: &HostOwner) -> State {
    State {
        generation: owner.generation(),
        serial: 1,
        panel: owner.play.as_ref().map(|play| play.link.imbue_panel()),
        ..Default::default()
    }
}
fn click(owner: &HostOwner, state: &mut State, kind: Kind) {
    perform(
        owner,
        state,
        &Control {
            generation: owner.generation(),
            serial: state.serial,
            kind,
        },
    );
    state.panel = owner.play.as_ref().map(|play| play.link.imbue_panel());
}
#[test]
fn imbuing_shortcut_requests_window_and_respects_input_fence() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut owner, mut commands, outbox) = host()?;
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .imbue_item(NonZeroU64::MIN);
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(12)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    owner.route_input(std::slice::from_ref(&key), true);
    assert!(commands.try_recv().is_err());
    owner.route_input(&[key], false);
    let Some(command) = outbox.fixture_imbue_request(commands.try_recv()?) else {
        return Err("query missing".into());
    };
    assert_eq!(command.action, imbuement::ImbuementAction::Query);
    assert!(owner.play.as_ref().ok_or("play")?.link.imbue_panel().open);
    Ok(())
}
#[test]
fn imbuing_commands_require_confirmation_and_show_result() -> TestResult {
    let (owner, mut commands, outbox) = host()?;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.imbue_item(NonZeroU64::MIN);
    link.open_imbue();
    let _query = commands.try_recv()?;
    publish(&outbox, &panel());
    let mut state = current(&owner);
    click(&owner, &mut state, Kind::Slot(0));
    click(&owner, &mut state, Kind::Clear);
    assert!(commands.try_recv().is_err());
    click(&owner, &mut state, Kind::Cancel);
    click(&owner, &mut state, Kind::Confirm);
    assert!(commands.try_recv().is_err());
    click(&owner, &mut state, Kind::Clear);
    click(&owner, &mut state, Kind::Confirm);
    let Some(command) = outbox.fixture_imbue_request(commands.try_recv()?) else {
        return Err("clear missing".into());
    };
    assert_eq!(
        command.action,
        imbuement::ImbuementAction::Clear { slot: 0 }
    );
    publish(&outbox, &panel());
    state = current(&owner);
    click(&owner, &mut state, Kind::Slot(1));
    click(&owner, &mut state, Kind::Apply);
    assert!(commands.try_recv().is_err());
    click(&owner, &mut state, Kind::Offer(0));
    click(&owner, &mut state, Kind::Apply);
    assert!(commands.try_recv().is_err());
    click(&owner, &mut state, Kind::Confirm);
    let Some(command) = outbox.fixture_imbue_request(commands.try_recv()?) else {
        return Err("apply missing".into());
    };
    assert_eq!(
        command.action,
        imbuement::ImbuementAction::Apply {
            slot: 1,
            imbuement: 0
        }
    );
    outbox.bevy_imbue_result(&oteryn_client_runtime::imbue::ImbueResponse {
        status: oteryn_client_runtime::imbue::CommandStatus::Accepted,
        success: vec![],
        reply: Some(imbuement::ImbuementReply {
            result: imbuement::ImbuementResult::InsufficientFunds,
            window: None,
        }),
    });
    assert_eq!(link.imbue_panel().feedback, Some("Insufficient funds"));
    Ok(())
}

#[test]
fn recovered_imbuement_snapshot_shows_one_committed_apply_without_pending_confirmation()
-> TestResult {
    // audit row L12-191
    let (owner, mut commands, outbox) = host()?;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.imbue_item(NonZeroU64::MIN);
    link.open_imbue();
    let _query = commands.try_recv()?;
    let mut recovered = panel();
    recovered.window.as_mut().ok_or("window")?.applied = vec![imbuement::AppliedImbuement {
        slot: 1,
        family: 1,
        tier: 2,
        remaining_ms: 600_000,
    }];
    publish(&outbox, &recovered);
    let actual = link.imbue_panel();
    assert_eq!(actual.window.as_ref().ok_or("window")?.applied.len(), 1);
    assert!(!actual.pending);
    assert!(
        commands.try_recv().is_err(),
        "snapshot must not replay the paid mutation"
    );
    recovered.window.as_mut().ok_or("window")?.applied.clear();
    publish(&outbox, &recovered);
    let removed = link.imbue_panel();
    assert!(removed.window.as_ref().ok_or("window")?.applied.is_empty());
    assert!(!removed.pending);
    assert!(
        commands.try_recv().is_err(),
        "authoritative removal must not replay the clear command"
    );
    Ok(())
}
#[test]
fn imbuing_stale_controls_cannot_send_or_confirm() -> TestResult {
    let (owner, mut commands, outbox) = host()?;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.imbue_item(NonZeroU64::MIN);
    link.open_imbue();
    let _query = commands.try_recv()?;
    publish(&outbox, &panel());
    let mut state = current(&owner);
    let stale = state.panel.clone().ok_or("panel")?;
    link.imbue_slot(1);
    assert!(!link.imbue_dispatch_bound(&stale, ImbueViewAction::Request(Intent::Clear)));
    click(&owner, &mut state, Kind::Clear);
    assert!(state.selection.confirmation.is_none());
    perform(
        &owner,
        &mut state,
        &Control {
            generation: owner.generation().saturating_add(1),
            serial: 1,
            kind: Kind::Refresh,
        },
    );
    perform(
        &owner,
        &mut state,
        &Control {
            generation: owner.generation(),
            serial: 0,
            kind: Kind::Refresh,
        },
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn imbuing_blocking_dialog_escape_respects_top_modal() -> Result<(), Box<dyn std::error::Error>> {
    let (owner, _commands, _outbox) = host()?;
    owner.play.as_ref().ok_or("play")?.link.open_imbue();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let higher = app
        .world_mut()
        .spawn((super::super::GameModal, GlobalZIndex(300), Node::default()))
        .id();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .imbue_panel()
            .open
    );
    app.world_mut().despawn(higher);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .imbue_panel()
            .open
    );
    Ok(())
}

#[test]
fn imbuement_tracker_shortcut_opens_independently_in_bevy() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut owner, _, _) = host()?;
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(12)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat: false,
    };
    owner.route_input(std::slice::from_ref(&key), true);
    assert!(
        !owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .imbue_panel()
            .tracker_open
    );
    owner.route_input(&[key], false);
    let panel = owner.play.as_ref().ok_or("play")?.link.imbue_panel();
    assert!(panel.tracker_open);
    assert!(!panel.open);
    Ok(())
}

#[test]
fn parity_a_apply_waits_for_exact_cost_confirmation() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| parity_a_apply_case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "apply case panicked")?
        .map_err(Into::into)
}
fn parity_a_apply_case() -> TestResult {
    let (owner, mut commands, outbox) = host()?;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.imbue_item(NonZeroU64::MIN);
    link.open_imbue();
    let _query = commands.try_recv()?;
    publish(&outbox, &panel());
    let mut state = current(&owner);
    click(&owner, &mut state, Kind::Slot(1));
    click(&owner, &mut state, Kind::Offer(0));
    click(&owner, &mut state, Kind::Apply);
    assert!(
        commands.try_recv().is_err(),
        "Apply must only open confirmation"
    );
    click(&owner, &mut state, Kind::Cancel);
    click(&owner, &mut state, Kind::Confirm);
    assert!(commands.try_recv().is_err());
    click(&owner, &mut state, Kind::Apply);
    let mut changed = panel();
    changed.window.as_mut().ok_or("window")?.offers[0].gold += 1;
    publish(&outbox, &changed);
    click(&owner, &mut state, Kind::Confirm);
    assert!(
        commands.try_recv().is_err(),
        "changed quote invalidates confirmation"
    );
    state = current(&owner);
    click(&owner, &mut state, Kind::Slot(1));
    click(&owner, &mut state, Kind::Offer(0));
    click(&owner, &mut state, Kind::Apply);
    click(&owner, &mut state, Kind::Confirm);
    assert!(
        outbox
            .fixture_imbue_request(commands.try_recv()?)
            .is_some_and(|command| matches!(
                command.action,
                imbuement::ImbuementAction::Apply {
                    slot: 1,
                    imbuement: 0
                }
            ))
    );
    Ok(())
}

mod affordability;
mod batch16_clicks;
mod batch40_stock;
mod pictures;

#[derive(Resource)]
struct ShrineWidgetFixture {
    panel: ImbuePanel,
    items: Vec<ItemEntry>,
    selection: Selection,
}

fn render_shrine_widget(
    mut commands: Commands,
    skins: Res<Skins>,
    fixture: Res<ShrineWidgetFixture>,
) {
    let (_, window) = widgets::shell(&mut commands, &skins);
    widgets::build(
        &mut commands,
        &skins,
        window,
        (0, 1),
        (&fixture.panel, None),
        &fixture.items,
        &fixture.selection,
    );
}

/// The texts of the window and the hints under the pointer.
fn shrine_widget_text(fixture: ShrineWidgetFixture) -> Vec<String> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_resource(fixture)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, render_shrine_widget).chain(),
        );
    app.update();
    let world = app.world_mut();
    let mut shown: Vec<String> = world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect();
    let mut hints = world.query::<&super::super::parts::HoverText>();
    shown.extend(hints.iter(world).map(|hint| hint.0.clone()));
    shown
}

#[test]
fn shrine_widget_distinguishes_scroll_inscription() {
    let mut panel = panel();
    if let Some(window) = &mut panel.window {
        window.slot_count = 1;
        window.applied.clear();
    }
    let mut selection = Selection {
        slot: Some(0),
        offer: Some(0),
        ..Default::default()
    };
    selection.intent(&panel, Kind::Apply);
    let scroll = ItemEntry {
        appearance_id: 51_442,
        handle: ItemHandle::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let output = shrine_widget_text(ShrineWidgetFixture {
        panel: panel.clone(),
        items: vec![scroll],
        selection,
    });
    assert!(
        output
            .iter()
            .any(|text| text.contains("Blank imbuement scroll"))
    );
    assert!(
        output
            .iter()
            .any(|text| text.contains("Inscribe") && text.contains("500 gold"))
    );

    oteryn_client_ui::imbue::apply_result(
        &mut panel,
        &oteryn_client_runtime::imbue::ImbueResponse {
            status: oteryn_client_runtime::imbue::CommandStatus::Accepted,
            reply: Some(imbuement::ImbuementReply {
                result: imbuement::ImbuementResult::Ok,
                window: None,
            }),
            success: vec![],
        },
    );
    let filled_scroll = ItemEntry {
        appearance_id: 51_742,
        ..scroll
    };
    let output = shrine_widget_text(ShrineWidgetFixture {
        panel,
        items: vec![filled_scroll],
        selection: Selection::default(),
    });
    assert!(
        output
            .iter()
            .any(|text| text == "Imbuement scroll created.")
    );
    assert!(output.iter().all(|text| !text.contains("updated slots")));
}

#[test]
fn shrine_widget_shows_material_name_and_quantity() {
    let mut panel = panel();
    panel.details = Some(oteryn_client_runtime::imbuement_details::Reply {
        item: ItemHandle::MIN,
        quotes: vec![oteryn_client_runtime::imbuement_details::Quote {
            family: 1,
            tier: 2,
            gold: 500,
            requires_premium: false,
            recipe_available: true,
            success_percent: 75,
            materials: vec![oteryn_client_runtime::imbuement_details::Material {
                definition_key: "oteryn:item.tibia.i11466".into(),
                quantity: 4,
            }],
        }],
    });
    let output = shrine_widget_text(ShrineWidgetFixture {
        panel,
        items: vec![],
        selection: Selection {
            offer: Some(0),
            ..Default::default()
        },
    });
    assert!(
        output
            .iter()
            .any(|text| text == "4 × Flask of Embalming Fluid")
    );
}

#[test]
fn imbuing_shrine_only_offers_direct_backpack_items() -> TestResult {
    use oteryn_client_runtime::depot::{CharacterInventory, ItemEntry, Items};

    let (owner, mut commands, outbox) = host()?;
    let direct = ItemEntry {
        appearance_id: 1,
        handle: 2.try_into()?,
        item_definition_ref: 1.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let backpack = ItemEntry {
        handle: 1.try_into()?,
        ..direct
    };
    let nested = ItemEntry {
        handle: 3.try_into()?,
        ..direct
    };
    outbox.bevy_depot_items(Items {
        inventory: CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![direct],
            equipment: vec![],
        },
        views: vec![nested],
        containers_selected: true,
    });
    owner.play.as_ref().ok_or("play")?.link.open_imbue();

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let pick = app
        .world_mut()
        .query::<(Entity, &Control, &Node)>()
        .iter(app.world())
        .find_map(|(entity, c, node)| {
            if matches!(c.kind, Kind::Pick(Picker::Item)) {
                assert_eq!(node.width, px(96.));
                assert_eq!(node.height, px(64.));
                Some(entity)
            } else {
                None
            }
        })
        .ok_or("missing item picker")?;
    assert!(
        !app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .any(|c| matches!(c.kind, Kind::Item(_)))
    );
    app.world_mut().trigger(Activate { entity: pick });
    app.update();
    let items = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .filter_map(|(entity, control)| match control.kind {
            Kind::Item(handle) => Some((entity, handle)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!items.iter().any(|(_, handle)| *handle == nested.handle));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].1, direct.handle);

    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(!link.imbue_carried_item(nested.handle));
    assert!(commands.try_recv().is_err());
    app.world_mut().trigger(Activate { entity: items[0].0 });
    let Some(query) = outbox.fixture_imbue_request(commands.try_recv()?) else {
        return Err("shrine query missing".into());
    };
    assert_eq!(query.item, direct.handle);
    Ok(())
}

impl crate::window_tests::ImbueFixture for crate::play::PlayLink {
    fn fixture_activate_bound_imbue_apply(self) -> Result<Self, String> {
        let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
        let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(101, 200), 7, &[])
            .map_err(|error| error.to_string())?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link: self });
        owner.phase = Phase::Playing;
        let mut state = current(&owner);
        click(&owner, &mut state, Kind::Slot(0));
        click(&owner, &mut state, Kind::Offer(0));
        click(&owner, &mut state, Kind::Apply);
        if state.selection.confirmation.is_none() {
            return Err("Apply did not open the shrine confirmation".into());
        }
        click(&owner, &mut state, Kind::Confirm);
        Ok(owner.play.take().ok_or("active shrine play")?.link)
    }
}

#[test]
fn imbuing_polish_labels_and_costs() {
    use oteryn_client_ui::localization::{Language, tr, with_language};
    with_language(Language::Pl, || {
        let p = panel();
        assert_eq!(slot_label(&p, 1), "Gniazdo 2: puste");
        assert!(offer_rows(&p, Some(2))[0].1.contains("500 szt. złota"));
        let quote = costs::summary(&p, Some(0));
        assert!(quote.contains("Szansa powodzenia: 75%"));
        assert!(!quote.contains('\n'), "one line: {quote}");
        assert_eq!(
            widgets::message(tr("Select an item to imbue")),
            "Wybierz przedmiot do nasycenia."
        );
        assert_eq!(widgets::message("E-123"), "E-123");
    });
}

#[test]
fn imbuing_picker_keeps_blank_scroll_separate() {
    let scroll = ItemEntry {
        appearance_id: 51_442,
        handle: ItemHandle::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let item = ItemEntry {
        appearance_id: 17,
        ..scroll
    };
    assert!(widgets::matches_picker(&scroll, Picker::Scroll));
    assert!(!widgets::matches_picker(&scroll, Picker::Item));
    assert!(widgets::matches_picker(&item, Picker::Item));
    assert!(!widgets::matches_picker(&item, Picker::Scroll));
}

#[test]
fn every_scrolled_part_of_the_shrine_remembers_its_own_place() {
    use crate::bevy_shell::game_ui::dialog::RememberScroll;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_resource(TestPanel(panel()))
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, render_fixture).chain(),
        );
    app.update();
    let world = app.world_mut();
    let mut roles: Vec<u32> = (world.query::<(&Name, &RememberScroll)>())
        .iter(world)
        .map(|(_, role)| role.1)
        .collect();
    assert!(roles.contains(&u32::MAX), "the page itself");
    let count = roles.len();
    roles.sort_unstable();
    roles.dedup();
    assert_eq!(roles.len(), count);
}

#[test]
fn an_answer_keeps_the_shrine_and_an_equal_one_its_buttons() -> TestResult {
    type Shown = Result<(Entity, bool), Box<dyn std::error::Error>>;
    fn named(app: &mut App, wanted: &str) -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == wanted).then_some(entity))
            .ok_or_else(|| wanted.into())
    }
    fn refresh(app: &mut App) -> Shown {
        app.world_mut()
            .query::<(Entity, &Control, Has<bevy::ui::InteractionDisabled>)>()
            .iter(app.world())
            .find_map(|(entity, control, stopped)| {
                matches!(control.kind, Kind::Refresh).then_some((entity, stopped))
            })
            .ok_or_else(|| "refresh".into())
    }
    let (owner, mut commands, outbox) = host()?;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.imbue_item(NonZeroU64::MIN);
    link.open_imbue();
    publish(&outbox, &panel());
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    while commands.try_recv().is_ok() {}
    let overlay = named(&mut app, "imbuing.overlay")?;
    let window = named(&mut app, "imbuing.window")?;
    // The first click only clears what the player has chosen.
    let (button, stopped) = refresh(&mut app)?;
    assert!(!stopped);
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_ok(), "the slots are asked for");
    app.update();
    let (button, stopped) = refresh(&mut app)?;
    assert!(stopped);
    publish(&outbox, &panel());
    app.update();
    assert_eq!(refresh(&mut app)?, (button, false));

    let mut changed = panel();
    changed.window.as_mut().ok_or("window")?.clear_gold = 4321;
    publish(&outbox, &changed);
    app.update();
    assert_eq!(named(&mut app, "imbuing.overlay")?, overlay);
    assert_eq!(named(&mut app, "imbuing.window")?, window);
    Ok(())
}
