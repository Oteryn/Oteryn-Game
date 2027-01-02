use super::*;

#[test]
fn castable_toggles_using_retained_filter_despite_stale_editors() -> Result {
    let (mut owner, mut commands, outbox) = host()?;
    outbox.bevy_hud_skills_fixture()?;
    outbox.bevy_journal_spellbook_select();
    open_spells(&mut owner);
    commands.try_recv()?;
    outbox.bevy_journal_spellbook_result(&result(
        Page {
            page: 0,
            total: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    ));
    let key = Key {
        generation: owner.generation(),
        tab: Tab::Spells,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    let values = actions::Values::default();
    for expected in [30, 0] {
        assert!(actions::perform(
            &mut owner,
            &mut state,
            Action {
                key,
                kind: Kind::Castable
            },
            &values
        ));
        let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
            return Err("query".into());
        };
        let query = SpellQuery::decode(&command.payload).ok_or("query decode")?;
        assert_eq!(query.max_level, expected);
        outbox.bevy_journal_spellbook_result(&result(
            Page {
                page: 0,
                total: 0,
                entries: vec![],
            }
            .encode()
            .ok_or("page")?,
        ));
    }
    Ok(())
}

#[test]
fn spellbook_delayed_page_a_never_paints_over_filtered_page_b() -> Result {
    // audit row L12-208
    let (mut owner, mut commands, outbox) = host()?;
    outbox.bevy_hud_skills_fixture()?;
    outbox.bevy_journal_spellbook_select();
    open_spells(&mut owner);
    commands.try_recv()?;
    outbox.bevy_journal_spellbook_result(&result(
        Page {
            page: 0,
            total: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    ));
    let key = Key {
        generation: owner.generation(),
        tab: Tab::Spells,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    let values = actions::Values::default();
    for expected in [30, 0] {
        assert!(actions::perform(
            &mut owner,
            &mut state,
            Action {
                key,
                kind: Kind::Castable
            },
            &values
        ));
        let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
            return Err("query".into());
        };
        let query = SpellQuery::decode(&command.payload).ok_or("query decode")?;
        assert_eq!(query.max_level, expected);
        outbox.bevy_journal_spellbook_result(&result(
            Page {
                page: 0,
                total: 0,
                entries: vec![],
            }
            .encode()
            .ok_or("page")?,
        ));
    }
    Ok(())
}

#[test]
fn castable_updates_level_editors_before_later_search() -> Result {
    let (mut owner, mut commands, outbox) = host()?;
    outbox.bevy_hud_skills_fixture()?;
    outbox.bevy_journal_spellbook_select();
    open_spells(&mut owner);
    commands.try_recv()?;
    outbox.bevy_journal_spellbook_result(&result(
        Page {
            page: 0,
            total: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    ));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    change(&mut app, "archive.castable", true)?;
    app.update();
    let page = result(
        Page {
            page: 0,
            total: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    );
    let mut level = || -> std::result::Result<u32, Box<dyn std::error::Error>> {
        let command = outbox
            .fixture_feature_command(commands.try_recv()?)
            .ok_or("query")?;
        outbox.bevy_journal_spellbook_result(&page);
        Ok(SpellQuery::decode(&command.payload)
            .ok_or("query decode")?
            .max_level)
    };
    assert_eq!(level()?, 30);
    app.update();
    let castable = control(&mut app, "archive.castable")?;
    assert!(app.world().get::<Checked>(castable).is_some());
    search(&mut app, "mend")?;
    assert_eq!(level()?, 30, "the search dropped the level");
    Ok(())
}

#[test]
fn fallback_filter_controls_and_search_preserve_selections() -> Result {
    let (mut owner, mut commands, outbox) = host()?;
    confirm_elite_knight(&owner, &mut commands, &outbox)?;
    outbox.bevy_journal_catalogue(
        oteryn_session::spell_catalog::encode_catalog(&[]).map_err(|_| "catalogue")?,
    )?;
    open_spells(&mut owner);
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(link.spell_catalog_search("", "", "2", true, "knight"));
    let key = Key {
        generation: owner.generation(),
        tab: Tab::Spells,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    assert!(actions::perform(
        &mut owner,
        &mut state,
        Action {
            key,
            kind: Kind::Search
        },
        &actions::Values {
            search: "mend".into(),
        }
    ));
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .spell_catalog_panel();
    assert_eq!(panel.group, Some(2));
    assert!(panel.learned_only);
    assert_eq!(panel.vocation.as_deref(), Some("knight"));
    for kind in [Kind::LearnedOnly, Kind::Vocation(5), Kind::Group(1)] {
        assert!(actions::perform(
            &mut owner,
            &mut state,
            Action { key, kind },
            &actions::Values::default()
        ));
    }
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    for name in ["archive.vocation", "archive.group", "archive.learned"] {
        control(&mut app, name)?;
    }
    // The character's own catalogue does not say which spells are premium.
    assert!(control(&mut app, "archive.premium").is_err());
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .spell_catalog_search("", "", "", false, "");
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.kind, Kind::MyVocation).then_some(entity))
        .ok_or("catalogue my vocation")?;
    for expected in [Some("elite_knight"), None] {
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        let catalogue = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .spell_catalog_panel();
        assert_eq!(catalogue.vocation.as_deref(), expected);
    }
    Ok(())
}

#[test]
fn spell_list_my_vocation_uses_confirmed_character() -> Result {
    for cached in [true, false] {
        let (mut owner, mut commands, outbox) = host()?;
        if cached {
            confirm_elite_knight(&owner, &mut commands, &outbox)?;
        } else {
            outbox.bevy_cyclopedia_initialize(true, true, false);
        }
        outbox.bevy_journal_view_other_character();
        assert!(
            owner
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .cyclopedia_character_request(oteryn_client_ui::cyclopedia_character::Intent::Tab)
        );
        commands.try_recv()?;
        outbox.bevy_cyclopedia_result(&result(
            oteryn_client_runtime::cyclopedia_character::TabView::GeneralStats(Default::default())
                .encode_extended(&oteryn_client_runtime::cyclopedia_character::TabExtension {
                    vocation_id: Some(4),
                    deaths: None,
                })
                .map_err(|_| "foreign stats")?,
        ));
        outbox.bevy_journal_spellbook_select();
        open_spells(&mut owner);
        commands.try_recv()?;
        outbox.bevy_journal_spellbook_result(&result(
            Page {
                page: 0,
                total: 0,
                entries: vec![],
            }
            .encode()
            .ok_or("page")?,
        ));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InputFocus>()
            .add_message::<bevy::input::keyboard::KeyboardInput>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        let button = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == "My vocation").then_some(parent.parent()))
            .ok_or("my vocation control")?;
        app.world_mut().trigger(Activate { entity: button });
        if !cached {
            let PlayCommand::Feature(request) = commands.try_recv()? else {
                return Err("expected self stats request".into());
            };
            assert_eq!(request.kind, 388);
            let query =
                oteryn_client_runtime::cyclopedia_character::decode_tab_request(&request.payload)
                    .map_err(|_| "tab query")?;
            assert_eq!(query.target, None);
            assert_eq!(
                query.tab,
                oteryn_client_runtime::cyclopedia_character::CharacterTab::GeneralStats
            );
            outbox.bevy_cyclopedia_result(&result(
                oteryn_client_runtime::cyclopedia_character::TabView::GeneralStats(
                    Default::default(),
                )
                .encode_extended(&oteryn_client_runtime::cyclopedia_character::TabExtension {
                    vocation_id: Some(7),
                    deaths: None,
                })
                .map_err(|_| "own stats")?,
            ));
            app.update();
            app.world_mut().trigger(Activate { entity: button });
        }
        let profile = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_character_panel();
        assert_eq!(profile.target, Some([42; 16]));
        assert_eq!(profile.vocation_id, Some(4));
        let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
            return Err("spellbook query".into());
        };
        assert_eq!(
            SpellQuery::decode(&command.payload)
                .ok_or("filter")?
                .vocation,
            7
        );
    }
    Ok(())
}

fn confirm_elite_knight(
    owner: &HostOwner,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: &crate::play::Outbox,
) -> Result {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    outbox.bevy_cyclopedia_initialize(true, true, false);
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_character_request(oteryn_client_ui::cyclopedia_character::Intent::Tab);
    commands.try_recv()?;
    outbox.bevy_cyclopedia_result(&result(
        TabView::GeneralStats(GeneralStats::default())
            .encode_extended(&TabExtension {
                vocation_id: Some(7),
                deaths: None,
            })
            .map_err(|_| "stats")?,
    ));
    Ok(())
}

#[test]
fn detailed_spellbook_learned_only_filters_rows_and_selection() -> Result {
    let (mut owner, mut commands, outbox) = host()?;
    outbox.bevy_journal_spellbook_select();
    open_spells(&mut owner);
    commands.try_recv()?;
    let unlearned = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 19,
        name: "Flame".into(),
        words: "flame".into(),
        level: 20,
        mana: 15,
        mana_percent: false,
        soul: 0,
        learned: false,
        available: true,
        cooldown_groups: vec![1],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let learned = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 20,
        name: "Mending".into(),
        words: "mend".into(),
        learned: true,
        available: false,
        ..unlearned.clone()
    };
    let detail = |spell| DetailedSpell {
        spell,
        vocations: 1,
        premium: false,
        magic_level: 0,
    };
    let first = Page {
        page: 0,
        total: 33,
        entries: [unlearned.clone(), learned]
            .into_iter()
            .chain((21..51).map(
                |cast_index| oteryn_session::spell_catalog::SpellCatalogEntry {
                    cast_index,
                    ..unlearned.clone()
                },
            ))
            .map(detail)
            .collect(),
    };
    outbox.bevy_journal_spellbook_result(&result(first.encode().ok_or("first page")?));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let state = |app: &App| {
        let state = app.world().resource::<State>();
        (state.archive.shown.len(), state.selected_spell)
    };
    assert_eq!(state(&app), (32, None));
    // The window asks for the rest of the book by itself.
    let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
        return Err("next page query".into());
    };
    assert_eq!(SpellQuery::decode(&command.payload).ok_or("query")?.page, 1);
    change(&mut app, "archive.learned", true)?;
    app.update();
    assert_eq!(app.world().resource::<State>().archive.shown, [20]);
    change(&mut app, "archive.spells", 0_usize)?;
    app.update();
    assert_eq!(state(&app), (1, Some(20)));
    assert!(commands.try_recv().is_err());
    outbox.bevy_journal_spellbook_result(&result(
        Page {
            page: 1,
            total: first.total,
            entries: vec![detail(oteryn_session::spell_catalog::SpellCatalogEntry {
                cast_index: 51,
                ..unlearned
            })],
        }
        .encode()
        .ok_or("second page")?,
    ));
    app.update();
    assert_eq!(state(&app), (1, Some(20)));
    change(&mut app, "archive.learned", false)?;
    app.update();
    assert_eq!(state(&app), (33, Some(20)));
    // A spell the filter hides is no longer chosen.
    let place = app
        .world()
        .resource::<State>()
        .archive
        .shown
        .iter()
        .position(|id| *id == 51)
        .ok_or("the spell of the second page")?;
    change(&mut app, "archive.spells", place)?;
    app.update();
    assert_eq!(state(&app), (33, Some(51)));
    change(&mut app, "archive.learned", true)?;
    app.update();
    assert_eq!(state(&app), (1, None));
    Ok(())
}

#[test]
fn spell_list_my_vocation_displays_refused_statistics_reply() -> Result {
    check_refused_statistics_reply(false)
}

#[test]
fn spell_list_group_change_keeps_pending_vocation_refusal_visible() -> Result {
    check_refused_statistics_reply(true)
}

const STATS_REFUSAL: &str = "The server refused the character statistics request.";

#[test]
fn spell_list_search_shows_validation_alongside_retained_refusal() -> Result {
    let (mut app, mut commands, outbox, request_id) = start_vocation_lookup()?;
    refuse_statistics(&outbox, request_id);
    app.update();
    assert!(journal_status_is(&mut app, STATS_REFUSAL));
    // 64 letters are 128 bytes, and the server takes 64.
    search(&mut app, &"ł".repeat(64))?;
    app.update();
    assert!(matches!(
        commands.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    assert!(journal_status_is(&mut app, STATS_REFUSAL));
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Search is too long."),
        "The refused Search must show its validation message alongside the statistics refusal"
    );
    Ok(())
}

#[path = "audit_filters_hud.rs"]
mod hud_statistics;

fn check_refused_statistics_reply(change_group: bool) -> Result {
    let (mut app, mut commands, outbox, request_id) = start_vocation_lookup()?;
    if change_group {
        change_spell_group(&mut app, &mut commands, &outbox)?;
        app.update();
    }
    refuse_statistics(&outbox, request_id);
    app.update();
    app.update();
    assert!(
        journal_status_is(&mut app, STATS_REFUSAL),
        "Journal status should show the statistics refusal"
    );
    Ok(())
}

#[test]
fn spell_list_group_change_between_completion_and_projection_keeps_refusal_visible() -> Result {
    let (mut app, mut commands, outbox, request_id) = start_vocation_lookup()?;
    refuse_statistics(&outbox, request_id);
    app.world_mut().run_schedule(PostUpdate);
    change_spell_group(&mut app, &mut commands, &outbox)?;
    app.update();
    assert!(
        journal_status_is(&mut app, STATS_REFUSAL),
        "Group erased the completed statistics refusal before projection"
    );
    app.update();
    assert!(journal_status_is(&mut app, STATS_REFUSAL));
    Ok(())
}

#[test]
fn spell_list_reopened_after_newer_general_stats_success_has_no_stale_refusal() -> Result {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};

    let (mut app, mut commands, outbox, original_id) = start_vocation_lookup()?;
    close_spell_list(&mut app)?;
    app.update();
    refuse_statistics(&outbox, original_id);
    app.update();

    let event = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(24)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control),
        repeat: false,
    };
    assert!(journal_play_link(&app)?.window_toggle("0199-cyclopedia-character-open", &[event]));
    app.update();
    let PlayCommand::Feature(request) = outbox.poll_cyclopedia_command(&mut commands)? else {
        return Err("expected Cyclopedia General stats request".into());
    };
    assert_eq!((request.capability, request.kind), (199, 388));
    assert_eq!(request.payload, [1, 0, 0, 20]);
    let request_id = outbox
        .bevy_own_statistics_request_id(&request)
        .ok_or("pending General stats request")?;
    assert_ne!(request_id, original_id);
    refuse_statistics(&outbox, original_id);
    assert_eq!(
        outbox.bevy_own_statistics_request_id(&request),
        Some(request_id),
        "A stale completion must leave the newer request pending"
    );
    outbox.bevy_cyclopedia_result_for_request(
        request_id,
        &GatedCommandResult {
            command_id: 3,
            server_sequence: 3,
            ..result(
                TabView::GeneralStats(GeneralStats::default())
                    .encode_extended(&TabExtension {
                        vocation_id: Some(7),
                        deaths: None,
                    })
                    .map_err(|_| "general stats")?,
            )
        },
    );
    assert_eq!(
        journal_play_link(&app)?
            .cyclopedia_character_panel()
            .own_vocation_id,
        Some(7)
    );
    app.update();
    assert!(journal_play_link(&app)?.window_toggle("0199-cyclopedia-character-open", &[]));
    open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
    app.update();
    app.update();
    assert!(
        app.world_mut()
            .query_filtered::<&Text, With<Status>>()
            .iter(app.world())
            .next()
            .is_some(),
        "Spell List status must be visible after reopening"
    );
    assert!(
        !journal_status_is(&mut app, STATS_REFUSAL),
        "The newer statistics success must clear the old refusal"
    );
    Ok(())
}

type VocationLookup = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
    u64,
);

fn start_vocation_lookup() -> std::result::Result<VocationLookup, Box<dyn std::error::Error>> {
    let (owner, commands, outbox) = host()?;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    start_vocation_lookup_in(app, commands, outbox)
}

fn start_vocation_lookup_in(
    mut app: App,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: crate::play::Outbox,
) -> std::result::Result<VocationLookup, Box<dyn std::error::Error>> {
    outbox.bevy_cyclopedia_initialize(true, true, false);
    outbox.bevy_journal_spellbook_select();
    open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
    commands.try_recv()?;
    outbox.bevy_journal_spellbook_result(&result(
        Page {
            page: 0,
            total: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    ));
    app.init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>();
    install(&mut app);
    super::super::super::cyclopedia::install(&mut app);
    app.update();
    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "My vocation").then_some(parent.parent()))
        .ok_or("my vocation control")?;
    app.world_mut().trigger(Activate { entity: button });
    let PlayCommand::Feature(request) = commands.try_recv()? else {
        return Err("expected self stats request".into());
    };
    assert_eq!(request.payload, [1, 0, 0, 20]);
    let request_id = outbox
        .bevy_own_statistics_request_id(&request)
        .ok_or("pending vocation request")?;
    app.update();
    assert!(journal_status_is(&mut app, WAITING_FOR_VOCATION));
    Ok((app, commands, outbox, request_id))
}

fn journal_status_is(app: &mut App, expected: &str) -> bool {
    app.world_mut()
        .query_filtered::<&Text, With<Status>>()
        .iter(app.world())
        .any(|text| text.0 == expected)
}

/// The Close button of the Cyclopedia window that holds the spells.
fn close_spell_list(app: &mut App) -> Result {
    let close = app
        .world_mut()
        .query_filtered::<Entity, With<crate::bevy_shell::game_ui::cyclopedia_frame::Close>>()
        .iter(app.world())
        .next()
        .ok_or("missing Close of the Spell List")?;
    app.world_mut().trigger(Activate { entity: close });
    Ok(())
}

fn activate_spell_control(app: &mut App, matches_kind: impl Fn(Kind) -> bool) -> Result {
    let control = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches_kind(action.kind).then_some(entity))
        .ok_or("missing Spell List control")?;
    app.world_mut().trigger(Activate { entity: control });
    Ok(())
}

fn control(app: &mut App, name: &str) -> std::result::Result<Entity, Box<dyn std::error::Error>> {
    crate::bevy_shell::click_harness::options_page::named(app, name)
        .ok_or_else(|| format!("missing {name}").into())
}

/// What a combo box, a check box, the list or the search field sends for the player's choice.
fn change<T: Clone + Send + Sync + 'static>(app: &mut App, name: &str, value: T) -> Result {
    let source = control(app, name)?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source,
        value,
        is_final: true,
    });
    Ok(())
}

fn search(app: &mut App, text: &str) -> Result {
    let field = control(app, "archive.search")?;
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("search editor")?
        .editor_mut()
        .set_text(text);
    change(app, "archive.search", text.to_owned())
}

fn change_spell_group(
    app: &mut App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: &crate::play::Outbox,
) -> Result {
    change(app, "archive.group", 1_usize)?;
    let Some(request) = outbox.fixture_feature_command(commands.try_recv()?) else {
        return Err("expected Group filter request".into());
    };
    assert_eq!(
        SpellQuery::decode(&request.payload).ok_or("query")?.group,
        1
    );
    Ok(())
}

fn refuse_statistics(outbox: &crate::play::Outbox, request_id: u64) {
    outbox.bevy_cyclopedia_result_for_request(
        request_id,
        &GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Rejected,
            ..result(vec![])
        },
    );
}

fn journal_play_link(app: &App) -> std::result::Result<&crate::play::PlayLink, &'static str> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
        .ok_or("play")
}

#[test]
fn cyclo3_journal_only_shows_pending_vocation_after_an_explicit_lookup() -> Result {
    use oteryn_client_runtime::cyclopedia_character::CharacterTab;
    use oteryn_client_ui::cyclopedia_character::Intent;

    let mut failures = Vec::new();
    for hud in [false, true] {
        let (mut owner, mut commands, outbox) = host()?;
        outbox.bevy_cyclopedia_initialize(true, true, false);
        outbox.bevy_journal_spellbook_select();
        outbox.hud_stamina_initialize(true);
        open_spells(&mut owner);
        commands.try_recv()?;
        outbox.bevy_journal_spellbook_result(&result(
            Page {
                page: 0,
                total: 0,
                entries: vec![],
            }
            .encode()
            .ok_or("page")?,
        ));
        let link = &owner.play.as_ref().ok_or("play")?.link;
        if hud {
            assert!(link.request_hud_stamina());
            assert!(matches!(commands.try_recv()?, PlayCommand::HudStamina(_)));
        } else {
            assert!(
                link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::GeneralStats))
            );
            assert!(matches!(
                outbox.poll_cyclopedia_command(&mut commands)?,
                PlayCommand::Feature(_)
            ));
        }

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InputFocus>()
            .add_message::<bevy::input::keyboard::KeyboardInput>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        app.update();
        if journal_status_is(&mut app, WAITING_FOR_VOCATION) {
            failures.push(hud);
        }
        activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
        app.update();
        assert!(journal_status_is(
            &mut app,
            if hud {
                WAITING_FOR_VOCATION
            } else {
                VOCATION_QUEUED
            }
        ));
    }
    assert!(
        failures.is_empty(),
        "unjoined statistics projected as a Journal lookup, HUD={failures:?}"
    );
    Ok(())
}
