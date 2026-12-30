use super::*;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelId, NodeId, WorldId};
use crate::map::boot::{self, BundleCollisionIndexExt, tests as fixture};
use crate::map::floor::{BundleDoors, prepare_bundle_step};
use crate::movement::CardinalStep;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const fn position(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

fn id(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn fixture_callback(source: Position, appearance: u16, guarded: bool) -> Result<Callback, String> {
    let mut callback = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.is_read_only() && callback.trigger == Trigger::StepIn)
        .ok_or("read-only StepIn fixture")?;
    callback.key = "oteryn:quest-callback/step-in-movement-fixture".into();
    callback.selector.position = None;
    callback.selector.unique = None;
    callback.selector.action = None;
    callback.selector.appearance = None;
    callback.selector.native = Some(world_callbacks::NativeSelector {
        position: source,
        ordinal: 1,
        appearance,
    });
    if !guarded {
        callback.selector.position = Some(source);
        callback.storage.clear();
        callback.return_on_failure = false;
    }
    Ok(callback)
}

fn runtime_at(
    world: &boot::BundleWorld,
    world_id: WorldId,
    channel: ChannelId,
    origin: Position,
) -> Result<(ChannelRuntimeV1, ExactActorRef, GameSessionId), Box<dyn std::error::Error>> {
    let room = crate::content::qualify_native_entry_room(world_id)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (
            i32::from(origin.x),
            i32::from(origin.y),
            -i16::from(origin.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel,
        NodeId::decode(&id(3))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )?;
    let session = GameSessionId::decode(&id(4))?;
    let reservation = runtime.reserve_fresh_session(session)?;
    let actor = runtime.commit_fresh_session(reservation)?;
    runtime.initialize_first_entry_position(actor)?;
    Ok((runtime, actor, session))
}

fn exercise_native_step(
    origin: Position,
    source: Position,
    expected_native: Position,
    direction: CardinalStep,
    appearance: u16,
    guarded: bool,
) -> TestResult {
    let mut callback = fixture_callback(source, appearance, guarded)?;
    callback.selector.position = Some(source);
    callback.effects.step_in_transition = Some(if guarded {
        world_callbacks::StepInTransition::Teleport {
            destination: expected_native,
        }
    } else {
        world_callbacks::StepInTransition::FloorChange
    });
    let mut mismatch = callback.clone();
    mismatch
        .selector
        .native
        .as_mut()
        .ok_or("native selector")?
        .appearance += 1;
    exercise_step(
        origin,
        direction,
        &[
            (&[][..], expected_native),
            (std::slice::from_ref(&callback), source),
            (std::slice::from_ref(&mismatch), expected_native),
        ],
    )
}

fn exercise_step(
    origin: Position,
    direction: CardinalStep,
    cases: &[(&[Callback], Position)],
) -> TestResult {
    let (bytes, load) = fixture::teleport_bundle();
    let world_id = WorldId::decode(&id(1))?;
    let channel = ChannelId::decode(&id(2))?;
    let world = boot::boot(
        &bytes,
        &fixture::floor_pins(load),
        world_id,
        channel,
        fixture::floor_items,
    )?;
    let room = crate::content::qualify_native_entry_room(world_id)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err("bundle movement cells".into());
    };
    let map = index.map();
    let doors = BundleDoors(&map.facts);
    for &(callbacks, expected) in cases {
        let (mut runtime, actor, session) = runtime_at(&world, world_id, channel, origin)?;
        let blockers = CallbackPortals {
            inner: &doors,
            map: Some(map),
            callbacks,
            blocked_callback: None,
        };
        let before = runtime.read_actor_position(actor)?;
        let proof = prepare_bundle_step(
            &runtime, &cells, actor, session, before, direction, false, &blockers,
        )
        .map_err(|error| format!("{error:?}"))?;
        let entered = runtime.commit_source_step(proof)?;
        assert_eq!(entered.position(), local(expected));
    }
    Ok(())
}

#[test]
fn qstep_guarded_attributed_portal_keeps_source_for_step_in() -> TestResult {
    exercise_native_step(
        position(0, 0, -8),
        position(0, 1, -8),
        position(5, 1, -8),
        CardinalStep::South,
        37001,
        true,
    )
}

/// The Brainstealer gate and the position-only gates carry no `step_in_transition`:
/// the authored teleport on their tile must still wait for the guard.
#[test]
fn qstep_guard_on_an_authored_teleport_keeps_source_for_step_in() -> TestResult {
    let source = position(0, 1, -8);
    let destination = position(5, 1, -8);
    let mut native_gate = fixture_callback(source, 37001, true)?;
    native_gate.selector.position = Some(source);
    native_gate.selector.appearance = Some(37001);
    native_gate.teleport = Some(destination);
    native_gate.failure_teleport = None;
    native_gate.selector.ordinal = None;
    native_gate.world_requirements.clear();
    native_gate.effects = Default::default();
    let mut position_gate = native_gate.clone();
    position_gate.selector.native = None;
    position_gate.selector.appearance = None;
    let mut open_portal = position_gate.clone();
    open_portal.storage.clear();
    open_portal.return_on_failure = false;
    let mut elsewhere = position_gate.clone();
    elsewhere.selector.position = Some(destination);
    for (callback, expected) in [
        (&native_gate, source),
        (&position_gate, source),
        (&open_portal, destination),
        (&elsewhere, destination),
    ] {
        exercise_step(
            position(0, 0, -8),
            CardinalStep::South,
            &[(std::slice::from_ref(callback), expected)],
        )?;
    }
    Ok(())
}

/// Every embedded player gate whose tile also carries a map teleport. Each moves the
/// admitted player itself, so the step must stop on its tile for the guard to decide.
#[cfg(not(oteryn_pg_shard_secondary))]
const GUARDED_TELEPORT_GATES: &[(&str, Position)] = &[
    (
        "oteryn:quest-callback/ancient-tombs-mahrdis-room",
        position(33183, 32757, -15),
    ),
    (
        "oteryn:quest-callback/authored-ferumbras-exit/mazoran",
        position(33585, 32699, -14),
    ),
    (
        "oteryn:quest-callback/authored-ferumbras-exit/zamulosh",
        position(33644, 32764, -11),
    ),
    (
        "oteryn:quest-callback/authored-make-believe/recifar-excavation-gate",
        position(34138, 32634, -7),
    ),
    (
        "oteryn:quest-callback/authored-make-believe/recifar-portal",
        position(34107, 32621, -7),
    ),
    (
        "oteryn:quest-callback/authored-make-believe/step-into-light-exit",
        position(33998, 32633, -8),
    ),
    (
        "oteryn:quest-callback/authored-make-believe/step-into-light-portal",
        position(33998, 32620, -8),
    ),
    (
        "oteryn:quest-callback/authored-shards/rakesh-lair",
        position(33039, 32964, -8),
    ),
    (
        "oteryn:quest-callback/authored-shards/rakesh-retreat",
        position(33043, 32986, -8),
    ),
    (
        "oteryn:quest-callback/authored-within-the-tides/reef-dive",
        position(33743, 32778, -7),
    ),
    (
        "oteryn:quest-callback/dream-courts/dream-scar-portal",
        position(32208, 32033, -13),
    ),
    (
        "oteryn:quest-callback/dream-courts/nexus-rubble",
        position(33619, 32526, -15),
    ),
    (
        "oteryn:quest-callback/dream-courts/nightmare-portal",
        position(32211, 32081, -15),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-05",
        position(32014, 31946, -13),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-06",
        position(33695, 32191, -5),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-07",
        position(32066, 31949, -13),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-08",
        position(33688, 32111, -5),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-09",
        position(32016, 32037, -13),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-10",
        position(32055, 32001, -13),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-11",
        position(32041, 32022, -14),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-12",
        position(32042, 31922, -15),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-13",
        position(32043, 31954, -15),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-18",
        position(32208, 32091, -13),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-19",
        position(32203, 32078, -14),
    ),
    (
        "oteryn:quest-callback/dream-courts/portal-20",
        position(32217, 32071, -14),
    ),
    (
        "oteryn:quest-callback/hero-shared-maxxen-exit",
        position(33718, 32047, -15),
    ),
    (
        "oteryn:quest-callback/hidden-threats/cave-spider-1",
        position(33040, 32081, -12),
    ),
    (
        "oteryn:quest-callback/new-frontier-snake-head-33004",
        position(33004, 31540, 0),
    ),
    (
        "oteryn:quest-callback/new-frontier-snake-head-33005",
        position(33005, 31540, 0),
    ),
    (
        "oteryn:quest-callback/nomads-land-cave-passage",
        position(33205, 32531, -7),
    ),
    (
        "oteryn:quest-callback/q115-feaster-pale-gate",
        position(33570, 31444, -10),
    ),
    (
        "oteryn:quest-callback/grave-danger-zelos-lever-access",
        position(32174, 31916, -8),
    ),
    (
        "oteryn:quest-callback/secret-library-main-descent",
        position(32672, 32736, -11),
    ),
    (
        "oteryn:quest-callback/secret-library/asura-gallery-return",
        position(32886, 32772, -9),
    ),
    (
        "oteryn:quest-callback/secret-library/asura-lily",
        position(32818, 32780, -11),
    ),
    (
        "oteryn:quest-callback/secret-library/museum-entry",
        position(33246, 32107, -8),
    ),
    (
        "oteryn:quest-callback/secret-library/museum-return",
        position(33246, 32098, -8),
    ),
    (
        "oteryn:quest-callback/too-hot/brainstealer-access",
        position(32054, 31461, -15),
    ),
];

/// A guarded step that moves nobody: holding its tile would strand the player there.
#[cfg(not(oteryn_pg_shard_secondary))]
const TRACK_ONLY_STEP: (&str, Position) = (
    "oteryn:quest-callback/spike/transform-32242-32611-11",
    position(32242, 32611, -11),
);

#[cfg(not(oteryn_pg_shard_secondary))]
#[test]
fn qstep_every_embedded_guard_owns_its_authored_teleport()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(check_embedded_guards)?
        .join()
        .map_err(|_| "embedded guard test thread panicked")?
}

#[cfg(not(oteryn_pg_shard_secondary))]
fn check_embedded_guards() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let world = crate::gameplay_transport::crystal_map_traversal_tests::world_of(
        GUARDED_TELEPORT_GATES
            .iter()
            .chain([&TRACK_ONLY_STEP])
            .map(|(_, at)| (at.x / 256, at.y / 256))
            .collect(),
    )?;
    let world_id = WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?;
    let room = crate::content::qualify_native_entry_room(world_id)
        .map_err(|error| format!("{error:?}"))?;
    let cells = world
        .movement_cells(room.movement_cells())
        .map_err(|error| format!("{error:?}"))?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err("bundle movement cells".into());
    };
    let map = index.map();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = world_callbacks::load_for(lowered.catalogue())?;
    let doors = BundleDoors(&map.facts);
    let portals = CallbackPortals {
        inner: &doors,
        map: Some(map),
        callbacks: &callbacks,
        blocked_callback: None,
    };
    let owned = |source: Position| {
        let at = local(source);
        crate::map::floor::CellBlocker::owns_native_transition(
            &portals,
            crate::content::LogicalCell {
                x: at.x,
                y: at.y,
                z: at.floor.into(),
            },
        )
    };
    let mut failures = Vec::new();
    for &(key, source) in GUARDED_TELEPORT_GATES {
        if map.floors.teleport(tile(source)).is_none() {
            failures.push(format!("{key}: no authored teleport on its tile"));
        }
        if portals
            .unique_step(tile(source))
            .is_none_or(|(callback, ..)| callback.key != key)
        {
            failures.push(format!("{key}: its tile does not select it"));
        }
        if !owned(source) {
            failures.push(format!("{key}: the map teleport carries players past it"));
        }
    }
    // A gate added on these maps later must not slip past the rule either.
    for callback in callbacks.iter().filter(|callback| {
        callback.trigger == Trigger::StepIn
            && callback.actor_kind == world_callbacks::ActorKind::Player
            && callback.return_on_failure
            && (callback.has_state()
                || !callback.world_requirements.is_empty()
                || callback.step_any().is_some())
            && (callback.teleport.is_some()
                || callback
                    .effects
                    .encounter
                    .as_ref()
                    .is_some_and(|encounter| !encounter.players.is_empty()))
    }) {
        let native = callback
            .selector
            .native
            .as_ref()
            .map(|source| source.position);
        if let Some(source) = callback.selector.position.or(native)
            && map.floors.teleport(tile(source)).is_some()
            && !GUARDED_TELEPORT_GATES
                .iter()
                .any(|&(key, at)| key == callback.key && at == source)
        {
            failures.push(format!("{}: missing from the gate table", callback.key));
        }
    }
    let (key, source) = TRACK_ONLY_STEP;
    if !callbacks.iter().any(|callback| callback.key == key)
        || map.floors.teleport(tile(source)).is_none()
        || owned(source)
    {
        failures.push(format!("{key}: must leave the player to the map teleport"));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
fn qstep_unguarded_positional_ramp_keeps_source_for_step_in() -> TestResult {
    exercise_native_step(
        position(0, 0, -8),
        position(1, 0, -8),
        position(2, 0, -7),
        CardinalStep::East,
        1950,
        false,
    )
}

#[test]
fn qstep_read_only_refusal_relocates_to_occupied_landing() -> TestResult {
    let (bytes, load) = fixture::floor_bundle();
    let world_id = WorldId::decode(&id(1))?;
    let channel = ChannelId::decode(&id(2))?;
    let world = boot::boot(
        &bytes,
        &fixture::floor_pins(load),
        world_id,
        channel,
        fixture::floor_items,
    )?;
    let room = crate::content::qualify_native_entry_room(world_id)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let origin = position(2, 0, -8);
    let barrier = position(3, 0, -8);
    let landing = position(5, 0, -8);
    let (mut runtime, actor, session) = runtime_at(&world, world_id, channel, origin)?;
    let other_session = GameSessionId::decode(&id(5))?;
    let reservation = runtime.reserve_fresh_session(other_session)?;
    let other = runtime.commit_fresh_session(reservation)?;
    runtime.initialize_pinned_test_position(other, local(landing))?;
    let doors = BundleDoors(world.facts());
    let before = runtime.read_actor_position(actor)?;
    let proof = prepare_bundle_step(
        &runtime,
        &cells,
        actor,
        session,
        before,
        CardinalStep::East,
        false,
        &doors,
    )
    .map_err(|error| format!("{error:?}"))?;
    let entered = runtime.commit_source_step(proof)?;
    assert_eq!(entered.position(), local(barrier));
    let mut callback = fixture_callback(barrier, 100, true)?;
    callback.selector.native = None;
    callback.selector.position = Some(barrier);
    callback.teleport = None;
    callback.failure_teleport = Some(landing);
    callback.effects.force_failure_teleport = true;
    let refused = commit_quest_step_refusal(
        &mut runtime,
        &cells,
        actor,
        session,
        &callback,
        entered,
        before,
        false,
        &doors,
        false,
    )
    .ok_or("forced refusal")?;
    assert_eq!(refused.position(), local(landing));
    assert_eq!(
        runtime.read_actor_position(actor)?.position(),
        local(landing)
    );
    assert_eq!(
        runtime.read_actor_position(other)?.position(),
        local(landing)
    );
    Ok(())
}

#[test]
fn qstep_published_callbacks_resolve_with_the_quest_catalogue() -> TestResult {
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("step-in-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    let lookup = |suffix: &str| {
        callbacks
            .iter()
            .find(|callback| callback.key.ends_with(suffix))
            .ok_or_else(|| format!("missing StepIn callback {suffix}"))
    };
    let ramp = lookup("marapur-north-temple-ramp")?;
    assert_eq!(
        ramp.effects.step_in_transition,
        Some(world_callbacks::StepInTransition::FloorChange)
    );
    assert!(!ramp.has_state());

    let held = held_counterspell_step_ins()?;
    for row in ["32575", "32576", "32577"] {
        let suffix = format!("shattered-isles-energy-barrier-{row}");
        assert!(lookup(&suffix).is_err(), "held barrier {row} is published");
        let barrier = held
            .iter()
            .find(|callback| callback.key.ends_with(&suffix))
            .ok_or("held Counterspell barrier")?;
        assert!(barrier.is_read_only() && barrier.effects.force_failure_teleport);
        let guard = barrier.storage.first().ok_or("Counterspell gate")?;
        let track = catalogue.track(&guard.track).ok_or("Counterspell track")?;
        assert_eq!(track.quest, barrier.quest);
    }
    Ok(())
}

#[test]
fn qstep_pythius_fight_refusal_returns_to_occupied_origin() -> TestResult {
    let loaded =
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("pythius-refusal-test")
            .map_err(|error| format!("{error:?}"))?;
    let fight = world_callbacks::load_for(loaded.catalogue())?
        .into_iter()
        .find(|callback| callback.key == super::pythius_portal::FIGHT)
        .ok_or("published Pythius fight callback")?;
    assert!(
        fight.return_on_failure
            && fight.failure_teleport.is_none()
            && !fight.effects.force_failure_teleport
    );
    // Control: any other origin return keeps its exclusive landing.
    let mut control = fight.clone();
    control.key = "oteryn:quest-callback/step-in-occupied-origin-control".into();
    let (bytes, load) = fixture::floor_bundle();
    let world_id = WorldId::decode(&id(1))?;
    let channel = ChannelId::decode(&id(2))?;
    let world = boot::boot(
        &bytes,
        &fixture::floor_pins(load),
        world_id,
        channel,
        fixture::floor_items,
    )?;
    let room = crate::content::qualify_native_entry_room(world_id)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let doors = BundleDoors(world.facts());
    let origin = position(2, 0, -8);
    let portal = position(3, 0, -8);
    for (callback, returns) in [(&fight, true), (&control, false)] {
        let (mut runtime, actor, session) = runtime_at(&world, world_id, channel, origin)?;
        let before = runtime.read_actor_position(actor)?;
        let proof = prepare_bundle_step(
            &runtime,
            &cells,
            actor,
            session,
            before,
            CardinalStep::East,
            false,
            &doors,
        )
        .map_err(|error| format!("{error:?}"))?;
        let entered = runtime.commit_source_step(proof)?;
        assert_eq!(entered.position(), local(portal));
        // Another player takes the vacated origin before the refusal commits.
        let other_session = GameSessionId::decode(&id(5))?;
        let reservation = runtime.reserve_fresh_session(other_session)?;
        let other = runtime.commit_fresh_session(reservation)?;
        runtime.initialize_pinned_test_position(other, local(origin))?;
        let refused = commit_quest_step_refusal(
            &mut runtime,
            &cells,
            actor,
            session,
            callback,
            entered,
            before,
            false,
            &doors,
            false,
        );
        assert_eq!(
            refused.map(|snapshot| snapshot.position()),
            returns.then(|| local(origin)),
            "{}",
            callback.key
        );
        let expected = if returns { origin } else { portal };
        assert_eq!(
            runtime.read_actor_position(actor)?.position(),
            local(expected)
        );
        assert_eq!(
            runtime.read_actor_position(other)?.position(),
            local(origin)
        );
    }
    Ok(())
}
