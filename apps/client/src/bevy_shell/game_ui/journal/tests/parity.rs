use super::*;

#[test]
fn journal_clear_tracker_sends_empty_tracking_selection() -> Result {
    let (mut host, mut commands, outbox) = host()?;
    let mut snapshot = quest_state();
    if let Some(QuestLogView::Line(line)) = snapshot.log.view.clone() {
        snapshot.log.tracked.push(line);
    }
    outbox.bevy_journal_quest_state(snapshot);
    host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::ClearTracker
        },
        &actions::Values::default()
    ));
    let PlayCommand::QuestLog(payload) = commands.try_recv()? else {
        return Err("missing tracker update".into());
    };
    assert_eq!(
        decode_quest_log_query(&payload).map_err(|_| "quest query")?,
        QuestLogQuery::Track {
            quest_indexes: vec![]
        }
    );
    Ok(())
}

#[test]
fn journal_pin_hide_restore_and_order_quests() -> Result {
    let (mut host, _, outbox) = host()?;
    let mut snapshot = quest_state();
    snapshot.list.push(QuestListEntry {
        quest_index: 2,
        completed: false,
    });
    outbox.bevy_journal_quest_state(snapshot);
    host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    state.displayed_quest = Some(73);
    for (kind, expected, hidden) in [
        (Kind::Pin, vec![73, 2], 0),
        (Kind::HideQuest, vec![2], 1),
        (Kind::ShowHidden, vec![73], 1),
        (Kind::HideQuest, vec![], 0),
        (Kind::ShowHidden, vec![73, 2], 0),
        (Kind::Pin, vec![2, 73], 0),
    ] {
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action { key, kind },
            &actions::Values::default()
        ));
        let panel = host.play.as_ref().ok_or("play")?.link.quest_panel();
        let view = model::quests(&panel, 0, false);
        assert_eq!(
            view.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
            expected
                .into_iter()
                .map(model::RowId::Quest)
                .collect::<Vec<_>>()
        );
        assert!(view.status.contains(&format!("{hidden} hidden")));
    }
    Ok(())
}

#[test]
fn journal_sort_cycles_through_both_alphabetical_orders() -> Result {
    let (mut host, _, outbox) = host()?;
    let mut snapshot = quest_state();
    snapshot.list.push(QuestListEntry {
        quest_index: 100,
        completed: false,
    });
    outbox.bevy_journal_quest_state(snapshot);
    host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    for index in 1..=5 {
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Sort
            },
            &actions::Values::default()
        ));
        let panel = host.play.as_ref().ok_or("play")?.link.quest_panel();
        assert_eq!(panel.list_sort.selection(), index);
        if index >= 4 {
            let rows = model::quests(&panel, 0, false).rows;
            assert_eq!(
                rows[0].id,
                model::RowId::Quest(if index == 4 { 100 } else { 73 })
            );
        }
    }
    Ok(())
}

#[test]
fn tracker_auto_add_tracks_only_new_quests_after_confirmation() -> Result {
    tracker_automation(false)
}

#[test]
fn tracker_auto_remove_untracks_completed_quests_after_confirmation() -> Result {
    tracker_automation(true)
}

fn tracker_automation(remove: bool) -> Result {
    use oteryn_client_runtime::quest_log::encode_quest_log;
    use oteryn_session::{AppliedDelta, SessionEvent};

    let (host, mut commands, outbox) = host()?;
    let mut snapshot = quest_state();
    let Some(QuestLogView::Line(line)) = snapshot.log.view.take() else {
        return Err("quest line".into());
    };
    let old = QuestListEntry {
        quest_index: line.quest_index - 1,
        completed: false,
    };
    let entry = QuestListEntry {
        quest_index: line.quest_index,
        completed: false,
    };
    let mut list = vec![old];
    if remove {
        let mut baseline = snapshot.clone();
        baseline.list.clone_from(&list);
        baseline.log.view = Some(QuestLogView::List(list.clone()));
        outbox.bevy_journal_quest_state(baseline);
        list.push(entry);
        assert!(outbox.bevy_journal_auto_track_fixture(&list, &line));
        snapshot.log.tracked.push(line.clone());
    }
    snapshot.list.clone_from(&list);
    snapshot.log.view = Some(QuestLogView::List(list.clone()));
    let reply = encode_quest_log(&QuestLog {
        view: snapshot.log.view.clone(),
        ..default()
    })
    .map_err(|_| "baseline quest list")?;
    outbox.bevy_journal_quest_state(snapshot);
    host.play.as_ref().ok_or("play")?.link.open_quest_tracker();
    let mut next_query = || -> std::result::Result<QuestLogQuery, &str> {
        let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
            return Err("missing quest command");
        };
        decode_quest_log_query(&payload).map_err(|_| "quest query")
    };
    assert_eq!(next_query()?, QuestLogQuery::ListOnly);
    outbox.bevy_journal_quest_result(&result(reply.clone()));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(host)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    tracker::install(&mut app);
    app.update();
    let option = if remove {
        "Auto-untrack completed quests"
    } else {
        "Auto-track new quests"
    };
    let control = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find(|(text, _)| text.0 == format!("{option}: Off"))
        .ok_or("missing automation control")?
        .1
        .parent();
    app.world_mut().trigger(Activate { entity: control });
    app.update();
    let shows = |app: &mut App, label: &str| {
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == label)
    };
    assert!(shows(&mut app, &format!("{option}: On")));
    assert_eq!(next_query()?, QuestLogQuery::ListOnly);
    outbox.bevy_journal_quest_result(&result(reply));
    if remove {
        list[1].completed = true;
    } else {
        list.push(entry);
    }
    let mut delta = QuestLog {
        view: Some(QuestLogView::List(list)),
        ..default()
    };
    if remove {
        delta.tracked.push(QuestLine {
            completed: true,
            ..line.clone()
        });
    }
    let push = |base, value| {
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: base + 1,
            base_revision: base,
            new_revision: base + 1,
            value,
        })]);
    };
    push(1, delta.clone());
    app.update();
    let quest_indexes = if remove {
        vec![]
    } else {
        vec![line.quest_index]
    };
    assert_eq!(next_query()?, QuestLogQuery::Track { quest_indexes });
    let mission = &line.missions[0].name;
    assert_eq!(shows(&mut app, mission), remove);
    outbox.bevy_journal_quest_result(&result(vec![]));
    app.update();
    assert_eq!(shows(&mut app, mission), remove);
    delta.tracked = if remove { vec![] } else { vec![line.clone()] };
    push(2, delta);
    app.update();
    assert_eq!(shows(&mut app, mission), !remove);
    Ok(())
}

#[test]
fn independent_tracker_opens_the_clicked_mission_and_adds_a_window() -> Result {
    let (host, mut commands, outbox) = host()?;
    let mut snapshot = quest_state();
    let Some(QuestLogView::Line(line)) = snapshot.log.view.take() else {
        return Err("line".into());
    };
    snapshot.log.tracked.push(line);
    let refreshed = snapshot.log.clone();
    outbox.bevy_journal_quest_state(snapshot);
    host.play.as_ref().ok_or("play")?.link.open_quest_tracker();
    let _refresh = commands.try_recv()?;
    outbox.bevy_journal_quest_result(&result(vec![]));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(host)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let click = |app: &mut App, kind: tracker::Control| -> Result {
        let entity = app
            .world_mut()
            .query::<(Entity, &tracker::ButtonAction)>()
            .iter(app.world())
            .find(|(_, a)| a.kind == kind)
            .ok_or("missing tracker control")?
            .0;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    };
    let original = app
        .world_mut()
        .query_filtered::<Entity, With<tracker::Window>>()
        .single(app.world())?;
    click(&mut app, tracker::Control::Add)?;
    assert!(
        app.world().get::<tracker::Window>(original).is_some(),
        "adding a window preserves the dragged original"
    );
    assert_eq!(
        app.world_mut()
            .query::<&tracker::Window>()
            .iter(app.world())
            .count(),
        2
    );
    click(&mut app, tracker::Control::Mission(73, 1))?;
    outbox.push(vec![oteryn_session::SessionEvent::QuestLog(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: refreshed,
        },
    )]);
    app.update();
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .quest_panel();
    assert_eq!(
        app.world_mut()
            .query_filtered::<&Text, With<Detail>>()
            .single(app.world())?
            .0,
        "Find the guide\n\nReturn to the island guide."
    );
    assert!(panel.open && panel.tracker_open);
    assert_eq!(panel.mission, Some(1));
    assert_eq!(
        model::quests(&panel, 0, false).detail,
        "Find the guide\n\nReturn to the island guide."
    );
    Ok(())
}

#[test]
fn journal_cleanup_preserves_active_tracked_quests() -> Result {
    let (mut host, mut commands, outbox) = host()?;
    let mut snapshot = quest_state();
    let Some(QuestLogView::Line(line)) = &snapshot.log.view else {
        return Err("line".into());
    };
    snapshot.log.tracked = vec![
        line.clone(),
        QuestLine {
            quest_index: 90,
            completed: true,
            missions: vec![],
        },
    ];
    outbox.bevy_journal_quest_state(snapshot);
    host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::CleanTracker
        },
        &default()
    ));
    let PlayCommand::QuestLog(payload) = commands.try_recv()? else {
        return Err("cleanup command".into());
    };
    assert_eq!(
        decode_quest_log_query(&payload).map_err(|_| "query")?,
        QuestLogQuery::Track {
            quest_indexes: vec![73]
        }
    );
    Ok(())
}

#[test]
fn most_recent_pin_stays_first_after_sorting() -> Result {
    let (mut host, _commands, outbox) = host()?;
    let mut snapshot = quest_state();
    let Some(QuestLogView::Line(first)) = snapshot.log.view.clone() else {
        return Err("line".into());
    };
    let second = QuestLine {
        quest_index: 2,
        ..first.clone()
    };
    snapshot.list.push(QuestListEntry {
        quest_index: 2,
        completed: false,
    });
    snapshot.log.tracked = vec![first, second];
    outbox.bevy_journal_quest_state(snapshot);
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    host.play.as_ref().ok_or("play")?.link.open_quest_tracker();
    for id in [2, 73] {
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .quest_open_tracked_mission(id, 1);
        state.displayed_quest = Some(id);
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Pin
            },
            &default()
        ));
    }
    for _ in 0..6 {
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Sort
            },
            &default()
        ));
        let panel = host.play.as_ref().ok_or("play")?.link.quest_panel();
        assert_eq!(
            model::quests(&panel, 0, false).rows[0].id,
            model::RowId::Quest(73)
        );
    }
    Ok(())
}

#[test]
fn mark_buttons_refuse_a_quest_reply_that_has_not_been_drawn() -> Result {
    let (owner, mut commands, outbox) = host()?;
    let mut snapshot = quest_state();
    snapshot.list.push(QuestListEntry {
        quest_index: 2,
        completed: false,
    });
    outbox.bevy_journal_quest_state(snapshot.clone());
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
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.kind, Kind::Quest(2)).then_some(entity))
        .ok_or("quest B button")?;
    app.world_mut().trigger(Activate { entity: button });
    let PlayCommand::QuestLog(payload) = commands.try_recv()? else {
        return Err("select quest B".into());
    };
    assert_eq!(
        decode_quest_log_query(&payload).map_err(|_| "quest query")?,
        QuestLogQuery::Quest { quest_index: 2 }
    );
    let Some(QuestLogView::Line(line)) = &mut snapshot.log.view else {
        return Err("line".into());
    };
    line.quest_index = 2;
    outbox.bevy_journal_quest_result(&result(vec![]));
    outbox.push(vec![oteryn_session::SessionEvent::QuestLog(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: snapshot.log,
        },
    )]);
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert_eq!(
        link.quest_panel()
            .journal_line()
            .map(|line| line.quest_index),
        Some(2)
    );
    assert_eq!(app.world().resource::<State>().displayed_quest, Some(73));
    let buttons = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .filter(|(_, a)| matches!(a.kind, Kind::Pin | Kind::HideQuest))
        .map(|(e, _)| e)
        .collect::<Vec<_>>();
    assert_eq!(buttons.len(), 2);
    for entity in buttons {
        app.world_mut().trigger(Activate { entity });
    }
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .quest_panel();
    assert!(panel.pinned.is_empty() && panel.hidden.is_empty());
    Ok(())
}

#[test]
fn journal_cleanup_button_names_tracked_missions() -> Result {
    for (mission_tracking, label) in [
        (true, "Remove completed tracked missions"),
        (false, "Remove completed tracked quests"),
    ] {
        let (host, _commands, outbox) = host()?;
        let mut quests = quest_state();
        quests.mission_tracking = mission_tracking;
        outbox.bevy_journal_quest_state(quests);
        host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InputFocus>()
            .add_message::<bevy::input::keyboard::KeyboardInput>()
            .insert_non_send(host)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        let world = app.world_mut();
        assert!(
            world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0 == label)
        );
    }
    Ok(())
}

#[test]
fn journal_tracks_selected_mission_with_capability_577() -> Result {
    use oteryn_session::quest_log::{
        CAPABILITY_QUEST_MISSION_TRACKING_V1, COMMAND_TYPE_QUEST_MISSION_TRACK, TrackedMission,
        decode_quest_mission_track, encode_quest_log_missions,
    };
    let (mut host, mut commands, outbox) = host()?;
    let mut log = quest_state().log;
    log.tracked = (0..10)
        .map(|index| QuestLine {
            quest_index: 73,
            completed: false,
            missions: vec![QuestMission {
                mission_index: index + 2,
                name: format!("Mission {}", index + 2),
                text: String::new(),
                done: false,
            }],
        })
        .collect();
    let snapshot = oteryn_session::GatedSnapshot {
        domain_id: 16,
        snapshot_type: 1,
        revision: 1,
        payload: encode_quest_log_missions(&log).map_err(|_| "mission snapshot")?,
    };
    let quest =
        QuestState::from_snapshot(&[16, CAPABILITY_QUEST_MISSION_TRACKING_V1], Some(&snapshot))
            .map_err(|_| "quest snapshot")?;
    outbox.bevy_journal_quest_state(quest);
    outbox
        .bevy_journal_premium_observation(std::time::Duration::ZERO)
        .ok_or("confirmed Premium allowance")?;
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.quest_set_open(true);
    assert!(link.quest_select_mission(73, 1));
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        displayed_quest: Some(73),
        displayed_mission: Some(1),
        ..default()
    };
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::Track
        },
        &actions::Values::default(),
    ));
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected mission tracking command".into());
    };
    assert_eq!(
        (command.capability, command.kind),
        (
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
            COMMAND_TYPE_QUEST_MISSION_TRACK
        )
    );
    let mut expected: Vec<_> = (2..12)
        .map(|mission_index| TrackedMission {
            quest_index: 73,
            mission_index,
        })
        .collect();
    expected.push(TrackedMission {
        quest_index: 73,
        mission_index: 1,
    });
    assert_eq!(decode_quest_mission_track(&command.payload), Ok(expected));
    Ok(())
}

#[test]
fn track_rejects_unpainted_quest_and_mission_updates() -> Result {
    for (next_quest, next_mission) in [(73, 2), (2, 1)] {
        let (owner, mut commands, outbox) = host()?;
        let mut snapshot = quest_state();
        snapshot.mission_tracking = true;
        outbox.bevy_journal_quest_state(snapshot.clone());
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.quest_set_open(true);
        assert!(link.quest_select_mission(73, 1));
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

        let Some(QuestLogView::Line(line)) = &mut snapshot.log.view else {
            return Err("journal line".into());
        };
        line.quest_index = next_quest;
        line.missions[0].mission_index = next_mission;
        outbox.push(vec![oteryn_session::SessionEvent::QuestLog(
            oteryn_session::AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: snapshot.log,
            },
        )]);

        let track_button =
            |app: &mut App| -> std::result::Result<Entity, Box<dyn std::error::Error>> {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Action)>()
                    .iter(world)
                    .find_map(|(entity, action)| {
                        matches!(action.kind, Kind::Track).then_some(entity)
                    })
                    .ok_or_else(|| "Track button missing".into())
            };
        let entity = track_button(&mut app)?;
        app.world_mut().trigger(Activate { entity });
        assert!(
            commands.try_recv().is_err(),
            "unpainted selection was tracked"
        );

        app.update();
        let entity = track_button(&mut app)?;
        app.world_mut().trigger(Activate { entity });
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("missing mission tracking command after repaint".into());
        };
        assert_eq!(
            oteryn_client_runtime::quest_log::decode_quest_mission_track(&command.payload),
            Ok(vec![oteryn_client_runtime::quest_log::TrackedMission {
                quest_index: next_quest,
                mission_index: next_mission
            }])
        );
    }
    Ok(())
}
