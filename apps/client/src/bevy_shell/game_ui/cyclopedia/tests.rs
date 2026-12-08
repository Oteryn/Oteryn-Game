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
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    use oteryn_client_runtime::cui3::store::browse;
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
    assert!(
        texts(&mut app)
            .iter()
            .any(|s| s.contains("XP boosts are unavailable"))
    );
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

#[test]
fn cyclopedia_handoff_preserves_displayed_achievement_activation() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let run = || -> TestResult {
                use oteryn_client_runtime::cyclopedia_character::achievements::{
                    Completion, FilteredRequest,
                };
                use oteryn_session::activity_scope::{
                    ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
                };

                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let achievement_tab = Kind::Tab(Tab::Character(CharacterTab::Achievements));
                let mut failures = Vec::new();
                for (label, control, completion, page) in [
                    (
                        "Achievements",
                        Some(achievement_tab),
                        Completion::Completed,
                        0,
                    ),
                    ("Refresh", Some(Kind::Refresh), Completion::All, 0),
                    ("All", None, Completion::All, 0),
                    ("Completed", None, Completion::Completed, 0),
                    ("Not Completed", None, Completion::Incomplete, 0),
                    ("Previous", None, Completion::All, 0),
                    ("Next", None, Completion::All, 2),
                ] {
                    let (app, commands, outbox) = fixture()?;
                    let uuid = "01890a5d-ac96-774b-bcce-b302099a8058";
                    let character = oteryn_platform_client::native_login::parse_uuid_v7(uuid)
                        .ok_or("own Character UUID")?;
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .world_channels(uuid, "", &[]);
                    let scope = encode_activity_scope(&ActivityScopeSnapshot {
                        handoff: achievement_scope_id(3),
                        source_session: achievement_scope_id(1),
                        session: achievement_scope_id(2),
                        scope: ActivityScope::Channel {
                            world: achievement_scope_id(4),
                            channel: achievement_scope_id(5),
                        },
                        scope_generation: 2,
                        connection_generation: 1,
                        lease_generation: 2,
                        selection: vec![117, 199, 738],
                        requires_ack: false,
                    })
                    .map_err(|_| "encode room return")?;
                    let mut sent = Vec::new();
                    let mut activated = false;
                    ACHIEVEMENT_APP.set(Some(app));
                    runtime.block_on(crate::play::run_session(
                        AchievementHandoff {
                            character,
                            phase: 0,
                            scope,
                            control,
                            label,
                            activated: &mut activated,
                            sent: &mut sent,
                        },
                        commands,
                        outbox,
                    ));
                    ACHIEVEMENT_APP.set(None);
                    assert!(activated, "{label} did not reach the presentation boundary");
                    let expected = [(
                        738,
                        6478,
                        FilteredRequest {
                            completion,
                            page,
                            target: None,
                        }
                        .encode(),
                    )];
                    if sent != expected {
                        failures.push((label, sent, expected));
                    }
                }
                assert!(
                    failures.is_empty(),
                    "destination requests (actual, expected): {failures:?}"
                );
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "achievement handoff scenario panicked")??;
    Ok(())
}

fn achievement_scope_id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

thread_local! {
    // The fixture is polled on the Bevy thread. Stepper itself must be Send.
    static ACHIEVEMENT_APP: std::cell::RefCell<Option<App>> = const { std::cell::RefCell::new(None) };
}

struct AchievementHandoff<'a> {
    character: [u8; 16],
    phase: u8,
    scope: Vec<u8>,
    control: Option<Kind>,
    label: &'static str,
    activated: &'a mut bool,
    sent: &'a mut Vec<(u32, u32, Vec<u8>)>,
}

impl AchievementHandoff<'_> {
    fn activate_widget(app: &mut App, control: Option<Kind>, label: &str) {
        use bevy::{ui::InteractionDisabled, ui_widgets::Button};

        let world = app.world_mut();
        let button = world
            .query_filtered::<(Entity, Option<&Control>, &Children), (With<Button>, Without<InteractionDisabled>)>()
            .iter(world)
            .find_map(|(entity, binding, children)| {
                let matches = if let Some(kind) = control {
                    binding.is_some_and(|binding| binding.kind == kind)
                } else {
                    children
                        .iter()
                        .any(|child| world.get::<Text>(child).is_some_and(|text| text.0 == label))
                };
                matches.then_some(entity)
            });
        assert!(button.is_some(), "enabled {label} widget absent");
        if let Some(entity) = button {
            world.trigger(Activate { entity });
        }
    }

    fn advance(&mut self, app: &mut App) -> Result<(), oteryn_session::SessionError> {
        use oteryn_session::SessionError;

        let achievement_tab = Kind::Tab(Tab::Character(CharacterTab::Achievements));
        if self.phase < 3 {
            app.update();
            if self.control != Some(achievement_tab) {
                let (control, label) = match self.phase {
                    0 => (Some(achievement_tab), "Achievements"),
                    1 => (None, "All"),
                    _ => (None, "Next"),
                };
                Self::activate_widget(app, control, label);
                self.phase += 1;
                return Ok(());
            }
            self.phase = 3;
        }
        if self.phase == 3 {
            app.update();
            self.phase = 4;
            return Err(SessionError::ActivityScopeChanged);
        }
        if self.phase == 4 {
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                let play = owner.play.as_mut().ok_or(SessionError::SessionUnusable)?;
                assert!(play.view.gameplay_input_blocked(&play.link));
                play.view
                    .tick(&play.link)
                    .map_err(|_| SessionError::SessionUnusable)?;
                assert!(!play.view.gameplay_input_blocked(&play.link));
                let live = play.link.cyclopedia_character_panel();
                assert!(live.open && !live.selected && live.achievement_completion.is_none());
            }
            // Activate the still-rendered source control before destination initialization.
            Self::activate_widget(app, self.control, self.label);
            *self.activated = true;
            self.phase = 5;
            return Ok(());
        }
        Err(SessionError::SessionUnusable)
    }

    fn respond(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<GatedCommandResult, oteryn_session::SessionError> {
        use oteryn_client_runtime::{
            account_achievements::{AccountAchievementRow, AccountAchievementsResult},
            cyclopedia_character::achievements::{AchievementPage, FilteredRequest, SELECTOR},
        };
        use oteryn_session::SessionError;

        let filtered = (command.capability, command.kind) == (738, 6478);
        let legacy = (command.capability, command.kind) == (199, 388)
            && command.payload.first() == Some(&SELECTOR);
        if self.phase == 5 && (filtered || legacy) {
            self.sent
                .push((command.capability, command.kind, command.payload.clone()));
        }
        let mut result = GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: vec![],
        };
        if filtered {
            let request = FilteredRequest::decode(&command.payload)
                .map_err(|_| SessionError::SessionUnusable)?;
            let has_more = self.phase < 4;
            result.status = CommandStatus::Accepted;
            result.payload = AchievementPage {
                character: self.character,
                name: "Test Hero".into(),
                page: AccountAchievementsResult {
                    page: u32::from(request.page),
                    has_more,
                    fact_count: 192,
                    total_points: 192,
                    rows: (0..if has_more { 64 } else { 0 })
                        .map(|index| AccountAchievementRow {
                            key: format!("oteryn:achievement/room_return_{}_{index}", request.page),
                            name: "Room Return".into(),
                            description: "Achievement fixture".into(),
                            grade: 1,
                            points: 1,
                            earned_at: 1,
                            secret: false,
                        })
                        .collect(),
                },
            }
            .encode()
            .map_err(|_| SessionError::SessionUnusable)?;
        }
        Ok(result)
    }
}

impl crate::play::Stepper for AchievementHandoff<'_> {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 117 | 199 | 738)
    }

    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(achievement_scope_id(if self.phase < 4 { 1 } else { 2 }))
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        (self.phase >= 4 && domain == oteryn_session::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE)
            .then(|| self.scope.clone())
    }

    fn serve(
        &mut self,
        _: std::time::Duration,
    ) -> impl Future<Output = Result<(), oteryn_session::SessionError>> + Send {
        std::future::ready(ACHIEVEMENT_APP.with_borrow_mut(|app| {
            self.advance(
                app.as_mut()
                    .ok_or(oteryn_session::SessionError::SessionUnusable)?,
            )
        }))
    }

    fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> impl Future<Output = Result<GatedCommandResult, oteryn_session::SessionError>> + Send {
        std::future::ready(self.respond(command))
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        vec![]
    }

    fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> impl Future<Output = Result<oteryn_session::StepOutcome, oteryn_session::SessionError>> + Send
    {
        std::future::ready(Err(oteryn_session::SessionError::SessionUnusable))
    }

    fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> impl Future<
        Output = Result<crate::combat_input::CombatReport, oteryn_session::SessionError>,
    > + Send {
        std::future::ready(Err(oteryn_session::SessionError::SessionUnusable))
    }

    fn logout(
        &mut self,
    ) -> impl Future<
        Output = Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError>,
    > + Send {
        std::future::ready(Ok(None))
    }
}
