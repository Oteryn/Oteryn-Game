use super::super::*;
mod batch17_ankh;
mod batch35_key;
mod layout;
mod pictures;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::Stepper,
};
use bevy::ui_widgets::Activate;
use oteryn_client_runtime::{
    cyclopedia_character::{StoreSummary, TabView},
    raw_feature::FeatureCommand,
};
use oteryn_session::{
    GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::Duration;
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
struct Feed(tokio::sync::mpsc::UnboundedReceiver<Vec<String>>);
impl Stepper for Feed {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 199
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        if command.capability != 199 || command.kind != 388 || command.payload != [6, 0, 0, 20] {
            return Err(SessionError::CapabilityNotSelected {
                capability: command.capability,
            });
        }
        let blessings = self.0.recv().await.ok_or(SessionError::SessionUnusable)?;
        let payload = TabView::StoreSummary(StoreSummary {
            blessings,
            permanent_prey_slots: 0,
            prey_wildcards: 0,
            hirelings: 0,
            purchased_furniture: None,
        })
        .encode()
        .map_err(|_| SessionError::SessionUnusable)?;
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload,
        })
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn serve(&mut self, _duration: Duration) -> Result<(), SessionError> {
        tokio::task::yield_now().await;
        Ok(())
    }
    async fn step(&mut self, _direction: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _command: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}
fn run(check: impl FnOnce(&mut App) -> TestResult + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let (mut app, commands, outbox) =
                super::super::tests::app().map_err(|e| e.to_string())?;
            // The panel opens from the inventory widget's Blessings button.
            app.world_mut()
                .resource_mut::<super::super::EquipmentWidget>()
                .blessings = true;
            runtime.block_on(async {
                let (send, receive) = tokio::sync::mpsc::unbounded_channel();
                let task = tokio::spawn(crate::play::run_session(Feed(receive), commands, outbox));
                tokio::time::timeout(Duration::from_secs(5), async {
                    while !app
                        .world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .is_some_and(|p| p.link.cyclopedia_character_panel().selected)
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                for keys in [
                    vec!["oteryn:blessing.the_spiritual_shielding".to_string()],
                    Vec::new(),
                ] {
                    send.send(keys.clone())?;
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .blessings_request();
                    tokio::time::timeout(Duration::from_secs(5), async {
                        while !app
                            .world()
                            .non_send::<HostOwner>()
                            .play
                            .as_ref()
                            .is_some_and(|p| {
                                p.link
                                    .blessings_panel()
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(|s| s.blessings == keys)
                            })
                        {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    app.update();
                    check_state(&mut app, !keys.is_empty())?;
                }
                check(&mut app)?;
                task.abort();
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "blessings test thread failed")?
}
fn check_state(app: &mut App, active: bool) -> TestResult {
    check_counted(app, [if active { "+ SS" } else { "- SS" }, "- TF"], active)
}

fn check_counted(app: &mut App, shown: [&str; 2], active: bool) -> TestResult {
    let world = app.world_mut();
    let mut query = world.query::<(&Name, &Text, &TextColor)>();
    let (_, text, color) = query
        .iter(world)
        .find(|(name, _, _)| name.as_str() == "oteryn:blessing.the_spiritual_shielding")
        .ok_or("blessing icon missing")?;
    assert_eq!(text.0, shown[0]);
    assert_eq!(
        color.0,
        if active {
            Color::srgb_u8(120, 220, 120)
        } else {
            source::DISABLED_TEXT_COLOR
        }
    );
    let (_, inactive, _) = query
        .iter(world)
        .find(|(name, _, _)| name.as_str() == "oteryn:blessing.twist_of_fate")
        .ok_or("inactive blessing icon missing")?;
    assert_eq!(inactive.0, shown[1]);
    let (_, tooltip, _) = query
        .iter(world)
        .find(|(name, _, _)| name.as_str() == "Blessings tooltip")
        .ok_or("tooltip missing")?;
    assert_eq!(
        tooltip.0,
        if active {
            "Active blessings:\nThe Spiritual Shielding"
        } else {
            "You are not protected by any blessing."
        }
    );
    Ok(())
}
fn pick_ankh(app: &mut App, button: Entity) -> TestResult {
    use bevy::picking::{
        backend::{HitData, PointerHits},
        pointer::{
            Location, PointerAction, PointerButton, PointerId, PointerInput, PointerLocation,
        },
    };
    let window = app.world_mut().spawn(Window::default()).id();
    let location = Location {
        target: bevy::camera::NormalizedRenderTarget::Window(
            bevy::window::WindowRef::Entity(window)
                .normalize(None)
                .ok_or("pointer window")?,
        ),
        position: Vec2::ONE,
    };
    let pointer = app
        .world_mut()
        .spawn((PointerId::Mouse, PointerLocation::new(location.clone())))
        .id();
    for action in [
        PointerAction::Press(PointerButton::Primary),
        PointerAction::Release(PointerButton::Primary),
    ] {
        // Supply the backend hit and let Bevy apply Pickable, track the press, and emit the click.
        app.world_mut().write_message(PointerHits::new(
            PointerId::Mouse,
            vec![(button, HitData::new(window, 0., None, None))],
            0.,
        ));
        app.world_mut().write_message(PointerInput::new(
            PointerId::Mouse,
            location.clone(),
            action,
        ));
        app.update();
    }
    app.world_mut().despawn(pointer);
    app.world_mut().despawn(window);
    Ok(())
}

/// The shown texts of the window that hold this part.
fn shown_texts(app: &mut App, part: &str) -> usize {
    let world = app.world_mut();
    let found: Vec<Entity> = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter_map(|(entity, text)| text.0.contains(part).then_some(entity))
        .collect();
    found
        .into_iter()
        .filter(|entity| {
            let mut next = Some(*entity);
            while let Some(entity) = next {
                if world
                    .get::<Node>(entity)
                    .is_some_and(|node| node.display == Display::None)
                {
                    return false;
                }
                next = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            true
        })
        .count()
}

fn history_button(app: &mut App) -> TestResult<Entity> {
    Ok(app
        .world_mut()
        .query_filtered::<Entity, With<super::history::ToggleHistory>>()
        .single(app.world())?)
}

#[test]
fn the_history_button_changes_the_rules_for_the_history_and_back() -> TestResult {
    run(|app| {
        app.add_plugins((
            bevy::picking::PickingPlugin,
            bevy::picking::InteractionPlugin,
            bevy::ui_widgets::ButtonPlugin,
        ));
        let button = history_button(app)?;
        assert_eq!(shown_texts(app, "red or black skulls"), 1);
        pick_ankh(app, button)?;
        app.update();
        // This server has told the ownership alone.
        assert_eq!(shown_texts(app, "red or black skulls"), 0);
        assert_eq!(shown_texts(app, "has not sent the history"), 1);
        assert_eq!(app.world().get::<Text>(button).ok_or("caption")?.0, "Back");
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert_eq!(shown_texts(app, "red or black skulls"), 1);
        assert_eq!(shown_texts(app, "has not sent the history"), 0);
        Ok(())
    })
}
#[test]
fn the_window_of_one_character_does_not_open_for_the_next() -> TestResult {
    run(|app| {
        assert!(app.world().resource::<EquipmentWidget>().blessings);
        app.world_mut().non_send_mut::<HostOwner>().play = None;
        app.update();
        assert!(!app.world().resource::<EquipmentWidget>().blessings);
        Ok(())
    })
}
#[test]
fn blessing_icons_state() -> TestResult {
    run(|_| Ok(()))
}
#[test]
fn blessing_tooltip_none() -> TestResult {
    run(|app| {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .tooltip_delay_ms = 0;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .tooltips_enabled = true;
        let mut window = Window::default();
        window.set_cursor_position(Some(Vec2::new(200., 100.)));
        app.world_mut().spawn((window, bevy::window::PrimaryWindow));
        let panel = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == "Blessings status").then_some(entity))
            .ok_or("blessings panel")?;
        app.world_mut()
            .entity_mut(panel)
            .insert(bevy::picking::hover::Hovered(true));
        app.update();
        let visible = app
            .world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .any(|(name, node)| {
                name.as_str() == "Blessings tooltip" && node.display == Display::Flex
            });
        assert!(visible, "hover must show the actual tooltip");
        assert!(
            app.world_mut()
                .query::<(&Name, &Text)>()
                .iter(app.world())
                .any(|(name, text)| name.as_str() == "Blessings tooltip"
                    && text.0 == "You are not protected by any blessing.")
        );
        Ok(())
    })
}

#[test]
fn blessings_dialog_server_capture_reaches_ankh_bevy_text() -> TestResult {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| -> Result<(), String> {
        let (mut app, mut commands, outbox) = super::super::tests::app().map_err(|e| e.to_string())?;
        app.world_mut()
            .resource_mut::<super::super::EquipmentWidget>()
            .blessings = true;
        outbox.bevy_cyclopedia_initialize(true, false, false);
        outbox.bevy_blessings_details_initialize();
        app.update();
        let query = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            crate::combat_input::PlayCommand::Feature(command) if command.payload == [134] => Some(command), _ => None
        }).ok_or("blessing query")?;
        assert_eq!((query.capability, query.kind), (199, 388));
        let payload = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/client-ui/src/features/0503-blessings-dialog/fixtures/server-reply.bin")).map_err(|e| e.to_string())?;
        outbox.bevy_cyclopedia_result(&GatedCommandResult { command_id: 1, server_sequence: 1, status: oteryn_session::CommandStatus::Accepted, payload });
        app.update();
        // The numbers of the next death and the promotion stand below the blessings.
        for line in [
            "Death by a creature: you lose 1000 experience points, 16% less",
            "Death by a creature: 0% chance to lose your container, 0% for each worn item.",
            "Death by a player: you lose 1000 experience points",
            "You lose your regular blessings.",
            "You lose your Twist of Fate.",
            "Skill and magic progress is protected in 100%.",
            "You have no promotion with Premium status",
        ] {
            assert_eq!(shown_texts(&mut app, line), 1, "{line}");
        }
        let world = app.world_mut();
        let frame = world.query_filtered::<&Node, With<super::Promotion>>().single(world).map_err(|e| e.to_string())?;
        assert_eq!((frame.display, frame.min_height), (Display::Flex, px(74.)));
        let button = history_button(&mut app).map_err(|e| e.to_string())?;
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert_eq!(shown_texts(&mut app, "Death by a creature"), 0);
        assert_eq!(shown_texts(&mut app, "You have no promotion"), 0);
        for event in [
            "Received: The Spark of the Phoenix",
            "Received: Twist of Fate",
            "Received: The Spiritual Shielding",
        ] {
            assert_eq!(shown_texts(&mut app, event), 1, "{event}");
        }
        // All three within one second, at the time of this computer.
        let time = super::history::local_time(1_794_776_208_935);
        assert!(time.starts_with("2026-11-1") && time.len() == 20, "{time}");
        assert_eq!(shown_texts(&mut app, &time), 3);
        Ok(())
    })?.join().map_err(|_| "blessings Bevy thread")??;
    Ok(())
}

#[test]
fn tutorial_vocation_server_capture_buttons_submit_and_close_in_bevy() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let (mut app, mut commands, outbox) =
                super::super::tests::app().map_err(|e| e.to_string())?;
            super::super::super::tutorial::install(&mut app);
            outbox.bevy_tutorial_vocation_initialize();
            app.update();
            let query = std::iter::from_fn(|| commands.try_recv().ok())
                .find_map(|command| match command {
                    crate::combat_input::PlayCommand::Feature(command) if command.kind == 6243 => {
                        Some(command)
                    }
                    _ => None,
                })
                .ok_or("offer query")?;
            assert!(query.payload.is_empty());
            let capture = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/"
            );
            let payload =
                std::fs::read(format!("{capture}offer.bin")).map_err(|e| e.to_string())?;
            outbox.bevy_tutorial_vocation_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload,
            });
            app.update();
            let button = app
                .world_mut()
                .query::<(&Text, &ChildOf)>()
                .iter(app.world())
                .find(|(text, _)| text.0 == "Select Paladin")
                .map(|(_, parent)| parent.parent())
                .ok_or("Paladin button")?;
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity: button });
            app.update();
            let confirm = app
                .world_mut()
                .query::<(&Text, &ChildOf)>()
                .iter(app.world())
                .find(|(text, _)| text.0 == "Confirm")
                .map(|(_, parent)| parent.parent())
                .ok_or("Paladin confirmation")?;
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity: confirm });
            let command = std::iter::from_fn(|| commands.try_recv().ok())
                .find_map(|command| match command {
                    crate::combat_input::PlayCommand::Feature(command) if command.kind == 6243 => {
                        Some(command)
                    }
                    _ => None,
                })
                .ok_or("choice command")?;
            assert_eq!((command.capability, command.payload), (504, vec![4]));
            let payload =
                std::fs::read(format!("{capture}selected.bin")).map_err(|e| e.to_string())?;
            outbox.bevy_tutorial_vocation_result(&GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: oteryn_session::CommandStatus::Accepted,
                payload,
            });
            app.update();
            assert!(
                !app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|text| text.0.starts_with("Select "))
            );
            Ok(())
        })?
        .join()
        .map_err(|_| "vocation Bevy thread")??;
    Ok(())
}

#[test]
fn blessings_store_button_browses_blessing_offers() -> TestResult {
    check_blessings_store_button(false, false)
}

#[test]
fn blessings_store_button_loads_category_tree_on_first_entry() -> TestResult {
    check_blessings_store_button(true, false)
}

#[test]
fn blessings_store_catalogue_refusal_explains_loading_failure() -> TestResult {
    check_blessings_store_button(false, true)
}

fn check_blessings_store_button(fresh: bool, refused: bool) -> TestResult {
    use oteryn_client_runtime::{
        cui3::store::{self as wire, StoreCataloguePage, StoreOffer, browse},
        server_mechanic::{CommandStatus, ServerMechanicResponse},
    };
    use oteryn_client_ui::store::StorePage;

    const CATEGORY: &str = "consumables.blessings";
    let (mut app, mut commands, outbox) = super::super::tests::app().map_err(|e| e.to_string())?;
    outbox.bevy_store_initialize();
    outbox.bevy_cyclopedia_initialize(true, false, false);
    app.world_mut().resource_mut::<EquipmentWidget>().blessings = true;
    let categories = [
        ("featured", "", "Home"),
        ("consumables", "", "Consumables"),
        (CATEGORY, "consumables", "Blessings"),
        ("cosmetics", "", "Cosmetics"),
    ]
    .map(|(key, parent, title)| browse::Category {
        key: key.into(),
        parent: parent.into(),
        title: title.into(),
    });
    let mut page = browse::Page {
        categories: categories.to_vec(),
        products: Vec::new(),
        next: String::new(),
        total: 100,
        transferable: 100,
        transferable_known: true,
    };
    let reply = |payload| {
        outbox.bevy_store_reply(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        });
    };
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.store_panel().browser.page.is_none());
    if !fresh {
        link.store_set_open(true);
        let crate::combat_input::PlayCommand::ServerMechanic(request) = commands.try_recv()? else {
            return Err("Store browse request".into());
        };
        assert_eq!(request.command_type, browse::COMMAND_TYPE);
        reply(page.encode().map_err(|e| format!("{e:?}"))?);
    }
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "blessings.store").then_some(entity))
        .ok_or("blessings Store control")?;
    app.world_mut().trigger(Activate { entity: button });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let store = link.store_panel();
    assert!(store.open);
    assert_eq!(store.page, StorePage::Catalogue);
    assert_eq!(store.browser.category, CATEGORY);
    let request = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|cmd| match cmd {
            crate::combat_input::PlayCommand::ServerMechanic(command)
                if command.capability == 154 =>
            {
                Some(command)
            }
            _ => None,
        })
        .ok_or("blessings Store request")?;
    let offers = [
        StoreOffer {
            offer_key: "store:blessing:the_spiritual_shielding".into(),
            title: "The Spiritual Shielding".into(),
            price: 10,
            currency: "TIBIA_COIN".into(),
        },
        StoreOffer {
            offer_key: "store:blessing:twist_of_fate".into(),
            title: "Twist of Fate".into(),
            price: 10,
            currency: "TIBIA_COIN".into(),
        },
    ];
    let catalogue = StoreCataloguePage {
        catalog_revision: "blessings-revision".into(),
        offers: offers.to_vec(),
        next_page_cursor: String::new(),
        total_coins: 100,
        transferable_coins: 100,
    };
    if fresh && request.command_type == browse::COMMAND_TYPE {
        let query = browse::Query::decode(&request.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(query.category, CATEGORY);
        assert!(query.cursor.is_empty());
        page.products = offers
            .iter()
            .map(|offer| browse::Product {
                details: None,
                category: CATEGORY.into(),
                revision: catalogue.catalog_revision.clone(),
                offer: offer.clone(),
                artwork: browse::Artwork::default(),
            })
            .collect();
        reply(page.encode().map_err(|e| format!("{e:?}"))?);
    } else {
        assert_eq!(
            request.command_type,
            wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE
        );
        let query =
            wire::decode_catalogue_request(&request.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(query.category, CATEGORY);
        assert!(query.page_cursor.is_empty());
        if refused {
            outbox.bevy_store_reply(&ServerMechanicResponse {
                command_id: 2,
                server_sequence: 2,
                status: CommandStatus::Rejected,
                payload: Vec::new(),
            });
            let console = link.chat_panel().console;
            assert!(
                console
                    .notices
                    .text(console.filters, console.display)
                    .contains("Could not load the Store catalogue. Try refreshing it.")
            );
            assert!(!link.store_panel().pending);
            return Ok(());
        }
        reply(wire::encode_catalogue_page(&catalogue).map_err(|e| format!("{e:?}"))?);
    }
    let store = link.store_panel();
    assert_eq!(store.browser.category, CATEGORY);
    let page = store.browser.page.ok_or("blessings Store products")?;
    assert_eq!(page.categories, categories);
    assert_eq!(
        page.products
            .iter()
            .map(|product| &product.offer)
            .collect::<Vec<_>>(),
        offers.iter().collect::<Vec<_>>()
    );
    assert!(link.store_select_product(1));
    let quote = link
        .store_panel()
        .catalogue
        .ok_or("selected blessing quote")?;
    assert_eq!(quote.catalog_revision, catalogue.catalog_revision);
    assert_eq!(quote.offers, [offers[1].clone()]);
    Ok(())
}

#[test]
fn xp_boost_store_button_still_browses_featured_products() -> TestResult {
    use oteryn_client_runtime::cui3::store::browse;

    let (mut app, mut commands, outbox) = super::super::tests::app().map_err(|e| e.to_string())?;
    outbox.bevy_store_initialize();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "status-xp-boost").then_some(entity))
        .ok_or("XP Boost control")?;
    app.world_mut().trigger(Activate { entity: button });
    let store = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_panel();
    assert!(store.open);
    assert_eq!(store.browser.category, "featured");
    let crate::combat_input::PlayCommand::ServerMechanic(request) = commands.try_recv()? else {
        return Err("featured Store request".into());
    };
    assert_eq!(
        (request.capability, request.command_type),
        (154, browse::COMMAND_TYPE)
    );
    let query = browse::Query::decode(&request.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(query.category, "featured");
    assert!(query.cursor.is_empty());
    Ok(())
}

#[test]
fn the_history_shows_the_refusal_before_the_first_snapshot() -> TestResult {
    let (mut app, _commands, outbox) = super::super::tests::app().map_err(|e| e.to_string())?;
    app.world_mut().resource_mut::<EquipmentWidget>().blessings = true;
    outbox.bevy_cyclopedia_initialize(true, false, false);
    outbox.bevy_blessings_details_initialize();
    app.update();
    let button = history_button(&mut app)?;
    app.world_mut().trigger(Activate { entity: button });
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Rejected,
        payload: Vec::new(),
    });
    app.update();
    app.update();
    assert_eq!(
        shown_texts(&mut app, "The server refused the blessings query"),
        1
    );
    Ok(())
}

#[test]
fn blessings_hud_requires_fresh_ownership_after_refresh_refusals() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::cyclopedia_character::blessings_dialog::{Holding, encode_holdings};
    use oteryn_session::CommandStatus::{Accepted, Rejected};

    let (mut app, mut commands, outbox) = super::super::tests::app().map_err(|e| e.to_string())?;
    app.world_mut().resource_mut::<EquipmentWidget>().blessings = true;
    outbox.bevy_cyclopedia_initialize(true, false, false);
    outbox.bevy_blessings_details_initialize();
    outbox.bevy_blessing_holdings_initialize();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        Duration::from_secs(30),
    ));

    let details = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/client-ui/src/features/0503-blessings-dialog/fixtures/server-reply.bin"
    ))
    .to_vec();
    let holdings = encode_holdings(&[Holding {
        key: "oteryn:blessing.the_spiritual_shielding".into(),
        store_copies: 1,
        held: true,
    }])
    .ok_or("holdings")?;
    for (index, (holdings_reply, details_reply)) in [
        ((Accepted, holdings.clone()), (Accepted, details)),
        ((Accepted, holdings), (Rejected, Vec::new())),
        ((Rejected, Vec::new()), (Rejected, Vec::new())),
    ]
    .into_iter()
    .enumerate()
    {
        app.update();
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::Feature(command) if command.capability == 584
        ));
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::Feature(command) if command.capability == 199 && command.payload == [134]
        ));
        let result = |offset, (status, payload)| GatedCommandResult {
            command_id: index as u64 * 2 + offset,
            server_sequence: index as u64 * 2 + offset,
            status,
            payload,
        };
        outbox.bevy_blessing_holdings_result(&result(1, holdings_reply));
        outbox.bevy_cyclopedia_result(&result(2, details_reply));

        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::ZERO,
        ));
        app.update();
        if index < 2 {
            check_counted(&mut app, ["1 (1)", "- TF 0 (0)"], true)?;
        } else {
            let world = app.world_mut();
            let mut query = world.query::<(&Name, &Text)>();
            assert!(
                !query.iter(world).any(|(name, _)| {
                    name.as_str() == "oteryn:blessing.the_spiritual_shielding"
                })
            );
            assert!(query.iter(world).any(|(name, text)| {
                name.as_str() == "Blessings tooltip" && text.0.contains("refused")
            }));
        }
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::from_secs(30),
        ));
    }
    Ok(())
}

/// The server names the held blessings but refuses how many were bought in the Store.
#[test]
fn the_window_tells_that_the_store_copies_are_not_known() -> TestResult {
    use oteryn_session::CommandStatus::{Accepted, Rejected};
    let (mut app, _commands, outbox) = super::super::tests::app().map_err(|e| e.to_string())?;
    app.world_mut().resource_mut::<EquipmentWidget>().blessings = true;
    outbox.bevy_cyclopedia_initialize(true, false, false);
    outbox.bevy_blessings_details_initialize();
    outbox.bevy_blessing_holdings_initialize();
    app.update();
    let result = |id, status, payload| GatedCommandResult {
        command_id: id,
        server_sequence: id,
        status,
        payload,
    };
    let details = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/client-ui/src/features/0503-blessings-dialog/fixtures/server-reply.bin"
    ));
    outbox.bevy_blessing_holdings_result(&result(1, Rejected, Vec::new()));
    outbox.bevy_cyclopedia_result(&result(2, Accepted, details.to_vec()));
    app.update();
    app.update();
    assert_eq!(shown_texts(&mut app, "bought in the Store"), 1);
    Ok(())
}
