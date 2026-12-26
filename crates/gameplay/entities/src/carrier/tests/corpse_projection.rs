#[test]
fn corpse_decay_forgets_only_retired_bindings_under_the_current_owner() {
    let mut runtime = runtime(4);
    for local in 1..=2 {
        let projection = corpse_projection_at(&runtime.continuity, local);
        let actor = projection.occurrence.actor;
        runtime.carrier.retain_corpse_projection(projection);
        runtime
            .bind_corpse_item(
                actor,
                uuid_v7(u64::from(local)),
                "Item",
                "fixture:corpse",
                "r1",
            )
            .expect("a retained death binds its committed corpse");
    }
    runtime
        .retain_live_corpse_items(&BTreeSet::from([uuid_v7(2)]))
        .expect("the current owner reconciles a complete live read");
    let visible = runtime.carrier.bound_corpses(None);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].item.item_instance_id, uuid_v7(2));
    assert_eq!(
        runtime.carrier.corpse_projections.len(),
        2,
        "bounded death evidence survives"
    );

    runtime.retire_owner_cycle();
    assert!(runtime.retain_live_corpse_items(&BTreeSet::new()).is_err());
    assert_eq!(runtime.carrier.bound_corpses(None), visible);
}

#[test]
fn committed_pickup_reconciled_before_replay_preserves_corpse_identity() {
    let mut runtime = runtime(4);
    let projection = corpse_projection_at(&runtime.continuity, 1);
    let actor = projection.occurrence.actor;
    let item = uuid_v7(1);
    runtime.carrier.retain_corpse_projection(projection);
    runtime
        .bind_corpse_item(actor, item, "Item", "fixture:corpse", "r1")
        .expect("bind the minted corpse");
    let original = runtime
        .carrier
        .bound_corpses(None)
        .pop()
        .expect("visible corpse before pickup");
    runtime
        .retain_live_corpse_items(&BTreeSet::new())
        .expect("reconcile the committed Ground census");
    assert!(runtime.carrier.bound_corpses(None).is_empty());
    assert_eq!(runtime.corpse_item_binding_ids(), vec![item]);
    runtime
        .set_corpse_item_ground_position(item, None)
        .expect("replay the pickup");
    runtime
        .relocate_corpse_item(
            item,
            MovementLocalPosition {
                x: 1,
                y: 2,
                floor: 7,
            },
        )
        .expect("drop the same corpse");
    assert_eq!(
        runtime
            .carrier
            .bound_corpses(None)
            .pop()
            .expect("visible corpse after the drop")
            .identity,
        original.identity
    );
}

/// A limit that a test can fill. The product has the same one with a greater number.
const FEW: usize = 64;

fn rewards_of(carrier: &ChannelActorCarrier, actor: ExactActorRef) -> usize {
    carrier
        .corpse_projections
        .death(actor)
        .map_or(0, |death| death.rewards.len())
}

/// A body that lies there is not taken from the players for a death that shows none.
#[test]
fn a_body_on_the_ground_outlasts_deaths_without_one() {
    let mut runtime = runtime(4);
    runtime.carrier.corpse_projections.limit_to(FEW);
    let body = corpse_actor_at(&runtime.continuity, 1);
    let place = |runtime: &mut ChannelRuntimeV1, local: u32| {
        let projection = corpse_projection_at(&runtime.continuity, local);
        let actor = projection.occurrence.actor;
        runtime.carrier.retain_corpse_projection(projection);
        let item = uuid_v7(u64::from(local));
        runtime
            .bind_corpse_item(actor, item, "Item", "fixture:corpse", "r1")
            .expect("bind the corpse");
    };
    place(&mut runtime, 1);
    let max = u32::try_from(FEW).expect("bounded");
    for local in 2..=3 * max {
        let projection = corpse_projection_at(&runtime.continuity, local);
        runtime.carrier.retain_corpse_projection(projection);
    }
    assert!(runtime.retains_corpse_projection(body));
    assert_eq!(runtime.carrier.corpse_projections.len(), FEW);

    // A body that was carried away is no body on the Ground.
    runtime
        .set_corpse_item_ground_position(uuid_v7(1), None)
        .expect("carry the body away");
    runtime
        .carrier
        .retain_corpse_projection(corpse_projection_at(&runtime.continuity, 3 * max + 1));
    assert!(!runtime.retains_corpse_projection(body));
    assert!(!runtime.has_corpse_item_binding(uuid_v7(1)));

    // With bodies alone the oldest one goes.
    for local in 4 * max..=5 * max {
        place(&mut runtime, local);
    }
    assert_eq!(runtime.carrier.bound_corpses(None).len(), FEW);
    assert!(!runtime.has_corpse_item_binding(uuid_v7(u64::from(4 * max))));
}

/// A staged spell works on a copy of the carrier. What it does there stays there.
#[test]
fn a_copy_of_the_carrier_keeps_its_own_bodies() {
    let mut runtime = runtime(4);
    for local in 1..=200_u32 {
        let projection = corpse_projection_at(&runtime.continuity, local);
        let actor = projection.occurrence.actor;
        runtime.carrier.retain_corpse_projection(projection);
        runtime
            .bind_corpse_item(
                actor,
                uuid_v7(u64::from(local)),
                "Item",
                "fixture:corpse",
                "r1",
            )
            .expect("bind the corpse");
    }
    let copy = runtime.carrier.corpse_projections.clone();
    let before = runtime.carrier.bound_corpses(None);
    assert_eq!(before.len(), 200);
    runtime
        .set_corpse_item_ground_position(uuid_v7(7), None)
        .expect("carry a body away");
    let projection = corpse_projection_at(&runtime.continuity, 201);
    runtime.carrier.retain_corpse_projection(projection);
    assert_eq!(runtime.carrier.bound_corpses(None).len(), 199);
    assert_eq!(copy.len(), 200);
    runtime.carrier.corpse_projections = copy;
    assert_eq!(runtime.carrier.bound_corpses(None), before);
}

#[test]
fn evicting_a_corpse_projection_evicts_its_reward_occurrence() {
    let (continuity, mut carrier) = carrier(4);
    carrier.corpse_projections.limit_to(FEW);
    let context = spawn_position_context(&continuity);
    let actor = |local: u32| {
        ActorRef::from_scoped_owner_parts(
            continuity.runtime_scope,
            continuity.current_generation,
            ActorLocalId(local),
            ActorLocalGeneration(1),
        )
    };
    let projection = |local: u32| RuntimeCorpseProjection {
        death_at_ms: None,
        occurrence: CreatureDeathOccurrenceRef {
            actor: ExactActorRef(actor(local)),
            commit_binding: Box::new([]),
            damage: 1,
            health_before: 1,
        },
        position: VersionedPosition {
            actor_local_id: ActorLocalId(local),
            actor_local_generation: ActorLocalGeneration(1),
            context,
            position: LocalPosition {
                x: 0,
                y: 0,
                floor: 7,
            },
            revision: 1,
            last_translation_revision: 0,
            facing: None,
        },
    };
    for local in 0..2 {
        carrier.retain_corpse_projection(projection(local));
        carrier.corpse_projections.add_reward(
            ExactActorRef(actor(local)),
            DeathRewardOccurrence {
                actor: actor(local),
                character: [1; 16],
                occurrence: [2; 16],
            },
        );
    }
    let max = u32::try_from(FEW).expect("bounded");
    for local in 2..=max {
        carrier.retain_corpse_projection(projection(local));
    }
    assert_eq!(carrier.corpse_projections.len(), FEW);
    assert!(
        carrier
            .corpse_projections
            .death(ExactActorRef(actor(0)))
            .is_none()
    );
    assert_eq!(carrier.corpse_projections.reward_count(), 1);
    assert_eq!(rewards_of(&carrier, ExactActorRef(actor(1))), 1);
}

/// Codex 4248192466 (LOOT-LIVE-1): a projection pinned by an accepted kill settlement
/// survives more than 64 newer projections, such as those of kills a full queue refuses,
/// while the unpinned ones keep their FIFO bound. Once the settle is final and the pin is
/// released, the next projection evicts it as the oldest unpinned one.
#[test]
fn a_pinned_corpse_projection_survives_newer_projections_until_unpinned() {
    let (continuity, mut carrier) = carrier(4);
    carrier.corpse_projections.limit_to(FEW);
    let pinned = corpse_actor_at(&continuity, 0);
    carrier.retain_corpse_projection(corpse_projection_at(&continuity, 0));
    carrier.corpse_projections.add_reward(
        pinned,
        DeathRewardOccurrence {
            actor: pinned.0,
            character: [1; 16],
            occurrence: [2; 16],
        },
    );
    assert_eq!(carrier.pin_corpse_projection_inner(pinned), Ok(()));
    // Pinning again is a no-op.
    assert_eq!(carrier.pin_corpse_projection_inner(pinned), Ok(()));
    assert_eq!(carrier.corpse_projection_pins, vec![pinned]);
    let max = u32::try_from(FEW).expect("bounded");
    for local in 1..=2 * max {
        carrier.retain_corpse_projection(corpse_projection_at(&continuity, local));
    }
    assert!(carrier.retains_corpse_projection(pinned));
    assert_eq!(rewards_of(&carrier, pinned), 1);
    assert_eq!(carrier.corpse_projections.len(), FEW + 1);
    assert!(!carrier.retains_corpse_projection(corpse_actor_at(&continuity, max)));
    assert!(carrier.retains_corpse_projection(corpse_actor_at(&continuity, max + 1)));

    carrier.unpin_corpse_projection_inner(pinned);
    assert!(carrier.corpse_projection_pins.is_empty());
    carrier.retain_corpse_projection(corpse_projection_at(&continuity, 2 * max + 1));
    assert!(!carrier.retains_corpse_projection(pinned));
    assert_eq!(carrier.corpse_projections.reward_count(), 0);
    assert_eq!(carrier.corpse_projections.len(), FEW);
}

/// Codex 4248192466: at most `MAX_PINNED_CORPSE_PROJECTIONS` pins, each on a retained
/// projection of this generation, so `corpse_projections` has a bound with them too.
#[test]
fn corpse_projection_pins_are_bounded_and_name_retained_projections() {
    let (continuity, mut carrier) = carrier(4);
    carrier.corpse_projections.limit_to(FEW);
    let max = u32::try_from(MAX_PINNED_CORPSE_PROJECTIONS).expect("bounded");
    assert_eq!(
        carrier.pin_corpse_projection_inner(corpse_actor_at(&continuity, 0)),
        Err(CarrierError::CommittedLethalUnavailable),
        "no projection is retained yet"
    );
    for local in 0..max {
        carrier.retain_corpse_projection(corpse_projection_at(&continuity, local));
        assert_eq!(
            carrier.pin_corpse_projection_inner(corpse_actor_at(&continuity, local)),
            Ok(())
        );
    }
    carrier.retain_corpse_projection(corpse_projection_at(&continuity, max));
    assert_eq!(
        carrier.pin_corpse_projection_inner(corpse_actor_at(&continuity, max)),
        Err(CarrierError::CapacityExceeded)
    );
    for local in max + 1..=3 * max {
        carrier.retain_corpse_projection(corpse_projection_at(&continuity, local));
    }
    assert_eq!(
        carrier.corpse_projections.len(),
        MAX_PINNED_CORPSE_PROJECTIONS + FEW
    );
    assert!(
        (0..max)
            .all(|local| carrier.retains_corpse_projection(corpse_actor_at(&continuity, local)))
    );
}

#[test]
fn instance_corpse_binding_preserves_scope_generation_replay_and_current_owner() {
    let world = WorldId::decode(&uuid_v7(20)).expect("world");
    let scope = RuntimeScopeRefV1::instance(world, uuid_v7(21)).expect("Instance");
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        scope,
        node(22),
        7,
        3,
        11,
        "runtime-scope-assignment:11",
        4,
        ChannelContentPin::test(world),
    )
    .expect("Instance runtime");
    let projection = corpse_projection_at(&runtime.continuity, 1);
    let actor = projection.occurrence.actor;
    runtime.carrier.retain_corpse_projection(projection);
    let bind = |runtime: &mut ChannelRuntimeV1, actor, item| {
        runtime.bind_corpse_item(actor, item, "Item", "fixture:corpse", "r1")
    };
    assert_eq!(bind(&mut runtime, actor, uuid_v7(30)), Ok(()));
    assert_eq!(bind(&mut runtime, actor, uuid_v7(30)), Ok(()));
    assert_eq!(
        bind(&mut runtime, actor, uuid_v7(31)),
        Err(CarrierError::CorpseProjectionConflict)
    );
    for (other_scope, generation) in [
        (
            RuntimeScopeRefV1::channel(
                world,
                ChannelId::decode(&uuid_v7(21)).expect("same local Channel UUID"),
            ),
            3,
        ),
        (
            RuntimeScopeRefV1::instance(world, uuid_v7(23)).expect("other Instance"),
            3,
        ),
        (scope, 4),
    ] {
        let other = ExactActorRef(ActorRef::from_scoped_owner_parts(
            other_scope,
            ScopeOwnershipGeneration::new(generation).expect("generation"),
            ActorLocalId(1),
            ActorLocalGeneration(1),
        ));
        assert_eq!(
            bind(&mut runtime, other, uuid_v7(30)),
            Err(CarrierError::CommittedLethalUnavailable)
        );
    }
    let before = runtime.carrier.bound_corpses(None);
    assert_eq!(before.len(), 1);
    runtime.retire_owner_cycle();
    assert!(bind(&mut runtime, actor, uuid_v7(30)).is_err());
    assert_eq!(runtime.carrier.bound_corpses(None), before);
}

#[test]
fn ground_timer_preserves_carried_binding_for_pinned_settlement_replay() {
    for published_pickup in [true, false] {
        let mut channel = runtime(4);
        let projection = corpse_projection_at(&channel.continuity, 1);
        let actor = projection.occurrence.actor;
        channel.carrier.retain_corpse_projection(projection);
        channel
            .pin_corpse_projection(actor)
            .expect("pending settlement");
        let item = uuid_v7(1);
        channel
            .bind_corpse_item(actor, item, "Item", "fixture:corpse", "r1")
            .expect("bind committed MINT");
        assert_eq!(channel.carrier.bound_corpses(None).len(), 1);
        if published_pickup {
            channel
                .set_corpse_item_ground_position(item, None)
                .expect("publish carried custody");
        }
        channel
            .retain_live_corpse_items(&BTreeSet::new())
            .expect("Ground timer observed no corpse");
        channel
            .bind_corpse_item(actor, item, "Item", "fixture:corpse", "r1")
            .expect("replay committed MINT");
        assert!(channel.carrier.bound_corpses(None).is_empty());
    }
}

#[test]
fn corpses_near_a_place_are_the_visible_ones_there_in_their_order() {
    let mut runtime = runtime(4);
    for local in 1..=12_u32 {
        let mut projection = corpse_projection_at(&runtime.continuity, local);
        projection.position.context = runtime.pinned_position_context();
        let actor = projection.occurrence.actor;
        runtime.carrier.retain_corpse_projection(projection);
        let item = uuid_v7(u64::from(local));
        runtime
            .bind_corpse_item(actor, item, "Item", "fixture:corpse", "r1")
            .expect("bind the corpse");
        // One in four is carried and lies nowhere.
        let column = i32::try_from(local * 7 % 12).expect("small");
        let place = (local % 4 != 0).then_some(MovementLocalPosition {
            x: column,
            y: -column,
            floor: 7,
        });
        runtime
            .set_corpse_item_ground_position(item, place)
            .expect("place the corpse");
    }
    let all = runtime.visible_corpses();
    assert_eq!(all.len(), 9);
    for corpse in &all {
        assert_eq!(runtime.bound_corpse(corpse.identity).as_ref(), Some(corpse));
    }
    for projection in runtime.carrier.corpse_projections.iter() {
        let identity = projection.occurrence.actor.corpse_identity();
        assert_eq!(
            runtime.bound_corpse(identity).as_ref(),
            all.iter().find(|corpse| corpse.identity == identity)
        );
    }
    for (x, reach) in [(0, 0), (3, 2), (6, 6), (40, 5), (0, 60)] {
        let centre = MovementLocalPosition { x, y: -x, floor: 3 };
        let near = all
            .iter()
            .filter(|corpse| corpse.position.x.abs_diff(x) <= u32::from(reach))
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(runtime.visible_corpses_near(centre, reach), near);
    }
}
