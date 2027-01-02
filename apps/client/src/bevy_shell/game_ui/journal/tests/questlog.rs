//! Quest log sorting, search and tracking.
use super::*;

#[test]
fn questlog_sort_and_completed_filter() -> Result {
    let (mut host, mut commands, outbox) = host()?;
    let mut confirmed = quest_state();
    confirmed.list.push(QuestListEntry {
        quest_index: 2,
        completed: true,
    });
    outbox.bevy_journal_quest_state(confirmed);
    open_quests(&mut host);
    let _ = commands.try_recv()?;
    outbox.bevy_journal_quest_result(&result(vec![]));
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    let values = actions::Values::default();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        model::quests(&link.quest_panel(), false)
            .rows
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        vec![model::RowId::Quest(2), model::RowId::Quest(73)]
    );
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::Completed
        },
        &values
    ));
    assert!(state.hide_completed);
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        model::quests(&link.quest_panel(), state.hide_completed)
            .rows
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        vec![model::RowId::Quest(73)]
    );
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::Completed
        },
        &values
    ));
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::SortBy(QuestSort::ReverseAlphabetical)
        },
        &values
    ));
    let link = &host.play.as_ref().ok_or("play")?.link;
    let rows = model::quests(&link.quest_panel(), state.hide_completed).rows;
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![model::RowId::Quest(73), model::RowId::Quest(2)]
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn questlog_search() -> Result {
    let (mut host, mut commands, outbox) = host()?;
    let mut confirmed = quest_state();
    confirmed.list.push(QuestListEntry {
        quest_index: 2,
        completed: true,
    });
    outbox.bevy_journal_quest_state(confirmed);
    open_quests(&mut host);
    let _ = commands.try_recv()?;
    outbox.bevy_journal_quest_result(&result(vec![]));
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    for (search, expected) in [
        (" GUIDE ", vec![model::RowId::Quest(73)]),
        ("Quest 2", vec![model::RowId::Quest(2)]),
        ("missing", vec![]),
    ] {
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Search
            },
            &actions::Values {
                search: search.into(),
            }
        ));
        let link = &host.play.as_ref().ok_or("play")?.link;
        assert_eq!(
            model::quests(&link.quest_panel(), false)
                .rows
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            expected
        );
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn questlog_track_toggle() -> Result {
    let (mut host, mut commands, outbox) = host()?;
    let confirmed = quest_state();
    outbox.bevy_journal_quest_state(confirmed.clone());
    open_quests(&mut host);
    let _ = commands.try_recv()?;
    outbox.bevy_journal_quest_result(&result(vec![]));
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        displayed_quest: Some(73),
        key: Some(key),
        ..default()
    };
    let values = actions::Values::default();
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::Mission(73, 1)
        },
        &values
    ));
    let mut snapshot = Default::default();
    for tracked in [true, false] {
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Track
            },
            &values
        ));
        let PlayCommand::QuestLog(payload) = commands.try_recv()? else {
            return Err("tracking request missing".into());
        };
        assert_eq!(
            decode_quest_log_query(&payload).map_err(|_| "query")?,
            QuestLogQuery::Track {
                quest_indexes: if tracked { vec![73] } else { vec![] }
            }
        );
        let link = &host.play.as_ref().ok_or("play")?.link;
        assert_eq!(
            model::quests(&link.quest_panel(), false)
                .tracker
                .contains("Find the guide"),
            !tracked,
            "tracking must wait for server confirmation"
        );
        outbox.bevy_journal_quest_result(&result(vec![]));
        let mut next = confirmed.clone();
        if tracked && let Some(QuestLogView::Line(line)) = &confirmed.log.view {
            next.log.tracked.push(line.clone());
        }
        outbox.bevy_journal_quest_state(next);
        let link = &host.play.as_ref().ok_or("play")?.link;
        assert!(link.update_quest_snapshot(&mut snapshot));
        assert!(!link.update_quest_snapshot(&mut snapshot));
        let projection = model::quests(&snapshot, false);
        assert_eq!(projection.tracker.contains("Find the guide"), tracked);
    }
    Ok(())
}

#[test]
fn the_quest_list_scrolls_and_hides_the_completed_ones() -> Result {
    fn shown(app: &mut App) -> std::collections::BTreeSet<u32> {
        app.world_mut()
            .query::<&Action>()
            .iter(app.world())
            .filter_map(|action| match action.kind {
                Kind::Quest(id) => Some(id),
                _ => None,
            })
            .collect()
    }
    let (mut owner, mut commands, outbox) = host()?;
    let mut quests = quest_state();
    quests.list.extend(
        (100..=132)
            .chain(1001..=1006)
            .map(|quest_index| QuestListEntry {
                quest_index,
                completed: quest_index > 1000,
            }),
    );
    outbox.bevy_journal_quest_state(quests);
    open_quests(&mut owner);
    commands.try_recv()?;
    outbox.bevy_journal_quest_result(&result(vec![]));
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
    assert_eq!(shown(&mut app).len(), 40);
    assert!(ticked(&mut app, Kind::Completed)?);
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.kind, Kind::Completed).then_some(entity))
        .ok_or("quest log control")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    app.update();
    let open = shown(&mut app);
    assert_eq!(open.len(), 34);
    assert!(open.iter().all(|id| *id < 1000));
    assert!(!ticked(&mut app, Kind::Completed)?);
    Ok(())
}

/// Whether the check box of `kind` shows its mark.
fn ticked(app: &mut App, kind: Kind) -> std::result::Result<bool, Box<dyn std::error::Error>> {
    let (image, off) = {
        let world = app.world_mut();
        let image = (world.query::<(&Tick, &ImageNode)>().iter(world))
            .find_map(|(tick, image)| (tick.0 == kind).then(|| image.image.clone()))
            .ok_or("check box")?;
        (image, world.resource::<Skins>().unchecked.clone())
    };
    Ok(image != off)
}

fn texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect()
}

fn press(app: &mut App, kind: Kind) -> Result {
    let world = app.world_mut();
    let entity = (world.query::<(Entity, &Action)>().iter(world))
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
        .ok_or("quest log control")?;
    world.trigger(Activate { entity });
    app.update();
    app.update();
    Ok(())
}

#[test]
fn the_quest_log_counts_its_quests_and_marks_the_chosen_one() -> Result {
    let (owner, _commands, outbox) = host()?;
    let mut quests = quest_state();
    quests.list.push(QuestListEntry {
        quest_index: 2,
        completed: true,
    });
    outbox.bevy_journal_quest_state(quests);
    owner.play.as_ref().ok_or("play")?.link.quest_set_open(true);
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
    let count = |app: &mut App, wanted: Count| {
        let world = app.world_mut();
        (world.query::<(&Count, &Text)>().iter(world))
            .find_map(|(count, text)| (*count == wanted).then(|| text.0.clone()))
    };
    assert_eq!(count(&mut app, Count::Completed).as_deref(), Some("1"));
    assert_eq!(count(&mut app, Count::Hidden).as_deref(), Some("0"));
    let title = {
        let world = app.world_mut();
        (world
            .query_filtered::<&Text, With<QuestTitle>>()
            .iter(world))
        .map(|text| text.0.clone())
        .collect::<Vec<_>>()
    };
    let chosen = {
        let link = &app.world().non_send::<HostOwner>();
        let panel = link.play.as_ref().ok_or("play")?.link.quest_panel();
        panel.title(73)
    };
    assert_eq!(title, [chosen]);
    assert!(texts(&mut app).iter().any(|text| text == "Type to search"));
    // The eye and the pin stand on the chosen quest alone.
    for kind in [Kind::Pin, Kind::HideQuest] {
        let world = app.world_mut();
        let buttons = (world.query::<&Action>().iter(world))
            .filter(|action| action.kind == kind)
            .count();
        assert_eq!(buttons, 1);
    }
    assert!(!ticked(&mut app, Kind::ShowHidden)?);
    press(&mut app, Kind::HideQuest)?;
    assert_eq!(count(&mut app, Count::Hidden).as_deref(), Some("1"));
    press(&mut app, Kind::ShowHidden)?;
    assert!(ticked(&mut app, Kind::ShowHidden)?);
    Ok(())
}
