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

/// Every indexed read against the full read it replaces, around `centre`.
fn slot_index_agrees(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    centre: MovementLocalPosition,
    reach: u32,
) {
    let near = |at: MovementLocalPosition| {
        at.x.abs_diff(centre.x) <= reach && at.y.abs_diff(centre.y) <= reach
    };
    let all = runtime.visible_entities();
    let found = runtime.visible_entities_around(centre, reach);
    for (mut all, found) in [
        (all.players, found.players),
        (all.creatures, found.creatures),
        (all.settling_creatures, found.settling_creatures),
        (all.npcs, found.npcs),
    ] {
        all.retain(|entry| near(entry.position));
        all.sort_by_key(|entry| entry.actor.actor_local_id());
        assert_eq!(found, all);
    }
    for control_lost in [false, true] {
        let mut all = if control_lost {
            runtime.positioned_melee_census()
        } else {
            runtime.positioned_actor_census()
        };
        let own = all.as_ref().ok().and_then(|rows| {
            let (_, _, session) = rows.iter().find(|(held, _, _)| *held == actor)?;
            *session
        });
        if let Ok(rows) = &mut all {
            rows.retain(|(_, at, _)| near(at.position()));
        }
        assert_eq!(
            runtime.positioned_census_around(centre, reach, control_lost),
            all
        );
        assert_eq!(runtime.positioned_session(actor, control_lost), own);
    }
    let cell_reads = |runtime: &ChannelRuntimeV1| {
        let context = runtime.pinned_position_context();
        let local = slot_index_local(centre);
        (
            runtime.position_occupied_by_other(actor, centre),
            runtime.player_step_occupied(actor, centre, |_, _| true),
            runtime.current_cell_occupied_except(centre, actor),
            runtime.is_sole_current_actor_on_cell(actor),
            runtime.house_exit_cell_clear(local),
            runtime.carrier.cell_occupied(context, local),
        )
    };
    let indexed = cell_reads(runtime);
    runtime.carrier.slots.scan_all = true;
    let scanned = cell_reads(runtime);
    runtime.carrier.slots.scan_all = false;
    assert_eq!(indexed, scanned);
}

/// The sector index answers every read as the full scan does, in its order and with its refusals,
/// after any sequence of inserts, moves, floor changes, deaths, removals and rollbacks. Half of
/// the runs hold actors of another position context, which make the full reads refuse.
#[test]
fn indexed_reads_equal_the_full_scans() {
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
            let Some(actor) = draws.actor(&actors) else {
                continue;
            };
            let reach = draws.below(24) as u32;
            let random = draws.cell();
            slot_index_agrees(&mut runtime, actor, random, reach);
            // The cell another actor stands on decides most of the cell reads.
            if let Some(held) = draws.actor(&actors)
                && let Ok(at) = runtime.read_actor_position(held)
            {
                slot_index_agrees(&mut runtime, actor, at.position(), reach);
            }
        }
    }
}

/// A query for one player visits the actors of the sectors around it, not the 3,000 far ones.
#[test]
fn an_indexed_read_never_visits_far_actors() {
    let mut runtime = runtime(4_096);
    let at = |x: i32, y: i32| MovementLocalPosition { x, y, floor: 7 };
    for index in 0..3_000 {
        runtime
            .admit_pinned_test_creature(at(1_000 + 40 * (index % 60), 1_000 + 40 * (index / 60)))
            .expect("far creature");
    }
    let reservation = runtime.reserve_fresh_session(session(30)).expect("reserve");
    let player = runtime.commit_fresh_session(reservation).expect("commit");
    runtime
        .initialize_pinned_test_position(player, at(0, 0))
        .expect("position");
    for x in 1..=5 {
        runtime
            .admit_pinned_test_creature(at(x, 2))
            .expect("near creature");
    }
    let context = runtime.pinned_position_context();
    let slots = &runtime.carrier.slots;
    assert_eq!(runtime.carrier.occupied.len(), 3_006);
    assert_eq!(slots.near(at(0, 0), 16).len(), 6);
    assert_eq!(slots.deciding(at(0, 0), 16, context).len(), 6);
    assert_eq!(
        slots
            .deciding_cell(slot_index_local(at(3, 2)), context)
            .count(),
        6
    );
    assert_eq!(
        runtime
            .visible_entities_around(at(0, 0), 16)
            .creatures
            .len(),
        5
    );
}
