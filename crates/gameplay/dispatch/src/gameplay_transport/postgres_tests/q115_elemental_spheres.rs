use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::map::{
    overlay::TilePos,
    view::{MapEntryKey, MapFacts, compose_tile, placement_key, placement_of},
};
use oteryn_gameplay_quests::quest::{
    elemental_spheres,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};

#[test]
fn q115_elemental_uncharged_machine_toggles_both_halves() -> TestResult {
    scenario(Case::Uncharged)
}

#[test]
fn q115_elemental_four_switches_spawn_once_and_eject_on_deadline() -> TestResult {
    scenario(Case::Latch)
}

#[test]
fn q115_elemental_blocked_vocation_transport_retains_gems() -> TestResult {
    scenario(Case::BlockedTransport)
}

#[derive(Clone, Copy)]
enum Case {
    Uncharged,
    BlockedTransport,
    Latch,
}

/// The nearest source column that places both spent machine halves (846, 847). The compiler
/// admits only placed appearances, so the crop has to reach it as the full world does.
const SPENT_HALVES_X: u16 = 33614;

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

fn source(callback: &Callback) -> TestResult<u64> {
    let binding = callback
        .selector
        .native
        .as_ref()
        .ok_or("native placement")?;
    placement_key(tile(binding.position), binding.ordinal).ok_or_else(|| "placement key".into())
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run_case(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Elemental Spheres PostgreSQL scenario panicked")??;
    Ok(())
}

fn run_case(case: Case) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "q115_elemental", false, false).await?;
        let result = exercise(&h, case).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let latch_case = matches!(case, Case::Latch);
    let _fresh = prepare_current_session(h).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let content = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(content.catalogue())?;
    let machine = callbacks
        .iter()
        .find(|c| c.quest == elemental_spheres::QUEST && c.key.ends_with("/entry-1"))
        .ok_or("machine")?;
    let paid = callbacks
        .iter()
        .find(|c| {
            c.selector == machine.selector && c.effects.base_vocation.as_deref() == Some("druid")
        })
        .ok_or("paid machine route")?;
    let latch = callbacks
        .iter()
        .filter(|callback| callback.quest == elemental_spheres::QUEST)
        .find_map(|c| c.effects.shared_latch.as_ref())
        .ok_or("latch")?;
    let machine_pos = machine.selector.position.ok_or("machine position")?;
    let start = tile(if latch_case {
        *latch.stations.first().ok_or("first station")?
    } else {
        Position {
            y: machine_pos.y + 1,
            ..machine_pos
        }
    });
    let (lo, hi) = if latch_case {
        (
            tile(latch.room_min),
            TilePos {
                floor: latch.exit.floor,
                ..tile(latch.room_max)
            },
        )
    } else {
        let pair = tile(
            machine
                .effects
                .paired_transform
                .ok_or("companion")?
                .position,
        );
        (
            TilePos {
                x: machine_pos.x.min(pair.x),
                y: machine_pos.y.min(pair.y),
                ..start
            },
            TilePos {
                x: machine_pos.x.max(pair.x),
                y: start.y.max(pair.y),
                ..start
            },
        )
    };
    let palette_hi = TilePos {
        x: if latch_case {
            hi.x
        } else {
            hi.x.max(SPENT_HALVES_X)
        },
        ..hi
    };
    let world =
        super::source_world_crop::compile_regions(lo, palette_hi, start, native, |diagnostic| {
            // The latch route uses its room and the exit two floors away, never the floor between.
            [lo.floor, hi.floor].contains(&diagnostic.floor)
                && (lo.x..=hi.x).contains(&diagnostic.x)
                && (lo.y..=hi.y).contains(&diagnostic.y)
        })?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
    super::maintain_ready(&h.root).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.evidence = &evidence.evidence;
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(std::sync::Arc::new(content.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    owner.admit_progression_session(&mut admitted).await;
    // After admission: the gem counter needs the progression state it initializes.
    if matches!(case, Case::BlockedTransport) {
        seed_transport(h, paid).await?;
        // The machine routes by the vocation of the live spell state.
        super::q115_rookie_mission02_fixtures::ADMIT_DURABLE_CAST_FACTS.set(true);
        deps.initialize(&owner).await;
        // Without this capability the wire reports NotPossible as Rejected.
        let offered = [OfferedCapability {
            id: CAPABILITY_WORLD_INTERACTION_V1,
            requires: &[],
        }];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[CAPABILITY_WORLD_INTERACTION_V1])
                .ok_or("world interaction capability")?;
    }
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    // The USE receipt read needs the fence that live admission stamps on the session.
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?
            .item_fence(),
    );
    // The latch ejects only participants that hold an admitted Character lease.
    deps.bind_current_lease(&owner).await?;
    println!("Q115 POSTGRES_CASE_OBSERVED");

    if !latch_case {
        let pair = machine.effects.paired_transform.ok_or("companion")?;
        let other = callbacks
            .iter()
            .find(|c| c.selector.position == Some(pair.position) && c.key.ends_with("/entry-2"))
            .ok_or("companion callback")?;
        if matches!(case, Case::BlockedTransport) {
            let storage = paid.storage.first().ok_or("gem counter")?;
            let result = pull(&owner, &mut admitted, machine, 1).await?;
            assert_eq!(result, UseDisposition::NotPossible);
            let value: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            )
            .bind(id(41).as_slice())
            .bind(&storage.track)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(value, storage.minimum);
            let map = owner.bundle_map().ok_or("map")?;
            assert_eq!(map.facts.object_revision(source(machine)?), 0);
            assert_eq!(map.facts.object_revision(source(other)?), 0);
            return Ok(());
        }
        let appearances = || -> TestResult<[u16; 2]> {
            let map = owner.bundle_map().ok_or("map")?;
            let appearance = |half: &Callback| -> TestResult<u16> {
                let key = source(half)?;
                let (at, _) = placement_of(key).ok_or("machine placement")?;
                let tile = compose_tile(&map.overlay, &map.facts, at)
                    .map_err(debug)?
                    .ok_or("machine tile")?;
                tile.entries
                    .iter()
                    .find(|entry| entry.source.key() == MapEntryKey::Base(key))
                    .map(|entry| entry.facts.appearance_id)
                    .ok_or_else(|| "machine appearance".into())
            };
            Ok([appearance(machine)?, appearance(other)?])
        };
        assert_eq!(appearances()?, [842, 843]);
        for (revision, expected) in [(0, [846, 847]), (1, [842, 843])] {
            assert_eq!(
                pull(&owner, &mut admitted, machine, revision + 1).await?,
                UseDisposition::Committed
            );
            let map = owner.bundle_map().ok_or("map")?;
            assert_eq!(map.facts.object_revision(source(machine)?), revision + 1);
            assert_eq!(map.facts.object_revision(source(other)?), revision + 1);
            assert_eq!(appearances()?, expected);
        }
        return Ok(());
    }

    let switches: Vec<_> = latch
        .switches
        .iter()
        .map(|position| {
            callbacks
                .iter()
                .find(|c| {
                    c.selector.position == Some(*position)
                        && c.effects.shared_latch.as_ref() == Some(latch)
                })
                .ok_or("latch switch")
        })
        .collect::<Result<_, _>>()?;
    for (index, (switch, station)) in switches.iter().zip(&latch.stations).enumerate() {
        let mut runtime = owner.runtime.lock().await;
        let from = runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        let to = super::quest_world_callbacks_fixtures::local(*station);
        if from != to {
            runtime
                .commit_quest_platform_ride(from, to, deps.actor, |_, _, _| true, || true)
                .map_err(debug)?;
        }
        drop(runtime);
        assert_eq!(
            pull(&owner, &mut admitted, switch, u64::try_from(index)? + 1).await?,
            UseDisposition::Committed
        );
        let map = owner.bundle_map().ok_or("map")?;
        let scene = switch.effects.scene.as_ref().ok_or("barriers")?;
        assert!(scene.open.iter().all(|e| map.facts.quest_callback_blocked(
            map.overlay.base(),
            tile(e.position),
            false
        )));
        let creatures = owner
            .runtime
            .lock()
            .await
            .current_live_creature_census()
            .map_err(debug)?;
        assert_eq!(creatures.len(), usize::from(index + 1 == switches.len()));
    }
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_millis(u64::from(
            latch.reset_after_ms,
        )))
        .ok_or("test clock")?;
    owner.drain_quest_encounter_deadlines().await;
    let runtime = owner.runtime.lock().await;
    assert!(
        runtime
            .current_live_creature_census()
            .map_err(debug)?
            .is_empty()
    );
    assert_eq!(
        runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(latch.exit)
    );
    let map = owner.bundle_map().ok_or("map")?;
    for switch in switches {
        assert_eq!(map.facts.object_revision(source(switch)?), 2);
        let scene = switch.effects.scene.as_ref().ok_or("barriers")?;
        assert!(scene.open.iter().all(|e| !map.facts.quest_callback_blocked(
            map.overlay.base(),
            tile(e.position),
            false
        )));
    }
    Ok(())
}

async fn seed_transport(h: &Harness, callback: &Callback) -> TestResult {
    let progress = callback.storage.first().ok_or("gem counter")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"
    ))
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(&progress.track)
    .bind(&callback.quest)
    .bind(progress.minimum)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,
         club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,
         shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id)
         SELECT character_id,$2,0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,character_revision,encode($3,'hex')::uuid
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
         ON CONFLICT(character_id) DO UPDATE SET vocation=EXCLUDED.vocation",
    )
    .bind(id(41).as_slice())
    .bind(callback.effects.base_vocation.as_deref().ok_or("base vocation")?)
    .bind(id(119).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn pull(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    callback: &Callback,
    command: u64,
) -> TestResult<UseDisposition> {
    // Separate pulls, not a burst inside one 200 ms world-action interval.
    *owner
        .states
        .world_gate
        .lock()
        .map_err(|_| "world action gate")? = Default::default();
    let map = owner.bundle_map().ok_or("map")?;
    let key = source(callback)?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
    .map_err(debug)?;
    let reply =
        super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 2, payload).await?;
    decode_use_result(&reply).map_err(debug)
}
