use super::*;

/// The player came down stairs or up, and the map of the other floor does not come.
fn take_stairs(play: &mut PlayView, x: i32, y: i32, floor: i16) -> Result<(), BatchError> {
    play.apply(&moved_to(x, y, floor))?;
    play.arrive_on_the_floor(std::time::Instant::now() + std::time::Duration::from_secs(1))
}

#[test]
fn minimap_click_is_centered_consumed_and_queued_on_current_floor() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    assert!(play.minimap_click(62.0, 58.0));
    assert!(play.inputs.is_empty());
    assert!(!play.minimap_click(124.0, 8.0));
    take_stairs(&mut play, 101, 202, 6)?;
    assert!(play.minimap_click(66.0, 58.0));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 102,
            y: 202,
            floor: 6
        }))
    );
    let mut prefs = play.preferences().clone();
    prefs.visible_panels.retain(|p| p != "minimap");
    assert!(play.set_preferences(prefs).is_ok());
    assert!(!play.minimap_click(62.0, 58.0));
    assert!(mini(&play).is_empty());
    Ok(())
}

fn zoomed_minimap_with_marks() -> Result<PlayView, Box<dyn std::error::Error>> {
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.zoom = 4;
        map.edit_marker(101, 200, 7, "Red".into(), 14)?;
        map.edit_marker(102, 200, 7, "Green".into(), 18)?;
    }
    play.rebuild()?;
    Ok(play)
}

#[test]
fn minimap_mark_click_walks_to_the_last_drawn_overlapping_mark()
-> Result<(), Box<dyn std::error::Error>> {
    let mut play = zoomed_minimap_with_marks()?;
    assert!(play.minimap_click(63.5, 57.5));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 102,
            y: 200,
            floor: 7
        }))
    );

    let quads = play.scene().sprites().instances();
    let colors_at = |x| {
        quads
            .iter()
            .filter(|quad| quad.position == [x, 57.] && quad.size == [1.; 2])
            .map(|quad| quad.uv)
            .collect::<Vec<_>>()
    };
    let red = colors_at(61.);
    let green = colors_at(65.);
    assert_eq!(red.len(), 1);
    assert_eq!(green.len(), 1);
    assert_ne!(red, green);
    assert_eq!(colors_at(63.), [red[0], green[0]]);
    Ok(())
}

#[test]
fn minimap_mark_click_passes_through_a_transparent_top_mark()
-> Result<(), Box<dyn std::error::Error>> {
    let mut play = zoomed_minimap_with_marks()?;
    // The red icon starts at (61, 56) and the green icon starts at (62, 56).
    assert!(play.minimap_click(62.5, 56.5));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 101,
            y: 200,
            floor: 7
        }))
    );
    Ok(())
}

#[test]
fn minimap_mark_click_uses_the_tile_projection_on_an_empty_pixel()
-> Result<(), Box<dyn std::error::Error>> {
    let mut play = zoomed_minimap_with_marks()?;
    // Adjacent opaque and transparent pixels in the same projected map cell.
    assert!(play.minimap_click(64.5, 56.5));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 102,
            y: 200,
            floor: 7
        }))
    );
    assert!(play.minimap_click(65.5, 56.5));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 105,
            y: 200,
            floor: 7
        }))
    );
    Ok(())
}

#[test]
fn minimap_mark_click_hits_the_icon_edge_in_the_next_cell_when_zoomed_out()
-> Result<(), Box<dyn std::error::Error>> {
    let mut play = zoomed_minimap_with_marks()?;
    assert!(play.minimap_click(65.5, 57.5));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 102,
            y: 200,
            floor: 7
        }))
    );
    Ok(())
}

fn mini(play: &PlayView) -> Vec<oteryn_renderer::QuadInstance> {
    play.scene()
        .sprites()
        .instances()
        .iter()
        .filter(|q| [[4.0; 2], [12.0; 2], [6.0, 2.0], [2.0, 6.0]].contains(&q.size))
        .copied()
        .collect()
}

#[test]
fn minimap_projects_live_tiles_creatures_floor_changes_and_reset() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    assert!(mini(&play).is_empty());
    let mut map = snapshot(101);
    map.tiles[0].ground_speed = 100;
    play.set_live_map(&map)?;
    let base = mini(&play);
    #[cfg(bevy_shell)]
    {
        let range = play.scene().minimap_quad_range();
        assert_eq!(range.len(), base.len());
        assert_eq!(&play.scene().sprites().instances()[range], base.as_slice());
    }
    assert_eq!(base.len(), 31 * 29 + 3);
    assert!(
        base.iter()
            .any(|q| q.size == [6.0, 2.0] && q.position == [59.0, 57.0])
    ); // Background, one received tile, the two bars of the own cross.
    let creature = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: oteryn_session::EntityKind::Creature,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 102,
            y: 200,
            floor: 7,
        },
        detail: oteryn_session::EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let mut off_floor = creature;
    off_floor.position.floor = 6;
    off_floor.entity.identity = [2; 16];
    play.apply_pushed(&Pushed {
        entities: Some(vec![creature, off_floor]),
        ..Pushed::default()
    })?;
    let projected = mini(&play);
    assert_eq!(projected.len(), base.len() + 1);
    assert!(projected.iter().any(|q| {
        q.position == [68.0, 56.0]
            && q.uv
                == play
                    .scene()
                    .atlas()
                    .uv_rect(crate::map::MARKER_CELL)
                    .unwrap_or_default()
    }));
    play.apply(&moved_to(101, 200, 7))?;
    assert!(mini(&play).iter().any(|q| {
        q.position == [64.0, 56.0]
            && q.uv
                == play
                    .scene()
                    .atlas()
                    .uv_rect(crate::map::MARKER_CELL)
                    .unwrap_or_default()
    }));
    take_stairs(&mut play, 101, 200, 6)?;
    assert_eq!(mini(&play).len(), 31 * 29 + 3); // Above-floor creature, no surface terrain.
    play.apply(&moved_to(101, 200, 7))?;
    assert_eq!(mini(&play).len(), 31 * 29 + 4); // The creature and remembered terrain remain.
    let mut empty = map;
    empty.tiles.clear();
    play.set_live_map(&empty)?;
    assert_eq!(mini(&play).len(), 31 * 29 + 3); // The player and creature remain.
    Ok(())
}

/// Names, outfits and icons extend the drawn atlas; every minimap quad must address that one.
#[test]
fn minimap_colours_and_markers_survive_a_larger_drawn_atlas()
-> Result<(), Box<dyn std::error::Error>> {
    let pixels = |play: &PlayView| -> Result<Vec<_>, Box<dyn std::error::Error>> {
        let atlas = play.scene().atlas();
        play.scene()
            .sprites()
            .instances()
            .iter()
            .filter(|quad| [1., 4., 12.].iter().any(|side| quad.size == [*side; 2]))
            .map(|quad| {
                // The palette samples one texel; cell quads are compared at their centre.
                let u = (quad.uv[0] + quad.uv[2]) / 2. * atlas.width() as f32;
                let v = (quad.uv[1] + quad.uv[3]) / 2. * atlas.height() as f32;
                let at = (v as usize * atlas.width() as usize + u as usize) * 4;
                let pixel = atlas.rgba().get(at..at + 4).ok_or("outside the atlas")?;
                Ok((quad.position.map(f32::to_bits), pixel.to_vec()))
            })
            .collect()
    };
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.cells.insert((7, 104, 200), 180);
        map.cells.insert((7, 104, 201), 30);
        map.edit_marker(106, 203, 7, "Mark".into(), 14)?;
    }
    let mut actor = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: oteryn_session::EntityKind::Creature,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 102,
            y: 200,
            floor: 7,
        },
        detail: oteryn_session::EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let mut push = |play: &mut PlayView, name: Option<&str>| {
        actor.display_name = name.and_then(|name| oteryn_session::EntityDisplayName::new(name).ok());
        play.apply_pushed(&Pushed {
            entities: Some(vec![actor]),
            appearances: Some(vec![oteryn_session::VisibleAppearance {
                entity: actor,
                look: None,
                light: None,
                forge_stacks: None,
            }]),
            ..Pushed::default()
        })
    };
    push(&mut play, None)?;
    let width = play.scene().atlas().width();
    let expected = pixels(&play)?;
    assert!(expected.iter().any(|(_, pixel)| pixel == &[255, 0, 0, 255]));
    push(&mut play, Some("Orc Warlord"))?;
    assert!(play.scene().atlas().width() > width);
    assert_eq!(pixels(&play)?, expected);
    Ok(())
}

#[test]
fn minimap_autowalk_obeys_capability_gate() -> Result<(), BatchError> {
    for selected in [false, true] {
        let mut play = minimap_view()?;
        play.set_live_map(&snapshot(100))?;
        let (link, mut commands, outbox) = play_channel();
        outbox.target_walk_initialize(selected);
        assert!(play.minimap_click(66.0, 58.0));
        assert_eq!(play.tick(&link), Ok(()));
        if selected {
            assert_eq!(
                commands.try_recv(),
                Ok(crate::combat_input::PlayCommand::TargetWalk(
                    ActorPosition {
                        x: 101,
                        y: 200,
                        floor: 7
                    }
                ))
            );
        } else {
            assert!(commands.try_recv().is_err());
            assert_eq!(play.tick(&link), Ok(()));
            assert!(play.hud_status().contains("Server walking unavailable"));
        }
        assert_eq!(play.own(), TileCoord::new(100, 200));
    }
    Ok(())
}

fn minimap_view() -> Result<PlayView, BatchError> {
    PlayView::new(TileCoord::new(100, 200), 7, &[])
}

fn snapshot(x: i32) -> oteryn_session::world_map::WorldMapViewSnapshot {
    let mut map = super::feature_local_world_view::live_snapshot(x);
    map.header.origin.floor = 7;
    map.header.first_visible_floor = 7;
    for tile in &mut map.tiles {
        tile.position.floor = 7;
    }
    map
}

#[test]
fn minimap_rectangle_captures_clicks_before_world_selection() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    let beneath =
        crate::input::click_tile(play.scene().view(), 4.0, 4.0).ok_or(BatchError::InvalidView)?;
    let creature = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: oteryn_session::EntityKind::Creature,
        entity: EntityRef {
            identity: [3; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: beneath.x,
            y: beneath.y,
            floor: 7,
        },
        detail: oteryn_session::EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    play.apply_pushed(&Pushed {
        entities: Some(vec![creature]),
        ..Pushed::default()
    })?;
    play.click_screen(4.0, 4.0)?;
    assert_eq!(play.scene().target(), None);
    // Too far for one walk command: the client looks for the way itself.
    assert_eq!(
        play.steps.long_walk.as_ref().map(|walk| walk.goal()),
        Some(ActorPosition {
            x: 86,
            y: 187,
            floor: 7
        })
    );
    assert!(play.inputs.is_empty());
    let mut hidden = play.preferences().clone();
    hidden.visible_panels.retain(|p| p != "minimap");
    assert!(play.set_preferences(hidden).is_ok());
    play.click_screen(4.0, 4.0)?;
    assert_eq!(
        play.scene().target().and_then(|t| t.entity),
        Some(creature.entity)
    );
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(creature.position))
    );
    Ok(())
}

#[test]
fn persistent_minimap_pan_zoom_and_floor_selection_share_the_click_projection()
-> Result<(), BatchError> {
    let mut play = minimap_view()?;
    let mut ground = snapshot(100);
    ground.tiles[0].ground_speed = 100;
    play.set_live_map(&ground)?;
    play.set_live_map(&snapshot(1000))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        assert!(map.cells.contains_key(&(7, 100, 200)));
        map.tracking = false;
        map.x = 100;
        map.y = 200;
        map.zoom = 4;
        map.floor = 6;
    }
    play.rebuild()?;
    assert!(play.minimap_click(66.0, 58.0));
    assert!(play.inputs.is_empty()); // Browsing another floor never sends a walking command.
    crate::play::feature_local_minimap::state::lock(&play.minimap).floor = 7;
    play.rebuild()?;
    assert!(play.minimap_click(66.0, 58.0));
    assert_eq!(
        play.inputs.pop_front(),
        Some(Input::TargetWalk(ActorPosition {
            x: 106,
            y: 202,
            floor: 7
        }))
    );
    Ok(())
}

#[test]
fn minimap_transfer_round_trips_scoped_memory_and_markers_without_changing_world()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{MinimapMark, MinimapMemory, PreferenceStore, SettingsState};
    let mut play = minimap_view()?;
    let mut map = snapshot(100);
    play.set_live_map(&map)?;
    let mut memory = play.preferences().minimap.clone();
    assert_eq!(memory.tiles.len(), map.tiles.len());
    memory.add_mark(MinimapMark {
        x: 101,
        y: 200,
        floor: 7,
        label: "Meeting place".into(),
    })?;
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("clientgap-map");
    std::fs::create_dir_all(&root)?;
    let file = root.join("map.json");
    memory.export_new(&file)?;
    assert!(memory.export_new(&file).is_err());
    let loaded = MinimapMemory::import(&file)?;
    assert_eq!(loaded, memory);
    let mut mismatched = play.preferences().clone();
    mismatched.minimap = loaded.clone();
    if let Some(binding) = &mut mismatched.minimap.binding {
        binding.epoch += 99;
    }
    play.set_preferences(mismatched)?;
    assert!(play.scene.minimap_memory.tiles.is_empty());
    let old_world = play.local.world();
    let old_own = play.own();
    let mut prefs = play.preferences().clone();
    prefs.minimap = loaded;
    play.set_preferences(prefs.clone())?;
    assert!(std::sync::Arc::ptr_eq(&old_world, &play.local.world()));
    assert_eq!(play.own(), old_own);
    assert!(play.inputs.is_empty());
    let path = root.join("settings.json");
    let mut store = PreferenceStore::load(path.clone())?;
    store.apply(prefs.clone())?;
    assert_eq!(PreferenceStore::load(path)?.preferences().minimap, memory);
    let mut settings = SettingsState::new(None);
    settings.restore(&mut play, [960, 540])?;
    assert_eq!(settings.preferences.minimap, memory);
    let mut reset = settings.preferences.clone();
    reset.minimap = MinimapMemory::default();
    settings.apply(reset);
    settings.restore(&mut play, [960, 540])?;
    assert!(play.preferences().minimap.tiles.is_empty());
    // A new server observation repopulates memory; a content/reset binding change
    // invalidates old observations and markers instead of mixing map scopes.
    map.header.reset_epoch += 1;
    play.set_live_map(&map)?;
    settings.restore(&mut play, [960, 540])?;
    assert_eq!(
        settings
            .preferences
            .minimap
            .binding
            .as_ref()
            .map(|b| b.epoch),
        Some(map.header.reset_epoch)
    );
    assert!(settings.preferences.minimap.marks.is_empty());
    let mut invalid = memory.clone();
    invalid.tiles.push(invalid.tiles[0]);
    std::fs::write(&file, serde_json::to_vec(&invalid)?)?;
    assert!(MinimapMemory::import(&file).is_err());
    std::fs::write(&file, vec![b' '; 1024 * 1024 + 1])?;
    assert!(MinimapMemory::import(&file).is_err());
    let scoped_path = root.join("character-settings.json");
    let mut scoped = SettingsState::new(Some(scoped_path.clone()));
    scoped.select_character(Some([1; 16]));
    let mut observed = minimap_view()?;
    observed.set_live_map(&map)?;
    scoped.restore(&mut observed, [960, 540])?;
    let remembered = scoped.preferences.minimap.clone();
    assert!(!remembered.tiles.is_empty());
    scoped.select_character(Some([2; 16]));
    scoped.restore(&mut observed, [960, 540])?;
    assert!(observed.preferences().minimap.tiles.is_empty());
    let mut restarted = SettingsState::new(Some(scoped_path));
    restarted.select_character(Some([1; 16]));
    assert_eq!(restarted.preferences.minimap, remembered);
    Ok(())
}

#[test]
fn minimap_world_switch_reanchors_camera_without_losing_same_world_pan() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    play.bind_minimap_world("11111111-1111-4111-8111-111111111111");
    play.set_live_map(&snapshot(100))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.pan(50, 50);
        map.zoom = 4;
    }
    play.bind_minimap_world("22222222-2222-4222-8222-222222222222");
    play.apply(&moved_to(110, 202, 7))?;
    play.rebuild()?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        assert_eq!((map.x, map.y, map.floor, map.zoom), (110, 202, 7, 1));
        assert!(map.tracking);
        map.pan(2, 0);
    }
    play.bind_minimap_world("22222222-2222-4222-8222-222222222222");
    assert!(!crate::play::feature_local_minimap::state::lock(&play.minimap).tracking);
    Ok(())
}

#[test]
fn minimap_edge_clicks_never_queue_out_of_world_navigation() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.zoom = 4;
        map.pan(i32::MAX, i32::MIN);
        assert_eq!((map.x, map.y), (65_535, 0));
        map.x = 0;
        map.y = 0;
        map.zoom = 1;
    }
    assert!(play.minimap_click(58.0, 58.0));
    assert!(play.inputs.is_empty());
    // A minimap click walks at most 250 tiles: the player stands near the other edge.
    play.apply(&moved_to(65_400, 65_400, 7))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.x = 65_535;
        map.y = 65_535;
    }
    assert!(play.minimap_click(66.0, 58.0));
    assert!(play.inputs.is_empty());
    crate::play::feature_local_minimap::state::lock(&play.minimap).x = 65_534;
    assert!(play.minimap_click(66.0, 58.0));
    assert!(play.inputs.is_empty());
    assert_eq!(
        play.steps.long_walk.as_ref().map(|walk| walk.goal()),
        Some(ActorPosition {
            x: 65_535,
            y: 65_535,
            floor: 7
        })
    );
    Ok(())
}

#[test]
fn committed_quest_markers_reach_minimap_and_snapshot_replacement_clears_them()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::quest_log::{QuestLog, QuestMapMark, encode_quest_log};
    let mut play = minimap_view()?;
    let (link, _commands, outbox) = play_channel();
    let quest_snapshot = |revision,
                          log: &QuestLog|
     -> Result<oteryn_session::GatedSnapshot, Box<dyn std::error::Error>> {
        Ok(oteryn_session::GatedSnapshot {
            domain_id: 16,
            snapshot_type: 1,
            revision,
            payload: encode_quest_log(log).map_err(|e| format!("{e:?}"))?,
        })
    };
    play.set_live_map(&snapshot(100))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.tracking = false;
        map.x = 31948;
        map.y = 31924;
    }
    let crosses = |play: &PlayView| {
        play.scene()
            .sprites()
            .instances()
            .iter()
            .filter(|q| q.size == [4.0, 2.0] || q.size == [2.0, 4.0])
            .count()
    };
    let marks = vec![QuestMapMark {
        x: 31948,
        y: 31924,
        floor: 7,
        text: "Treasure".into(),
    }];
    outbox.quest_initialize(
        oteryn_client_runtime::quest_log::QuestState::from_snapshot(
            &[16],
            Some(&quest_snapshot(1, &QuestLog::default())?),
        )
        .map_err(|e| format!("{e:?}"))?,
    );
    outbox.push(vec![oteryn_session::SessionEvent::QuestLog(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: QuestLog {
                map_marks: marks.clone(),
                ..QuestLog::default()
            },
        },
    )]);
    play.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert_eq!(crosses(&play), 2);
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        assert_eq!(map.quest_markers.len(), 1);
        assert_eq!(
            (
                map.quest_markers[0].x,
                map.quest_markers[0].y,
                map.quest_markers[0].floor
            ),
            (31948, 31924, 7)
        );
        assert_eq!(map.quest_markers[0].label, "Treasure");
        assert!(map.markers.is_empty());
        assert!(map.remove_marker(31948, 31924, 7).is_err());
        assert!(
            map.edit_marker(31948, 31924, 7, "changed".into(), 1)
                .is_err()
        );
        // The player's own mark on the same tile stays the player's to edit and remove.
        let mark = std::mem::take(&mut map.quest_markers);
        map.edit_marker(31948, 31924, 7, "mine".into(), 1)?;
        map.quest_markers = mark;
        map.edit_marker(31948, 31924, 7, "renamed".into(), 2)?;
        assert_eq!(map.markers[0].label, "renamed");
        map.feedback.clear();
        map.request_marker_edit((31948, 31924, 7));
        assert_eq!(map.feedback, "", "the editor opens on the own mark");
        map.remove_marker(31948, 31924, 7)?;
        assert!(map.markers.is_empty());
        map.request_marker_edit((31948, 31924, 7));
        assert_ne!(std::mem::take(&mut map.feedback), "");
    }
    let personal = oteryn_client_ui::personal_map_marks::PersonalMapMarks(vec![
        oteryn_client_ui::personal_map_marks::PersonalMapMark {
            key: "sterling".into(),
            x: 31948,
            y: 31924,
            floor: 7,
            text: "Treasure".into(),
        },
    ]);
    outbox.personal_map_marks_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 3,
        status: CommandStatus::Accepted,
        payload: personal.encode().ok_or("personal mark encoding")?,
    })?;
    play.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        crosses(&play),
        0,
        "capability 451 suppresses the duplicate legacy icon"
    );
    assert_eq!(
        crate::play::feature_local_minimap::state::lock(&play.minimap).quest_marks,
        personal
    );
    outbox.push(vec![oteryn_session::SessionEvent::GatedSnapshotReplaced(
        oteryn_session::AppliedDelta {
            server_sequence: 4,
            base_revision: 2,
            new_revision: 10,
            value: quest_snapshot(10, &QuestLog::default())?,
        },
    )]);
    play.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(
        crate::play::feature_local_minimap::state::lock(&play.minimap)
            .quest_markers
            .is_empty()
    );
    assert_eq!(crosses(&play), 0);
    assert_eq!(
        crate::play::feature_local_minimap::state::lock(&play.minimap).quest_marks,
        personal
    );
    Ok(())
}

#[cfg(bevy_shell)]
impl PlayView {
    /// The player has explored its row of tiles as far as `to`.
    pub fn bevy_explored_row(&mut self, to: i32) {
        let mut map = crate::play::feature_local_minimap::state::lock(&self.minimap);
        for x in self.own.x..=to {
            map.cells.insert((self.floor, x, self.own.y), 24);
            map.ground.insert((self.floor, x, self.own.y), true);
        }
    }

    pub fn bevy_minimap_colours_fixture(&mut self) {
        let mut map = crate::play::feature_local_minimap::state::lock(&self.minimap);
        map.cells.insert((self.floor, self.own.x, self.own.y), 180);
        map.markers
            .push(crate::play::feature_local_minimap::state::Marker {
                x: self.own.x + 1,
                y: self.own.y,
                floor: self.floor,
                label: "Blue marker".into(),
                color: 1,
            });
    }
}

#[test]
fn remembered_terrain_and_marks_follow_the_browsed_floor() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.cells.clear();
        map.tracking = false;
        map.x = 140;
        map.y = 240;
        map.floor = 6;
    }
    play.scene.minimap_memory.tiles = vec![(140, 240, 7, 100), (141, 240, 6, 100)];
    play.scene.minimap_memory.marks = [7, 6]
        .into_iter()
        .enumerate()
        .map(|(i, floor)| crate::play::MinimapMark {
            x: 140 + i as i32,
            y: 240,
            floor,
            label: "Floor mark".into(),
        })
        .collect();
    play.scene.set_minimap(true, play.minimap.clone(), 7)?;
    let quads = mini(&play);
    assert_eq!(
        quads.iter().filter(|q| q.position == [60.0, 56.0]).count(),
        1
    );
    assert_eq!(
        quads.iter().filter(|q| q.position == [64.0, 56.0]).count(),
        3
    );
    crate::play::feature_local_minimap::state::lock(&play.minimap).floor = 7;
    play.scene.set_minimap(true, play.minimap.clone(), 7)?;
    let quads = mini(&play);
    assert_eq!(
        quads.iter().filter(|q| q.position == [60.0, 56.0]).count(),
        3
    );
    assert_eq!(
        quads.iter().filter(|q| q.position == [64.0, 56.0]).count(),
        1
    );
    Ok(())
}

#[test]
fn zoomed_cells_retain_exploration_between_sampled_coordinates() -> Result<(), BatchError> {
    for zoom in [2, 4, 8] {
        let mut play = minimap_view()?;
        play.set_live_map(&snapshot(100))?;
        {
            let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
            map.cells.clear();
            map.tracking = false;
            map.x = 140;
            map.y = 240;
            map.floor = 6;
            map.zoom = zoom;
            map.cells.insert((6, 140 + zoom - 1, 240 + zoom - 1), 55);
            // Outside the cell, and on another floor, must not colour empty cells.
            map.cells.insert((7, 140, 240 + zoom), 55);
        }
        play.scene.minimap_memory.tiles = vec![(140 + 2 * zoom - 1, 240 + zoom - 1, 6, 100)];
        play.scene.minimap_memory.marks = vec![crate::play::MinimapMark {
            x: 140 + 3 * zoom - 1,
            y: 240 + zoom - 1,
            floor: 6,
            label: "Zoom mark".into(),
        }];
        play.scene.set_minimap(true, play.minimap.clone(), 7)?;
        // Each tile has its own pixels; at zoom 8 two tiles share one.
        let side = (4 / zoom).max(1);
        let last = (4 - side) as f32;
        let quads = play.scene.sprites().instances();
        for (left, size) in [(60., side as f32), (64., side as f32), (68., 4.)] {
            let position = [left + last, 56. + last];
            assert_eq!(
                quads
                    .iter()
                    .filter(|q| q.position == position && q.size == [size; 2])
                    .count(),
                1,
                "zoom {zoom} at {position:?}"
            );
        }
        // The other floor and the empty cells stay black.
        assert!(
            !quads
                .iter()
                .any(|q| q.position == [60., 60.] && q.size == [side as f32; 2])
        );
    }
    Ok(())
}

#[test]
fn live_minimap_uses_the_same_palette_cell_at_every_zoom() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    let mut snapshot = snapshot(101);
    snapshot.tiles[0].ground_speed = 100;
    play.set_live_map(&snapshot)?;
    let at = [64., 56.];
    let color = mini(&play).into_iter().rfind(|quad| quad.position == at).ok_or(BatchError::InvalidView)?;
    assert_eq!(color.uv[0], color.uv[2]);
    assert_eq!(color.uv[1], color.uv[3]);
    {
        let mut map = crate::play::feature_local_minimap::state::lock(&play.minimap);
        map.zoom = 2;
        map.tracking = false;
        map.x = 101;
    }
    play.rebuild()?;
    assert!(
        play.scene()
            .sprites()
            .instances()
            .iter()
            .any(|q| q.uv == color.uv && q.position == [60., 56.])
    );
    // Close to the map the tile is a large square around the same middle.
    crate::play::feature_local_minimap::state::lock(&play.minimap).zoom = -8;
    play.rebuild()?;
    assert!(
        play.scene()
            .sprites()
            .instances()
            .iter()
            .any(|q| q.uv == color.uv && q.position == [46., 42.] && q.size == [32.; 2])
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn the_tooltip_names_the_mark_that_a_click_walks_to() -> Result<(), Box<dyn std::error::Error>> {
    let play = zoomed_minimap_with_marks()?;
    for (pixel, label, tile) in [
        // Green lies on Red, but is transparent here.
        ((62, 56), Some("Red"), (101, 200, 7)),
        ((63, 57), Some("Green"), (102, 200, 7)),
        ((65, 56), None, (105, 200, 7)),
    ] {
        assert_eq!(
            play.minimap_mark_label(pixel.0, pixel.1).as_deref(),
            label,
            "{pixel:?}"
        );
        assert_eq!(play.minimap_position(pixel.0, pixel.1), Some(tile));
    }
    Ok(())
}

#[test]
fn a_click_on_the_own_cross_walks_nowhere_at_any_zoom() -> Result<(), BatchError> {
    let mut play = minimap_view()?;
    play.set_live_map(&snapshot(100))?;
    for zoom in [1, 2, 4, 128] {
        crate::play::feature_local_minimap::state::lock(&play.minimap).zoom = zoom;
        assert!(play.minimap_click(62.0, 58.0));
        assert!(play.inputs.is_empty(), "zoom {zoom}");
    }
    // Beside the cross the click still means the ground under the pointer.
    assert_eq!(play.minimap_position(66, 56), Some((292, 200, 7)));
    Ok(())
}
