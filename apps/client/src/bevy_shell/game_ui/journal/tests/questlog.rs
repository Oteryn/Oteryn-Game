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
        quest_page: 7,
        ..default()
    };
    let values = actions::Values::default();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        model::quests(&link.quest_panel(), 0, false)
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
    assert_eq!(state.quest_page, 0);
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        model::quests(&link.quest_panel(), 0, state.hide_completed)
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
            kind: Kind::Sort
        },
        &values
    ));
    let link = &host.play.as_ref().ok_or("play")?.link;
    let rows = model::quests(&link.quest_panel(), 0, state.hide_completed).rows;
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
        quest_page: 4,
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
                ..default()
            }
        ));
        let link = &host.play.as_ref().ok_or("play")?.link;
        assert_eq!(
            model::quests(&link.quest_panel(), 0, false)
                .rows
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(state.quest_page, 0);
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
            model::quests(&link.quest_panel(), 0, false)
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
        let projection = model::quests(&snapshot, 0, false);
        assert_eq!(projection.tracker.contains("Find the guide"), tracked);
    }
    Ok(())
}

#[test]
fn hiding_completed_quests_returns_the_window_to_the_first_page() -> Result {
    fn press(app: &mut App, wanted: fn(&Kind) -> bool) -> Result {
        let entity = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
            .ok_or("quest log control")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        app.update();
        Ok(())
    }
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
    fn completed(id: &u32) -> bool {
        *id > 1000
    }
    let page = model::QUEST_PAGE_SIZE;
    let (mut owner, mut commands, outbox) = host()?;
    let mut quests = quest_state();
    // Two open quests more than a page, and six completed ones.
    quests.list.extend(
        (100..=100 + u32::try_from(page)?)
            .chain(1001..=1006)
            .map(|quest_index| QuestListEntry {
                quest_index,
                completed: completed(&quest_index),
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
    let first = shown(&mut app);
    assert_eq!(first.len(), page);
    press(&mut app, |kind| matches!(kind, Kind::Next))?;
    let second = shown(&mut app);
    assert_eq!(second.len(), 8);
    assert!(first.is_disjoint(&second));
    assert_eq!(first.union(&second).filter(|id| completed(id)).count(), 6);

    press(&mut app, |kind| matches!(kind, Kind::Completed))?;
    let open = shown(&mut app);
    assert_eq!(open.len(), page, "the last page would show two quests");
    assert!(!open.iter().any(completed));
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Show completed: off")
    );
    Ok(())
}
