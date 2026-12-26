/// A deterministic draw sequence (splitmix64) for the slot index cases.
struct SlotIndexDraws(u64);

impl SlotIndexDraws {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)) % bound
    }

    /// A cell of a small area across several sectors, both signs and four floors.
    fn cell(&mut self) -> MovementLocalPosition {
        MovementLocalPosition {
            x: self.below(70) as i32 - 35,
            y: self.below(40) as i32 - 20,
            floor: self.below(4) as i16 + 5,
        }
    }

    fn actor(&mut self, actors: &[ExactActorRef]) -> Option<ExactActorRef> {
        let count = u64::try_from(actors.len())
            .ok()
            .filter(|count| *count > 0)?;
        actors.get(self.below(count) as usize).copied()
    }
}

fn slot_index_local(at: MovementLocalPosition) -> LocalPosition {
    LocalPosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

/// One pseudo-random insert, move, floor change, death, removal, rollback or slot change.
fn slot_index_change(
    runtime: &mut ChannelRuntimeV1,
    draws: &mut SlotIndexDraws,
    actors: &mut Vec<ExactActorRef>,
    next_session: &mut u64,
    foreign: bool,
) {
    let cell = draws.cell();
    let kind = draws.below(24);
    if kind < 5 {
        let admitted = if foreign && draws.below(4) == 0 {
            runtime.admit_test_creature(cell)
        } else {
            runtime.admit_pinned_test_creature(cell)
        };
        actors.extend(admitted);
        return;
    }
    if kind < 7 {
        *next_session += 1;
        if let Ok(reservation) = runtime.reserve_fresh_session(session(*next_session)) {
            let actor = runtime.commit_fresh_session(reservation).expect("commit");
            // One in four stays committed without a position until a later draw removes it.
            if draws.below(4) != 0 {
                runtime
                    .initialize_pinned_test_position(actor, cell)
                    .expect("position");
            }
            actors.push(actor);
        }
        return;
    }
    let Some(actor) = draws.actor(actors) else {
        return;
    };
    let index = actor.actor_local_id() as usize - 1;
    match kind {
        7..=16 => {
            let read = runtime.carrier.read_position(&runtime.continuity, actor.0);
            if let Ok(from) = read {
                // A dead creature or a taken cell can refuse; either way both reads must agree.
                let _ = runtime.carrier.compare_commit_position(
                    &runtime.continuity,
                    from,
                    from.version.context,
                    slot_index_local(cell),
                );
            } else if let Slot::NpcOccupied { position, .. } = &mut runtime.carrier.slots[index] {
                position.position = slot_index_local(cell);
            }
        }
        17..=19 => {
            if runtime.remove_test_actor(actor).is_ok() {
                actors.retain(|held| *held != actor);
            }
        }
        20 => {
            if let Slot::CreatureOccupied { health, .. } = &mut runtime.carrier.slots[index] {
                *health = 0;
            }
        }
        21 => {
            let before = runtime.carrier.clone();
            for _ in 0..3 {
                let _ = runtime.admit_pinned_test_creature(draws.cell());
            }
            let _ = runtime.remove_test_actor(actor);
            runtime.carrier = before;
        }
        // Slot kinds whose own admission needs qualified Content.
        22 => {
            if let Slot::CreatureOccupied {
                generation,
                position: Some(position),
                ..
            } = runtime.carrier.slots[index].clone()
            {
                runtime.carrier.slots[index] = Slot::NpcOccupied {
                    generation,
                    key: Arc::from("test:npc"),
                    placement_cell: position.position,
                    placement: position.position,
                    position,
                    hireling: None,
                    tile_entry_order: 1,
                };
            }
        }
        _ => {
            let planned = runtime.carrier.slots[index].clone();
            if let Slot::CreatureOccupied { generation, .. } = planned {
                runtime.carrier.slots[index] = Slot::CreatureReserved {
                    generation,
                    owner: actor,
                    session: session(1),
                    planned: Box::new(planned),
                };
            }
        }
    }
}

/// The narrow view against the full view, around `centre`.
fn slot_index_agrees(runtime: &ChannelRuntimeV1, centre: MovementLocalPosition, reach: u16) {
    let near = |at: MovementLocalPosition| {
        at.x.abs_diff(centre.x) <= u32::from(reach) && at.y.abs_diff(centre.y) <= u32::from(reach)
    };
    let all = runtime.visible_entities();
    let found = runtime.visible_entities_near(centre, reach);
    for (mut all, mut found) in [
        (all.players, found.players),
        (all.creatures, found.creatures),
        (all.settling_creatures, found.settling_creatures),
        (all.npcs, found.npcs),
    ] {
        // The narrow view may also name actors beyond `reach`; it never misses one within it.
        all.retain(|entry| near(entry.position));
        found.retain(|entry| near(entry.position));
        all.sort_by_key(|entry| entry.actor.actor_local_id());
        found.sort_by_key(|entry| entry.actor.actor_local_id());
        assert_eq!(found, all);
    }
}

/// The census near `centre` and the creatures on it against the census of everyone. An actor of
/// another context refuses the full census; the narrow one then has nothing to be compared with.
fn slot_census_agrees(
    runtime: &ChannelRuntimeV1,
    centre: MovementLocalPosition,
    reach: u16,
    also: Option<ExactActorRef>,
) {
    let Ok(all) = runtime.positioned_melee_census() else {
        return;
    };
    let near = |at: MovementLocalPosition| {
        at.x.abs_diff(centre.x) <= u32::from(reach) && at.y.abs_diff(centre.y) <= u32::from(reach)
    };
    let wanted = |row: &(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )| { row.2.is_some() || near(row.1.position()) || Some(row.0) == also };
    let mut found = runtime
        .positioned_melee_census_near([centre], reach, also)
        .expect("near census");
    assert!(found.iter().all(|row| all.contains(row)));
    found.retain(wanted);
    assert_eq!(
        found,
        all.iter()
            .copied()
            .filter(|row| wanted(row))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        runtime.positioned_creatures_at(centre),
        all.iter()
            .filter(|row| row.2.is_none() && row.1.position() == centre)
            .map(|row| (row.0, row.1))
            .collect::<Vec<_>>()
    );
    // Actors just outside may be named by the index; no player there is missing or doubled.
    for include_control_lost in [true, false] {
        let everyone = if include_control_lost {
            runtime.positioned_melee_player_census()
        } else {
            runtime.positioned_player_census()
        }
        .expect("player census");
        let mut players = runtime
            .positioned_players_near(centre, reach, include_control_lost)
            .expect("near players");
        assert!(players.iter().all(|row| everyone.contains(row)));
        players.retain(|row| near(row.1.position()));
        assert_eq!(
            players,
            everyone
                .iter()
                .copied()
                .filter(|row| near(row.1.position()))
                .collect::<Vec<_>>()
        );
        if include_control_lost {
            for (actor, _, session) in &everyone {
                assert_eq!(runtime.positioned_player_session(*actor), Some(*session));
            }
        }
    }
    for (actor, _, session) in &all {
        assert_eq!(runtime.positioned_player_session(*actor), *session);
    }
    // The players a session names, one by one and in one pass, against the census of everyone.
    let everyone = runtime.positioned_player_census().expect("player census");
    let by_session = runtime
        .positioned_players_by_session()
        .expect("players by session");
    for session in all.iter().filter_map(|row| row.2) {
        let mut of_session = everyone.iter().filter(|row| row.2 == session);
        let wanted = match (of_session.next(), of_session.next()) {
            (Some(row), None) => Ok(Some((row.0, row.1))),
            (None, _) => Ok(None),
            _ => Err(CarrierError::PlayerReservationMismatch),
        };
        assert_eq!(runtime.positioned_player_for_session(session), wanted);
        assert_eq!(
            by_session.get(&session).copied(),
            wanted.ok().flatten().map(|found| found.1)
        );
    }
    assert_eq!(
        runtime.positioned_melee_player_rows().expect("player rows"),
        all.iter()
            .copied()
            .filter(|row| row.2.is_some())
            .collect::<Vec<_>>()
    );
    let actors = runtime.positioned_actor_census().expect("actor census");
    let here = runtime
        .positioned_actors_near(centre, reach)
        .expect("near actors");
    assert_eq!(
        here.to_vec(),
        actors
            .iter()
            .copied()
            .filter(|row| near(row.1.position()))
            .collect::<Vec<_>>()
    );
    assert_eq!(runtime.validate_positioned_actors_near(&here), Ok(()));
    // Two corners of a rectangle that is wider than high.
    let wide = i32::from(reach);
    let corners = [
        (centre.x + wide, centre.y, centre.floor),
        (centre.x - 2 * wide, centre.y - 3, centre.floor),
    ];
    for (rows, include_control_lost) in [(&all, true), (&actors, false)] {
        assert_eq!(
            runtime
                .positioned_actors_around(corners, include_control_lost)
                .expect("actors around"),
            rows.iter()
                .copied()
                .filter(|row| {
                    let at = row.1.position();
                    (centre.x - 2 * wide..=centre.x + wide).contains(&at.x)
                        && (centre.y - 3..=centre.y).contains(&at.y)
                })
                .collect::<Vec<_>>()
        );
    }
    let view = runtime.visible_entities();
    runtime.learn_actor_names(5);
    for (entries, pick) in [
        (&view.players, 0),
        (&view.creatures, 1),
        (&view.settling_creatures, 2),
        (&view.npcs, 3),
    ] {
        for entry in entries {
            let identity = entry.actor.placement_identity();
            assert_eq!(runtime.placed_actor_named(identity), Some(entry.actor));
            let viewer = also.unwrap_or(entry.actor);
            let named = runtime.visible_entities_naming(viewer, identity);
            let shown = [
                &named.players,
                &named.creatures,
                &named.settling_creatures,
                &named.npcs,
            ];
            for (kind, shown) in shown.into_iter().enumerate() {
                assert_eq!(
                    shown
                        .iter()
                        .filter(|other| other.actor == entry.actor)
                        .count(),
                    usize::from(kind == pick)
                );
            }
        }
    }
    assert_eq!(runtime.placed_actor_named([0; 16]), None);
    assert_eq!(
        runtime.any_positioned_live_creature(),
        all.iter().any(|row| row.2.is_none())
    );
}

/// What a cast read around it stands while others move far away, and falls when somebody near
/// moves or comes. An identity names nobody once its actor is gone.
#[test]
fn what_was_read_near_a_place_rests_on_that_place_alone() {
    let mut runtime = runtime(8);
    let at = |x| MovementLocalPosition { x, y: 0, floor: 7 };
    let near = runtime.admit_pinned_test_creature(at(1)).expect("near");
    let far = runtime.admit_pinned_test_creature(at(500)).expect("far");
    let read = runtime.positioned_actors_near(at(0), 3).expect("read");
    assert_eq!(read.iter().map(|row| row.0).collect::<Vec<_>>(), [near]);
    let identity = far.placement_identity();
    assert_eq!(runtime.placed_actor_named(identity), Some(far));
    runtime.remove_test_actor(far).expect("far leaves");
    assert_eq!(runtime.placed_actor_named(identity), None);
    assert_eq!(runtime.validate_positioned_actors_near(&read), Ok(()));
    runtime
        .admit_pinned_test_creature(at(2))
        .expect("comes near");
    assert_eq!(
        runtime.validate_positioned_actors_near(&read),
        Err(CarrierError::PlayerReservationMismatch)
    );
}

/// The narrow view holds what the full view holds there after any sequence of inserts, moves,
/// floor changes, deaths, removals and rollbacks. Half of the runs hold actors of another
/// position context.
#[test]
fn narrow_views_follow_every_slot_change() {
    for seed in 0..6 {
        let mut draws = SlotIndexDraws(seed);
        let mut runtime = runtime(48);
        let mut actors = vec![
            runtime
                .admit_pinned_test_creature(draws.cell())
                .expect("creature"),
        ];
        let mut next_session = 100;
        for _ in 0..400 {
            slot_index_change(
                &mut runtime,
                &mut draws,
                &mut actors,
                &mut next_session,
                seed % 2 == 1,
            );
            let reach = draws.below(24) as u16;
            let random = draws.cell();
            slot_index_agrees(&runtime, random, reach);
            slot_census_agrees(&runtime, random, reach, draws.actor(&actors));
            // The cell an actor stands on is where the view is surely not empty.
            if let Some(held) = draws.actor(&actors)
                && let Ok(at) = runtime.read_actor_position(held)
            {
                slot_index_agrees(&runtime, at.position(), reach);
                slot_census_agrees(&runtime, at.position(), reach, None);
            }
        }
    }
}
