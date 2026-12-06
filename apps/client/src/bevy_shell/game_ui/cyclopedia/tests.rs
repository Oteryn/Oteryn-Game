use super::cyclopedia::{self, Control, Kind, Tab};
use crate::{
    bevy_shell::owner::{ActivePlay, HostOwner, Phase},
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_runtime::{
    cyclopedia_character::{CharacterTab, DeathDetails, GeneralStats, TabExtension, TabView},
    raw_feature::{CommandStatus, GatedCommandResult},
};
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with(|_| {})
}
fn fixture_with(configure: impl FnOnce(&mut App)) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_cyclopedia_initialize(true, true, true);
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::modal::install(&mut app);
    cyclopedia::install(&mut app);
    configure(&mut app);
    app.update();
    open_cyclopedia(&mut app)?;
    Ok((app, commands, outbox))
}

fn open_cyclopedia(app: &mut App) -> TestResult {
    let event = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(24)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[event], false);
    app.update();
    Ok(())
}
fn command(
    outbox: &Outbox,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<oteryn_client_runtime::raw_feature::FeatureCommand, Box<dyn std::error::Error>> {
    let PlayCommand::Feature(command) = outbox.poll_cyclopedia_command(commands)? else {
        return Err("expected feature command".into());
    };
    assert_eq!(command.capability, 199);
    Ok(command)
}
fn response(outbox: &Outbox, payload: Vec<u8>) {
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    });
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
        .ok_or("control absent")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect()
}
#[test]
fn cyclopedia_tab_requests_data() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    assert_eq!(command(&outbox, &mut commands)?.payload, [1, 0, 0, 20]);
    let expected_tabs: [(Tab, &[u8]); 13] = [
        (Tab::General, &[1, 0, 0, 20]),
        (Tab::Character(CharacterTab::Offence), &[8, 0, 0, 20]),
        (Tab::Character(CharacterTab::Defence), &[9, 0, 0, 20]),
        (Tab::Character(CharacterTab::Misc), &[10, 0, 0, 20]),
        (Tab::Character(CharacterTab::RecentDeaths), &[2, 0, 0, 20]),
        (Tab::Character(CharacterTab::RecentPvpKills), &[3, 0, 0, 20]),
        (Tab::Character(CharacterTab::Achievements), &[128, 0]),
        (Tab::Items, &[130, 0, 0]),
        (Tab::Character(CharacterTab::Appearances), &[129, 0, 0]),
        (Tab::Familiars, &[129, 0, 0]),
        (Tab::Character(CharacterTab::StoreSummary), &[6, 0, 0, 20]),
        (Tab::Character(CharacterTab::Inspection), &[132]),
        (Tab::Badges, &[0xf0, 0]),
    ];
    for (tab, expected) in expected_tabs {
        response(&outbox, vec![]); // Refusal/invalid response releases the existing pending owner.
        app.update();
        click(&mut app, Kind::Tab(tab))?;
        let actual = command(&outbox, &mut commands)?;
        assert_eq!(actual.kind, if tab == Tab::Badges { 387 } else { 388 });
        assert_eq!(actual.payload, expected);
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
fn parent_of_caption(app: &mut App, caption: &str) -> Option<Entity> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
}

#[test]
fn cyclopedia_character_tabs_include_titles() -> TestResult {
    let (mut app, _, _) = fixture()?;
    let button = parent_of_caption(&mut app, "Titles").ok_or("Titles tab missing")?;
    assert!(app.world().get::<Control>(button).is_some());
    Ok(())
}

#[test]
fn cyclopedia_titles_tab_shows_form_and_sends_select_request() -> TestResult {
    use bevy::text::EditableText;
    use oteryn_client_runtime::character_info_panel::{
        CharacterInfoOperation, CharacterTitle, encode_operation,
    };
    let (mut app, mut commands, outbox) = fixture_with(super::feature_forms::install)?;
    outbox.bevy_character_info_selected();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();

    let button = parent_of_caption(&mut app, "Titles").ok_or("Titles tab missing")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "Search"));
    let PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("title query missing".into());
    };
    assert_eq!((query.capability, query.kind), (97, 113));
    assert_eq!(query.payload.first(), Some(&0));

    let title = *CharacterTitle::ALL
        .iter()
        .min_by_key(|title| title.name())
        .ok_or("no titles")?;
    // Self reply with one earned title and no current selection.
    let mut payload = vec![0; 69];
    payload.extend([1, title.id(), 0]);
    outbox.bevy_properties_result(
        &query,
        &GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        },
    );
    app.update();

    let fields = parent_of_caption(&mut app, "Title row").ok_or("Title row label missing")?;
    let mut ancestors = std::iter::successors(Some(fields), |entity| {
        app.world().get::<ChildOf>(*entity).map(ChildOf::parent)
    });
    assert!(ancestors.any(|entity| {
        app.world()
            .get::<Name>(entity)
            .is_some_and(|name| name.as_str() == "cyclopedia.page")
    }));
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains(&format!("\n1. {} — Earned", title.name())))
    );
    let row = app
        .world()
        .get::<Children>(fields)
        .ok_or("form fields missing")?
        .iter()
        .filter(|entity| app.world().get::<EditableText>(*entity).is_some())
        .nth(2)
        .ok_or("title row field missing")?;
    *app.world_mut()
        .get_mut::<EditableText>(row)
        .ok_or("title row field missing")? = EditableText::new("1");

    let use_selected = parent_of_caption(&mut app, "Use selected").ok_or("Use selected missing")?;
    app.world_mut().trigger(Activate {
        entity: use_selected,
    });
    app.update();
    let PlayCommand::Feature(select) = outbox.poll_cyclopedia_command(&mut commands)? else {
        return Err("title selection missing".into());
    };
    assert_eq!((select.capability, select.kind), (97, 113));
    assert_eq!(
        select.payload,
        encode_operation(CharacterInfoOperation::Select(Some(title)))
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn cyclopedia_renders_general_stats() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    assert!(!texts(&mut app).iter().any(|t| t == "Level: 42"));
    let payload = TabView::GeneralStats(GeneralStats {
        level: 42,
        experience: 987654,
        magic_level: 9,
        skills: [11, 12, 13, 14, 15, 16, 17],
        stamina_minutes: 125,
        offline_training_minutes: 60,
        last_vitals: Some((444, 222)),
    })
    .encode_extended(&TabExtension {
        vocation_id: Some(6),
        deaths: None,
    })
    .map_err(|_| "encode")?;
    response(&outbox, payload);
    app.update();
    let rows = texts(&mut app);
    for expected in [
        "Level: 42",
        "Experience: 987654",
        "Health (last saved): 444",
        "Mana (last saved): 222",
        "Stamina: 2:05",
        "Vocation: Knight",
    ] {
        assert!(
            rows.iter().any(|row| row == expected),
            "missing {expected}: {rows:?}"
        );
    }
    Ok(())
}
#[test]
fn cyclopedia_death_rows() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::RecentDeaths)),
    )?;
    assert_eq!(command(&outbox, &mut commands)?.payload, [2, 0, 0, 20]);
    response(
        &outbox,
        TabView::RecentDeaths(vec![(1700000000123, "Died by a dragon".into())])
            .encode_extended(&TabExtension {
                vocation_id: None,
                deaths: Some(vec![DeathDetails {
                    level: 41,
                    killer: "dragon".into(),
                    most_damage: "dragon".into(),
                    unjustified: false,
                }]),
            })
            .map_err(|_| "encode deaths")?,
    );
    app.update();
    let rows = texts(&mut app);
    assert!(
        rows.iter().any(|row| row.contains("1700000000123")
            && row.contains("Died by a dragon")
            && row.contains("dragon")
            && row.contains("41")),
        "{rows:?}"
    );
    Ok(())
}

#[test]
fn cyclopedia_sends_queued_tab_on_reply_and_removes_closed_controls() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::RecentDeaths)),
    )?;
    assert!(commands.try_recv().is_err());
    response(&outbox, vec![]);
    let request = command(&outbox, &mut commands)?;
    let query = oteryn_client_runtime::cyclopedia_character::decode_tab_request(&request.payload)
        .map_err(|_| "queued character tab request")?;
    assert_eq!(query.tab, CharacterTab::RecentDeaths);
    app.update();
    click(&mut app, Kind::Close)?;
    assert!(
        app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .next()
            .is_none()
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn cyclopedia_renders_item_and_appearance_names_from_replies() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{gallery, items};
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Items))?;
    assert_eq!(command(&outbox, &mut commands)?.payload, items::request(0));
    response(
        &outbox,
        items::Page {
            offset: 0,
            total: 1,
            rows: vec![items::Row {
                definition: "oteryn:item/sword".into(),
                quantities: [1, 2, 3, 4],
            }],
        }
        .encode()
        .map_err(|_| "encode items")?,
    );
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|row| row.contains("oteryn:item/sword")
                && row.contains("Inventory: 1")
                && row.contains("Inbox: 4"))
    );
    click(&mut app, Kind::HoldingsLayout)?;
    assert!(
        app.world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .any(|(name, node)| name.as_str() == "cyclopedia.holdings"
                && node.display == Display::Grid)
    );
    assert!(
        texts(&mut app)
            .iter()
            .any(|row| row.contains("oteryn:item/sword"))
    );
    click(&mut app, Kind::HoldingsLayout)?;
    assert!(commands.try_recv().is_err());
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Appearances)),
    )?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    response(
        &outbox,
        gallery::Page {
            offset: 0,
            total: 1,
            entries: vec![gallery::Entry {
                kind: gallery::Kind::Mount,
                key: "oteryn:mount/bear".into(),
                look_type: 12,
            }],
        }
        .encode()
        .map_err(|_| "encode gallery")?,
    );
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|row| row.contains("oteryn:mount/bear") && row.contains("Mount"))
    );
    Ok(())
}

#[test]
fn cyclopedia_collects_achievement_pages() -> TestResult {
    use oteryn_client_runtime::{
        account_achievements::{AccountAchievementRow, AccountAchievementsResult},
        cyclopedia_character::achievements::{AchievementPage, AchievementRequest},
    };
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Achievements)),
    )?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        AchievementRequest {
            page: 0,
            target: None
        }
        .encode()
    );
    for (page, name) in [(0, "First discovery"), (1, "Second discovery")] {
        response(
            &outbox,
            AchievementPage {
                character: [7; 16],
                name: "Explorer".into(),
                page: AccountAchievementsResult {
                    total_points: 65,
                    fact_count: 65,
                    page,
                    has_more: page == 0,
                    rows: (0..if page == 0 { 64 } else { 1 })
                        .map(|index| AccountAchievementRow {
                            key: format!("oteryn:achievement/discovery_{page}_{index}"),
                            name: name.into(),
                            description: "A confirmed discovery".into(),
                            grade: 1,
                            points: 1,
                            earned_at: 1700000000123,
                            secret: false,
                        })
                        .collect(),
                },
            }
            .encode()
            .map_err(|_| "encode achievements")?,
        );
        app.update();
        if page == 0 {
            assert_eq!(
                command(&outbox, &mut commands)?.payload,
                AchievementRequest {
                    page: 1,
                    target: None
                }
                .encode()
            );
        }
    }
    let rows = texts(&mut app);
    for name in ["First discovery", "Second discovery"] {
        assert!(rows.iter().any(|row| row.contains(name)), "{rows:?}");
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn cyclopedia_shortcut_route_does_not_open_the_unported_blessings_window() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    let event = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(69)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)
            .with(oteryn_input_actions::Modifier::Alt)
            .with(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[event], false);
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        !owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_character_panel()
            .blessings
            .open
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn cyclopedia_reopened_while_pending_sends_its_tab_once_the_builder_accepts() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    assert_eq!(command(&outbox, &mut commands)?.payload, [1, 0, 0, 20]);
    // Close and reopen before the reply: the retained builder refuses the first request.
    {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .window_toggle("0199-cyclopedia-character-open", &[]);
    }
    app.update();
    let reopen = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(24)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[reopen], false);
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "builder must refuse while pending"
    );
    response(&outbox, vec![]);
    app.update();
    assert_eq!(command(&outbox, &mut commands)?.payload, [1, 0, 0, 20]);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn cyclopedia_familiar_page_is_reachable_and_distinguishes_catalogue_from_unlocks() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::gallery;
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    let caption = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find_map(|(entity, text)| (text.0 == "Familiars").then_some(entity))
        .ok_or("Familiars tab absent")?;
    let button = app
        .world()
        .get::<ChildOf>(caption)
        .ok_or("tab parent")?
        .parent();
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    response(
        &outbox,
        gallery::Page {
            offset: 0,
            total: 2,
            entries: vec![
                gallery::Entry {
                    kind: gallery::Kind::Mount,
                    key: "oteryn:mount/bear".into(),
                    look_type: 12,
                },
                gallery::Entry {
                    kind: gallery::Kind::Familiar,
                    key: "oteryn:familiar/sorcerer".into(),
                    look_type: 13,
                },
            ],
        }
        .encode()
        .map_err(|_| "gallery encode")?,
    );
    app.update();
    let rows = texts(&mut app);
    assert!(
        rows.iter()
            .any(|row| row.contains("oteryn:familiar/sorcerer"))
    );
    assert!(!rows.iter().any(|row| row.contains("oteryn:mount/bear")));
    assert!(rows.iter().any(|row| row.contains("not account unlocks")));
    click(&mut app, Kind::Refresh)?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    Ok(())
}

include!("holdings_cases.rs");

#[test]
fn character_stat_shortcuts_open_wheel_and_blessings() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Wheel)?;
    let owner = app.world().non_send::<HostOwner>();
    assert!(owner.play.as_ref().ok_or("play")?.link.wheel_panel().open);
    let (mut app, mut commands, outbox) = fixture()?;
    app.init_resource::<super::hud::EquipmentWidget>();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Character(CharacterTab::Defence)))?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Blessings)?;
    assert!(
        app.world()
            .resource::<super::hud::EquipmentWidget>()
            .blessings
    );
    Ok(())
}

#[test]
fn general_stats_opens_store_filtered_to_xp_boosts() -> TestResult {
    use oteryn_client_runtime::cui3::store::browse;

    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_store_initialize();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::XpBoost)?;
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner.play.as_ref().ok_or("play")?.link.store_panel();
    assert!(panel.open);
    assert_eq!(panel.browser.search, "XP Boost");
    let PlayCommand::ServerMechanic(request) = commands.try_recv()? else {
        return Err("expected Store browse command".into());
    };
    assert_eq!(request.command_type, browse::COMMAND_TYPE);
    let query = browse::Query::decode(&request.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(query.search, "XP Boost");
    app.update();
    outbox.bevy_store_reply(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: browse::Page {
                categories: vec![],
                products: vec![],
                next: String::new(),
                total: 0,
                transferable: 0,
                transferable_known: true,
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    app.update();
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    assert!(play.link.cyclopedia_character_panel().open);
    assert!(!play.link.store_panel().open);
    assert_eq!(play.link.store_panel().browser.search, "XP Boost");
    assert!(
        texts(&mut app)
            .iter()
            .any(|s| s.contains("XP boosts are unavailable"))
    );
    Ok(())
}

#[test]
fn cyclo5_store_refused_cyclopedia_xp_boost_does_not_close_cyclopedia() -> TestResult {
    use oteryn_client_runtime::cui3::store::{StoreOffer, browse, cosmetic_tokens};
    use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;

    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_store_initialize();
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.store_browse("featured", "", 0, 0);
    assert!(
        matches!(commands.try_recv()?, PlayCommand::ServerMechanic(command) if command.command_type == browse::COMMAND_TYPE)
    );
    let retained = browse::Page {
        categories: vec![browse::Category {
            key: "featured".into(),
            parent: String::new(),
            title: "Featured".into(),
        }],
        products: vec![browse::Product {
            category: "featured".into(),
            revision: "other".into(),
            artwork: browse::Artwork::default(),
            offer: StoreOffer {
                offer_key: "store:other".into(),
                title: "Other offer".into(),
                price: 5,
                currency: "TIBIA_COIN".into(),
            },
        }],
        next: String::new(),
        total: 100,
        transferable: 0,
        transferable_known: false,
    };
    outbox.bevy_store_reply(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: retained.encode().map_err(|error| format!("{error:?}"))?,
    });
    assert!(!link.store_panel().open);
    outbox.bevy_store_tokens_initialize();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::XpBoost)?;
    let PlayCommand::ServerMechanic(request) = commands.try_recv()? else {
        return Err("expected Store browse command".into());
    };
    assert_eq!(request.command_type, browse::COMMAND_TYPE);
    let query = browse::Query::decode(&request.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(query.search, "XP Boost");
    outbox.bevy_store_reply(&ServerMechanicResponse {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });

    // Deliver the first-open balance refresh before Cyclopedia observes the refusal.
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(link.store_panel().token_balance_refresh);
    link.store_request(cosmetic_tokens::BALANCE, vec![]);
    let PlayCommand::ServerMechanic(balance) = commands.try_recv()? else {
        return Err("expected Store token balance command".into());
    };
    assert_eq!(balance.command_type, cosmetic_tokens::BALANCE);
    app.update();
    outbox.bevy_store_reply(&ServerMechanicResponse {
        command_id: 3,
        server_sequence: 3,
        status: CommandStatus::Accepted,
        payload: 17_u64.to_le_bytes().to_vec(),
    });
    app.update();
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert_eq!(link.store_panel().cosmetic_tokens, Some(17));
    assert!(link.cyclopedia_character_panel().open);
    assert!(link.store_panel().open);
    assert_eq!(link.store_panel().browser.page, Some(retained));
    Ok(())
}

#[test]
fn subject_navigation_opens_items_and_returns_to_character() -> TestResult {
    use super::cyclopedia_navigation::{Destination, Subject, SubjectButton};
    let (mut app, mut commands, outbox) = fixture()?;
    super::cyclopedia_items::install(&mut app);
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    for (from, to) in [
        (Subject::Character, Destination::Open(Subject::Items)),
        (Subject::Items, Destination::Back),
    ] {
        let entity = app
            .world_mut()
            .query::<(Entity, &SubjectButton)>()
            .iter(app.world())
            .find_map(|(entity, b)| (b.from == from && b.to == to).then_some(entity))
            .ok_or("subject link")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert_eq!(
            link.inspection_panel().catalogue_open,
            from == Subject::Character
        );
        assert_eq!(
            link.cyclopedia_character_panel().open,
            from == Subject::Items
        );
    }
    click(&mut app, Kind::Encyclopedia)?;
    let back = app
        .world_mut()
        .query::<(Entity, &SubjectButton)>()
        .iter(app.world())
        .find_map(|(e, b)| (b.from == Subject::Items && b.to == Destination::Back).then_some(e))
        .ok_or("previous subject")?;
    app.world_mut().trigger(Activate { entity: back });
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_character_panel()
            .open
    );
    Ok(())
}

#[test]
fn magical_archive_subject_opens_the_spellbook_and_returns_to_character() -> TestResult {
    let (mut app, mut commands, outbox) = fixture_with(|app| {
        app.add_message::<bevy::input::keyboard::KeyboardInput>();
        super::journal::install(app);
    })?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    outbox.bevy_journal_spellbook_select();
    app.update();
    for (caption, open) in [("Magical Archive", true), ("Back", false)] {
        let button = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(label, parent)| {
                (label.0 == caption
                    && app
                        .world()
                        .get::<super::cyclopedia_navigation::SubjectButton>(parent.parent())
                        .is_some())
                .then_some(parent.parent())
            })
            .ok_or("missing archive subject navigation")?;
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        app.update();
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert_eq!(link.spellbook_window_open(), open);
        assert_eq!(link.cyclopedia_character_panel().open, !open);
        if open {
            assert!(
                texts(&mut app)
                    .iter()
                    .any(|text| text == "Spellbook — Magical Archive")
            );
        }
    }
    Ok(())
}

#[path = "opening_cases.rs"]
mod opening_cases;

#[path = "report_cases.rs"]
mod report_cases;

#[test]
fn offence_spell_modifiers_requests_and_displays_spell_sources() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{
        combat::CombatStats,
        offence::{Augment, Effect, PAGE_SIZE, Page, Query, Snapshot, Source, SourceKind},
    };

    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Character(CharacterTab::Offence)))?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();

    let button =
        parent_of_caption(&mut app, "Spell modifiers").ok_or("spell modifiers control absent")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    let request = command(&outbox, &mut commands)?;
    assert_eq!(request.kind, 388);
    let query = Query::decode(&request.payload).map_err(|_| "spell augment selector absent")?;
    assert_eq!(query, Query::default());

    let stats = CombatStats::new(CharacterTab::Offence, 123, 4, 5).map_err(|_| "stats")?;
    let facts = Snapshot {
        known_sources: SourceKind::Wheel.bit(),
        sources: vec![Source {
            kind: SourceKind::Wheel,
            slot: 0,
            key: "Current Wheel".into(),
        }],
        rows: std::iter::once("Energy Wave".to_owned())
            .chain((1..=PAGE_SIZE).map(|i| format!("Spell {i:03}")))
            .map(|spell| Augment {
                source: 0,
                spell,
                effect: Effect::Cooldown,
                value: 4000,
            })
            .collect(),
    };
    let reply = |query| {
        Page::from_snapshot([2; 16], query, stats.clone(), Some(facts.clone()))
            .and_then(|page| page.encode())
            .map_err(|_| "augment reply")
    };

    response(&outbox, reply(query)?);
    app.update();
    let rendered = texts(&mut app).join("\n");
    assert!(rendered.contains("Energy Wave"), "{rendered}");
    assert!(rendered.contains("4000 ms reduction"), "{rendered}");
    assert!(rendered.contains("Current Wheel"), "{rendered}");

    click(&mut app, Kind::Next)?;
    let next = command(&outbox, &mut commands)?;
    let next_query = Query::decode(&next.payload).map_err(|_| "expected augment next page")?;
    assert_eq!(next_query, Query { page: 1, ..query });
    response(&outbox, reply(next_query)?);
    app.update();
    let rendered = texts(&mut app).join("\n");
    assert!(
        rendered.contains(&format!("Spell {PAGE_SIZE:03}")),
        "{rendered}"
    );
    assert!(!rendered.contains("Energy Wave"), "{rendered}");
    Ok(())
}

#[test]
fn character_reentry_generation_fences_delayed_old_achievement_tab_reply() -> TestResult {
    // audit row L12-222
    use oteryn_client_runtime::{
        account_achievements::{AccountAchievementRow, AccountAchievementsResult},
        cyclopedia_character::achievements::AchievementPage,
    };
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Achievements)),
    )?;
    let _old_request = command(&outbox, &mut commands)?;
    outbox.bevy_cyclopedia_initialize(true, true, true);
    response(
        &outbox,
        AchievementPage {
            character: [7; 16],
            name: "Old profile".into(),
            page: AccountAchievementsResult {
                total_points: 1,
                fact_count: 1,
                page: 0,
                has_more: false,
                rows: vec![AccountAchievementRow {
                    key: "oteryn:achievement/audit_old".into(),
                    name: "Delayed old achievement".into(),
                    description: "stale".into(),
                    grade: 1,
                    points: 1,
                    earned_at: 1,
                    secret: false,
                }],
            },
        }
        .encode()
        .map_err(|_| "achievement encoding")?,
    );
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_character_panel();
    // Observed defect: initialization has no generation token, so the old reply remains accepted.
    assert!(panel.achievements.page.as_ref().is_some_and(|page| {
        page.rows
            .iter()
            .any(|row| row.name == "Delayed old achievement")
    }));
    Ok(())
}

#[path = "displayed_page_cases.rs"]
mod displayed_page_cases;
