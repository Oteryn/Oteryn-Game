/// A World-size population: what a turn does for a few players must not cost its creatures.
const WORLD_CREATURES: i32 = 20_000;

fn world_runtime() -> ChannelRuntimeV1 {
    let mut runtime = runtime(24_000);
    let at = |index: i32| MovementLocalPosition {
        x: index % 200,
        y: index / 200,
        floor: 7,
    };
    for index in 0..WORLD_CREATURES {
        runtime
            .admit_pinned_test_creature(at(index))
            .expect("creature");
        if index % 4_000 == 0 {
            let reservation = runtime
                .reserve_fresh_session(session(100 + index as u64))
                .expect("reserve");
            let actor = runtime.commit_fresh_session(reservation).expect("commit");
            runtime
                .initialize_pinned_test_position(actor, at(WORLD_CREATURES + index))
                .expect("position");
        }
    }
    runtime
}

/// The fastest of a few runs, so a busy machine cannot turn the comparison around.
fn fastest<T>(mut work: impl FnMut() -> T) -> std::time::Duration {
    (0..5)
        .map(|_| {
            let started = std::time::Instant::now();
            std::hint::black_box(work());
            started.elapsed()
        })
        .min()
        .expect("runs")
}

/// A spell batch, a creature step and a summon each copy the carrier for staging or rollback.
/// That copy once duplicated every creature and held the Channel owner for the whole time.
#[test]
fn a_carrier_copy_does_not_duplicate_the_world_creatures() {
    let runtime = world_runtime();
    let duplicate = fastest(|| runtime.carrier.slots.iter().cloned().collect::<Vec<_>>());
    let copy = fastest(|| runtime.carrier.clone());
    eprintln!("world duplicate {duplicate:?}, carrier copy {copy:?}");
    assert!(copy * 10 < duplicate, "{copy:?} against {duplicate:?}");
}

#[test]
fn a_player_census_does_not_visit_the_world_creatures() {
    let runtime = world_runtime();
    let world = fastest(|| runtime.positioned_melee_census().expect("world"));
    let players = fastest(|| runtime.positioned_melee_player_census().expect("players"));
    eprintln!("world census {world:?}, player census {players:?}");
    assert!(players * 10 < world, "{players:?} against {world:?}");
}

/// Every step of every actor asks whether a tile is free.
#[test]
fn a_tile_check_does_not_visit_the_world_creatures() {
    let runtime = world_runtime();
    let context = runtime.pinned_position_context();
    let free = LocalPosition {
        x: 500,
        y: 500,
        floor: 7,
    };
    let world = fastest(|| runtime.positioned_melee_census().expect("world"));
    let tile = fastest(|| {
        assert!(
            !runtime
                .carrier
                .cell_occupied_unless(context, free, |_| false)
        )
    });
    eprintln!("world census {world:?}, tile check {tile:?}");
    assert!(tile * 5 < world, "{tile:?} against {world:?}");
}

/// One player's screen, one stone plate and the talking NPCs are asked for on every pass.
#[test]
fn questions_about_a_few_places_do_not_visit_the_world_creatures() {
    let runtime = world_runtime();
    let centre = MovementLocalPosition {
        x: 100,
        y: 50,
        floor: 7,
    };
    let world = fastest(|| runtime.visible_entities());
    let talkers = fastest(|| runtime.visible_players_and_npcs());
    let plate = fastest(|| assert_eq!(runtime.live_creature_on(centre), Ok(true)));
    let waves = fastest(|| runtime.carrier.slots.linked_wave_indexes().count());
    eprintln!("world {world:?}, talkers {talkers:?}, plate {plate:?}, waves {waves:?}");
    for few in [talkers, plate, waves] {
        assert!(few * 5 < world, "{few:?} against {world:?}");
    }
}

/// The narrow questions name exactly what the full view holds there.
#[test]
fn narrow_views_agree_with_the_full_view() {
    let mut runtime = world_runtime();
    runtime
        .place_dynamic_npc(
            "oteryn:npc.scale",
            npc_actor::NpcPlacement {
                floor: -7,
                y: 500,
                x: 500,
                direction: MovementFacing::South,
            },
        )
        .expect("npc");
    let all = runtime.visible_entities();
    let centre = MovementLocalPosition {
        x: 3,
        y: 98,
        floor: 7,
    };
    let near = runtime.visible_entities_near(centre, 8);
    let expected = |entities: &VisibleRuntimeEntities| {
        let mut wanted = entities.clone();
        let inside = |at: MovementLocalPosition| {
            at.x.abs_diff(centre.x) <= 8 && at.y.abs_diff(centre.y) <= 8
        };
        wanted.players.retain(|entity| inside(entity.position));
        wanted.creatures.retain(|entity| inside(entity.position));
        wanted.npcs.retain(|entity| inside(entity.position));
        wanted
    };
    assert_eq!(near, expected(&all));
    // One screen of creatures and no others were looked at.
    let looked_at = runtime
        .carrier
        .slots
        .indexes_near(
            runtime.pinned_position_context(),
            LocalPosition {
                x: centre.x,
                y: centre.y,
                floor: centre.floor,
            },
            8,
        )
        .count();
    assert_eq!(looked_at, near.creatures.len() + near.players.len());
    assert!(!near.creatures.is_empty());
    let few = runtime.visible_players_and_npcs();
    assert_eq!(few.players, all.players);
    assert_eq!(few.npcs, all.npcs);
    assert_eq!(few.npcs.len(), 1);
    assert!(few.creatures.is_empty());
    let empty = MovementLocalPosition { x: 900, ..centre };
    assert_eq!(runtime.live_creature_on(empty), Ok(false));
}

/// The player and health-event questions answer as the full census does, after every kind of
/// slot change, and a written copy never changes the original.
#[test]
fn slot_questions_follow_every_change_and_copies_stay_apart() {
    fn assert_agree(runtime: &ChannelRuntimeV1) {
        let players = |census: Vec<(_, _, Option<GameSessionId>)>| {
            census
                .into_iter()
                .filter_map(|(actor, at, session)| Some((actor, at, session?)))
                .collect::<Vec<_>>()
        };
        assert_cells_agree(runtime);
        assert_eq!(
            runtime.positioned_player_census(),
            runtime.positioned_actor_census().map(players)
        );
        assert_eq!(
            runtime.positioned_melee_player_census(),
            runtime.positioned_melee_census().map(players)
        );
        let watched = runtime
            .carrier
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| {
                matches!(slot, Slot::CreatureOccupied { target_identity, .. }
                    if target_identity.as_ref() == b"oteryn:creature.rupture")
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        assert_eq!(
            runtime
                .carrier
                .slots
                .health_event_indexes()
                .collect::<Vec<_>>(),
            watched
        );
    }
    fn assert_cells_agree(runtime: &ChannelRuntimeV1) {
        let context = runtime.pinned_position_context();
        let other = PreProductionPositionContext {
            map_revision_marker: context.map_revision_marker + 1,
            ..context
        };
        let slots = &runtime.carrier.slots;
        for (index, slot) in slots.iter().enumerate() {
            let held = match slot {
                Slot::Occupied {
                    position: Some(held),
                    ..
                }
                | Slot::CreatureOccupied {
                    position: Some(held),
                    ..
                } => held,
                _ => continue,
            };
            assert!(
                slots
                    .indexes_at(held.context, held.position)
                    .any(|at| at == index)
            );
            // An actor of another map revision is named wherever the question is.
            assert!(slots.indexes_at(other, held.position).any(|at| at == index));
            let mut away = held.position;
            away.floor += 1;
            assert!(slots.indexes_at(held.context, away).all(|at| at != index));
        }
    }
    let at = |x: i32| MovementLocalPosition { x, y: 5, floor: 7 };
    let mut runtime = runtime(40);
    assert_agree(&runtime);
    let mut players = Vec::new();
    for index in 0..18 {
        runtime
            .admit_pinned_test_creature(at(index))
            .expect("creature");
        assert_agree(&runtime);
        if index % 6 == 0 {
            let reservation = runtime
                .reserve_fresh_session(session(200 + index as u64))
                .expect("reserve");
            assert_agree(&runtime);
            let actor = runtime.commit_fresh_session(reservation).expect("commit");
            runtime
                .initialize_pinned_test_position(actor, at(100 + index))
                .expect("position");
            assert_agree(&runtime);
            players.push(actor);
        }
    }
    let watched = runtime
        .admit_pinned_monster_lab_creature(at(50), "oteryn:creature.rupture", 20)
        .expect("watched creature");
    assert_agree(&runtime);
    assert_eq!(runtime.carrier.slots.health_event_indexes().count(), 1);

    let before = runtime.carrier.clone();
    for actor in [players[1], watched] {
        runtime
            .carrier
            .remove(&runtime.continuity, actor.0)
            .expect("remove");
        assert_agree(&runtime);
    }
    assert_ne!(runtime.carrier, before);
    assert_eq!(before.slots.player_indexes().count(), 3);
    assert_eq!(before.slots.health_event_indexes().count(), 1);
    runtime.carrier = before;
    assert_agree(&runtime);
    assert_eq!(runtime.carrier.slots.player_indexes().count(), 3);
}
