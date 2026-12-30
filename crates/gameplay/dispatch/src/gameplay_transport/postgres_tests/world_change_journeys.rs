//! Real journal callbacks on small maps of their authored cells. Travel between
//! disconnected regions is arranged beside the next trigger, never on it.
#[path = "world_change_journeys/guide.rs"]
mod guide;
use super::creature_death_fixtures::death;
use super::engworldchg_journals_fixtures::{kill_actor, step, use_marker, value};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{local, world_cells};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::world_event::changes;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::map::view::MapFacts;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_gameplay_world_change::counter::{CounterKind, ordered_use::mummy};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::West;

#[test]
fn down_the_drain_clearance_and_egress() -> TestResult {
    journey("down_the_drain", "entry", "egress")
}
#[test]
fn jungle_camp_two_hunts() -> TestResult {
    journey("jungle_camp", "hunter-camp", "dworc-camp")
}
#[test]
fn lumberjack_report_to_eloise() -> TestResult {
    journey("lumberjack", "clearing", "clearing")
}
#[test]
fn poacher_caves_game_after_save() -> TestResult {
    journey("poacher_caves", "survey", "observe-game")
}
#[test]
fn mages_tower_conversion_and_escape() -> TestResult {
    journey("mages_tower", "mages-tower-entry", "mages-tower-exit")
}
#[test]
fn mummys_curse_jars_boss_and_walls() -> TestResult {
    journey(mummy::KEY, "", "")
}

fn journey(name: &'static str, first: &'static str, last: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        let result = play(&h, name, first, last).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .position
        .ok_or_else(|| "callback position".into())
}
fn east(p: Position) -> Position {
    Position { x: p.x + 1, ..p }
}
fn landing(c: &Callback) -> TestResult<Position> {
    c.teleport.ok_or_else(|| "landing".into())
}

async fn play(h: &Harness, name: &str, first: &str, last: &str) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let callbacks = world_callbacks::load()?;
    let find = |suffix: &str| {
        let key = if name == "mages_tower" {
            format!("oteryn:quest-callback/{suffix}")
        } else {
            format!("oteryn:quest-callback/worldchg-m31/{name}/{suffix}")
        };
        callbacks.iter().find(|c| c.key == key).ok_or(key)
    };
    let (world, start) = if name == mummy::KEY {
        tomb(native)?
    } else if name == "mages_tower" {
        let entry = find(first)?;
        (
            super::tower_access::world(native, entry, find(last)?)?,
            landing(find(last)?)?,
        )
    } else {
        let (a, b) = (find(first)?, find(last)?);
        let start = east(at(a)?);
        let ordinal = 1;
        let (p, q) = (at(a)?, at(b)?);
        let mut extra = vec![east(q), east(east(q))];
        extra.extend(b.teleport);
        let objects = if p == q {
            vec![]
        } else {
            vec![(q, b.selector.appearance.ok_or("second appearance")?)]
        };
        (
            world_cells(
                a,
                p,
                a.selector.appearance.ok_or("appearance")?,
                ordinal,
                &objects,
                &[],
                None,
                &extra,
            )?,
            start,
        )
    };
    let origin = local(start);
    // Lumberjack's clearing and Chip require the at-reset roll (runtime.json:77-78,
    // durability/quest_state/writer.rs:1651-1655). Use the published January 1 calendar.
    let catalogue = oteryn_gameplay_world_change::rules::Catalogue::embedded().map_err(debug)?;
    let lumberjack = catalogue
        .definitions()
        .iter()
        .find(|d| d.key == "lumberjack")
        .ok_or("lumberjack")?;
    let epoch = (1..1000)
        .find(|epoch| {
            if name == "lumberjack" {
                return lumberjack.selected(
                    wid.as_bytes(),
                    *epoch,
                    1,
                    1,
                    &oteryn_gameplay_world_change::daily::roll_calendar(
                        wid.as_bytes(),
                        *epoch,
                        1,
                        1,
                    ),
                );
            }
            name != "down_the_drain"
                || oteryn_gameplay_world_change::recipes::Selected::roll(wid.as_bytes(), *epoch)
                    .is_ok_and(|d| d.active().any(|(definition, _)| definition.key == name))
        })
        .ok_or("active day")?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    // Premium admission follows engworldchg_journals.rs:192-213 for the camp gate.
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);

    owner.reset_epoch = epoch;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    super::world_journey_day::publish(h, wid, epoch).await?;
    if name == "lumberjack" {
        assert!(h.root.world_change_active(wid, name).await?);
    }
    let day = h.root.world_changes(wid, epoch).await?.ok_or("day")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    owner
        .runtime
        .lock()
        .await
        .install_world_change_cycles(
            epoch,
            day.counter_cycles()
                .map(|(key, generation)| (key.to_owned(), generation))
                .collect(),
        )
        .map_err(debug)?;
    if name == mummy::KEY {
        return jars(h, &mut owner, &mut admitted).await;
    }
    let (a, b) = (find(first)?, find(last)?);
    let phase = format!("oteryn:quest-progress/world-change-journal/{name}/phase");
    match name {
        "down_the_drain" => drain(h, &mut owner, &mut admitted, a, b).await?,
        "mages_tower" => return tower(h, &mut owner, &mut admitted, a, b).await,
        "lumberjack" => logging(h, &mut owner, &mut admitted, a, &phase).await?,
        "jungle_camp" => camps(h, &owner, &mut admitted, a, b, &phase).await?,
        "poacher_caves" => caves(h, &mut owner, &mut admitted, a, b, &phase).await?,
        _ => return Err("unknown journey".into()),
    }
    completed(h, a, true).await
}
async fn seat(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    spot: Position,
) -> TestResult {
    o.runtime
        .lock()
        .await
        .place_admitted_respawn(
            p.runtime_actor.ok_or("actor")?,
            p.game_session_id,
            Some(local(spot)),
            |_| true,
        )
        .map_err(debug)?;
    Ok(())
}
fn negotiate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    capability: u32,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.push(capability);
    if capability == oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1 {
        // support for item views and world use as in coin_exchange.rs:739-748.
        capabilities.extend([4, 6, 11, 18]);
    }
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(capability)
    );
    Ok(())
}
async fn position(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    expected: Position,
) -> TestResult {
    assert_eq!(
        o.runtime
            .lock()
            .await
            .read_actor_position(p.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    Ok(())
}
async fn visit(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    c: &Callback,
) -> TestResult {
    if c.quest == "oteryn:quest.the_mages_tower_world_change" {
        let at = at(c)?;
        seat(o, p, Position { y: at.y + 1, ..at }).await?;
        return step(
            o,
            p,
            p.continuity.next_command_id,
            oteryn_protocol_oteryn::world_spatial::StepDirection::North,
        )
        .await;
    }
    seat(o, p, east(at(c)?)).await?;
    step(o, p, p.continuity.next_command_id, West).await
}
async fn completed(h: &Harness, a: &Callback, done: bool) -> TestResult {
    let state: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_states
                 WHERE quest_key=$1 AND completed_character_revision IS NOT NULL),
                (SELECT count(*) FROM game_character_quest_receipts
                 WHERE quest_key=$1 AND completes)",
    )
    .bind(&a.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, (i64::from(done), i64::from(done)), "{}", a.quest);
    Ok(())
}
async fn earned(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}

// content/quests/world-change-journals.json:4-27, 99-190.
async fn drain(
    h: &Harness,
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    a: &Callback,
    b: &Callback,
) -> TestResult {
    let reward = "oteryn:achievement/down_the_drain";
    let track = "oteryn:quest-progress/world-change-journal/down_the_drain/kills";
    let creature = "oteryn:creature.water_elemental";
    assert!(
        h.root
            .world_change_active(p.world_id, "down_the_drain")
            .await?
    );
    seat(o, p, east(at(b)?)).await?;
    assert_eq!(use_marker(o, p, b, 1).await?, UseDisposition::Rejected);
    seat(o, p, east(at(a)?)).await?;
    advance(o)?;
    assert_eq!(use_marker(o, p, a, 2).await?, UseDisposition::Committed);
    position(o, p, landing(a)?).await?;
    // Native reset credit authenticates the home as well as the corpse
    // (quest_state/native_kills.rs:500-516, layers.json:4).
    let gate = oteryn_gameplay_world_change::bindings::layer_spawn_gates()
        .map_err(debug)?
        .iter()
        .find(|gate| gate.layer == "down_the_drain/drained" && gate.creature == creature)
        .ok_or("drain spawn")?;
    let home = *gate.homes.first().ok_or("water elemental")?;
    cohort(o, "down_the_drain", o.reset_epoch, vec![(home, creature)]).await?;

    for n in 1..=51 {
        let (point, _, actor) = o.runtime.lock().await.spawn_point_creatures()[0];
        kill_actor(o, p, actor.ok_or("spawn")?, 100 + n).await?;
        if n == 50 {
            completed(h, a, true).await?;
            assert_eq!(earned(h, reward).await?, 1);
        }
        if n == 51 {
            break;
        }
        // Advance the spawn owner to its own deadline (spider_nest_fixtures.rs:139-149).
        {
            use crate::gameplay_transport::drive_owner_spawns;
            let mut rt = o.runtime.lock().await;
            let clock = o.owner_now().get() + n * (60_000 * 1000 + 5_000_000);
            drive_owner_spawns(&mut rt, clock);
            let due = rt.pending_respawn(point).ok_or("respawn")?.due_micros;
            drive_owner_spawns(&mut rt, due);
            drive_owner_spawns(&mut rt, due + 4_200_000);
        }
        assert_eq!(value(h, track).await?, i64::try_from(n)?);
        if n == 49 {
            completed(h, a, false).await?;
            assert_eq!(earned(h, reward).await?, 0);
        }
    }
    completed(h, a, true).await?;

    assert_eq!(value(h, track).await?, 50);
    assert_eq!(earned(h, reward).await?, 1);
    advance(o)?;
    assert_eq!(use_marker(o, p, b, 3).await?, UseDisposition::Committed);
    position(o, p, landing(b)?).await
}
fn advance(o: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    o.clock_origin = o
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    Ok(())
}

// content/quests/world-change-journals.json:2051-2132, 2222-2317.
async fn camps(
    h: &Harness,
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    a: &Callback,
    b: &Callback,
    phase: &str,
) -> TestResult {
    let hunters = "oteryn:quest-progress/world-change-journal/jungle_camp/hunters";
    let dworcs = "oteryn:quest-progress/world-change-journal/jungle_camp/dworcs";
    visit(o, p, b).await?;
    assert_eq!(value(h, phase).await?, 0);
    visit(o, p, a).await?;
    assert_eq!(value(h, phase).await?, 1);
    for n in 1..=5 {
        death(
            o,
            p,
            if n % 2 == 1 {
                "oteryn:creature.hunter"
            } else {
                "oteryn:creature.poacher"
            },
            100 + n,
        )
        .await?;
        assert_eq!(value(h, hunters).await?, i64::try_from(n)?);
    }
    visit(o, p, b).await?;
    assert_eq!(value(h, phase).await?, 3);
    for n in 1..=5 {
        death(o, p, "oteryn:creature.dworc_fleshhunter", 106 + n).await?;
        assert_eq!(value(h, dworcs).await?, i64::try_from(n)?);
        completed(h, a, n == 5).await?;
    }
    death(o, p, "oteryn:creature.dworc_fleshhunter", 112).await?;
    assert_eq!(value(h, dworcs).await?, 5);
    Ok(())
}

// content/quests/world-change-journals.json:2473-2536,2573-2610.
async fn logging(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    a: &Callback,
    phase: &str,
) -> TestResult {
    use super::w11_journey_session::converse;

    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    negotiate(
        owner,
        admitted,
        oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
    )?;
    let spot = at(a)?;
    let [chip, queen] = {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
        use crate::gameplay_transport::npc_talk::NpcTalkBook;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let keys = ["oteryn:npc.chip", "oteryn:npc.queen_eloise"];
        owner.states.chat.install_npc_talk(std::sync::Arc::new(
            NpcTalkBook::from_model_with_native_quests(&model, &keys),
        ));
        owner.states.chat.admit(
            admitted.game_session_id,
            "Carlin visitor",
            owner.owner_now(),
        );
        owner.states.chat.set_npc_service(admitted.game_session_id);
        let mut runtime = owner.runtime.lock().await;
        let mut npcs = keys
            .into_iter()
            .zip([
                (spot.x, spot.y + 1, spot.floor),
                (spot.x, spot.y - 1, spot.floor),
            ])
            .map(|(key, (x, y, floor))| NpcPlacements {
                key: key.into(),
                placements: vec![NpcPlacement {
                    x,
                    y,
                    floor,
                    direction: MovementFacing::North,
                }],
            })
            .collect::<Vec<_>>();
        npcs.sort_by(|a, b| a.key.cmp(&b.key));
        runtime
            .place_npcs(&NpcPlacementTable { npcs }, |_| true, true)
            .map_err(debug)?;
        let refs = keys
            .into_iter()
            .map(|key| {
                runtime
                    .visible_entities()
                    .npcs
                    .into_iter()
                    .find_map(|npc| {
                        (runtime.npc_key(npc.actor) == Some(key)).then_some(EntityRef {
                            identity: npc.actor.placement_identity(),
                            generation: npc.generation,
                        })
                    })
                    .ok_or_else(|| "source NPC".into())
            })
            .collect::<TestResult<Vec<_>>>()?;
        <[EntityRef; 2]>::try_from(refs).map_err(|_| "NPCs")?
    };
    step(owner, admitted, 1, West).await?;
    assert_eq!(value(h, phase).await?, 1);
    report(owner, admitted, queen, 10, false).await?;
    assert_eq!(value(h, phase).await?, 1);
    completed(h, a, false).await?;
    converse(owner, *admitted, chip, 20, &["hi", "work", "bye"]).await?;
    assert_eq!(value(h, phase).await?, 2);
    let reward = "oteryn:achievement/whistle_blower";
    assert_eq!(earned(h, reward).await?, 0);
    for command in [30, 40] {
        report(owner, admitted, queen, command, command == 30).await?;
        assert_eq!(value(h, phase).await?, 4);
        assert_eq!(earned(h, reward).await?, 1);
        completed(h, a, true).await?;
    }
    Ok(())
}
// The NPC service refuses this keyword before Chip and after the single report.
// As in support/rotten_blood_progression_fixtures.rs:78-111, retain the command result.
async fn report(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    queen: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    command: u64,
    eligible: bool,
) -> TestResult {
    use super::w11_journey_session::converse;
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
    converse(o, *p, queen, command, &["hi"]).await?;
    advance(o)?;
    let fence = super::rotten_blood_progression_fixtures::current(o, p.game_session_id).await?;
    let result = o
        .npc_talk(
            p.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: p.game_session_id,
                command_id: command + 1,
                item_fence: Some(fence.item_fence()),
            },
            NpcTalkIntent {
                npc_actor: queen,
                text: "lumberjack".into(),
            },
        )
        .await;
    assert!(!result.unknown);
    assert_eq!(
        result.disposition,
        if eligible {
            NpcIntentDisposition::Ok
        } else {
            NpcIntentDisposition::Rejected
        },
        "report {command}"
    );
    converse(o, *p, queen, command + 2, &["bye"]).await
}
async fn counter(
    h: &Harness,
    kind: CounterKind,
) -> TestResult<oteryn_gameplay_world_change::counter::CounterState> {
    let sqlx::types::Json(state) =
        sqlx::query_scalar("SELECT state FROM game_world_change_counters WHERE change_key=$1")
            .bind(kind.key())
            .fetch_one(&h.pool)
            .await?;
    Ok(state)
}

// Source ownership as in support/spider_nest_fixtures.rs:58-76. Only Drain advances the respawn clock.
async fn cohort(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
    generation: u64,
    homes: Vec<(mummy::Cell, &str)>,
) -> TestResult<Vec<crate::foundation::ExactActorRef>> {
    use oteryn_gameplay_entities::carrier::ActivationSpawnPoint;
    let mut rt = o.runtime.lock().await;
    let mut points = Vec::new();
    for (home, creature) in homes {
        let policy = rt.companion_policy(creature).map_err(debug)?;
        points.push((
            vec![ActivationSpawnPoint::from((
                home,
                60_000,
                creature.to_owned(),
                u64::try_from(policy.maximum_health)?,
                false,
            ))],
            5_000,
        ));
    }
    rt.begin_activation_spawn_sources(points).map_err(debug)?;
    rt.realize_activation_spawn_window(0).map_err(debug)?;
    let mut actors = vec![];
    for (point, _, actor) in rt.spawn_point_creatures() {
        rt.bind_world_spawn_source(point.source, key, generation)
            .map_err(debug)?;
        actors.push(actor.ok_or("live world creature")?);
    }
    Ok(actors)
}

// content/quests/world-change-journals.json:2800-2824,2886-2980.
// content/encounters/world-changes/credited-kills.json:7-12,979ff.
async fn caves(
    h: &Harness,
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    a: &Callback,
    b: &Callback,
    phase: &str,
) -> TestResult {
    let kind = CounterKind::PoacherCaves;
    let track = "oteryn:quest-progress/world-change-journal/poacher_caves/kills";
    visit(o, p, a).await?;
    assert_eq!(value(h, phase).await?, 1);
    death(o, p, "oteryn:creature.poacher", 2).await?;
    assert_eq!(value(h, track).await?, 0, "unbound poacher");
    let binding = changes::counters::bindings()?
        .definitions
        .iter()
        .find(|d| d.kind == kind)
        .ok_or("caves")?;
    let mut homes = vec![];
    for s in binding.sources.iter().take(10) {
        let [x, _, y, _, z, _] = s.area;
        homes.push(((x, y, i16::try_from(z)?), s.creature.as_str()));
    }
    let state = counter(h, kind).await?;
    assert_eq!(state.stage, 1);
    let actors = cohort(o, kind.key(), state.credit_generation, homes).await?;
    assert_eq!(actors.len(), 10);
    for (n, actor) in (1..).zip(actors) {
        kill_actor(o, p, actor, 100 + n).await?;
        assert_eq!(value(h, track).await?, i64::try_from(n)?);
    }
    assert_eq!(counter(h, kind).await?.counts[0], 10);
    visit(o, p, b).await?;
    completed(h, a, false).await?;
    o.reset_epoch += 1;
    super::world_journey_day::publish(h, p.world_id, o.reset_epoch).await?;
    assert_eq!(counter(h, kind).await?.stage, 2);
    visit(o, p, b).await?;
    position(o, p, landing(b)?).await?;
    completed(h, a, true).await?;
    visit(o, p, b).await?;
    position(o, p, at(b)?).await?;
    assert_eq!(value(h, phase).await?, 2);
    Ok(())
}

/// Moves the world and the personal counter of the tower from `from` to `to`.
async fn tower_checkpoint(h: &Harness, kind: CounterKind, from: u64, to: u64) -> TestResult {
    let (from, to) = (i64::try_from(from)?, i64::try_from(to)?);
    let world = sqlx::query(
        "UPDATE game_world_change_counters SET state=jsonb_set(state,'{counts,0}',to_jsonb($2::bigint))
         WHERE change_key=$1 AND (state->'counts'->>0)::bigint=$3",
    )
    .bind(kind.key())
    .bind(to)
    .bind(from)
    .execute(&h.pool)
    .await?;
    let personal = sqlx::query(
        "UPDATE game_world_change_personal_counters SET counter=$2 WHERE change_key=$1 AND counter=$3",
    )
    .bind(kind.key())
    .bind(to)
    .bind(from)
    .execute(&h.pool)
    .await?;
    assert_eq!((world.rows_affected(), personal.rows_affected()), (1, 1));
    Ok(())
}

// content/encounters/world-changes/credited-kills.json:855-893 and
// counter-goals.json:2-22. counter.rs:386-401,1044-1047 credits Mageslayer
// only before conversion. The callbacks (world-callbacks.json:12471-12533)
// lead down to the Yielothax and back up to the mage's floor.
async fn tower(
    h: &Harness,
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    a: &Callback,
    b: &Callback,
) -> TestResult {
    use oteryn_gameplay_world_change::counter::{
        MAGES_TOWER_WORLD_KILLS, MAGESLAYER, MAGESLAYER_GOAL,
    };
    let kind = CounterKind::MagesTower;
    let energized = "oteryn:creature.energized_raging_mage";
    let raging = "oteryn:creature.raging_mage";
    visit(o, p, a).await?;
    position(o, p, landing(b)?).await?;
    super::tower_access::earn(h, o, p).await?;
    // Both directions are available before conversion. The exit remains
    // ungated afterwards (world_callbacks_tests.rs:1974-2031).
    visit(o, p, a).await?;
    position(o, p, landing(a)?).await?;
    visit(o, p, b).await?;
    position(o, p, landing(b)?).await?;
    death(o, p, raging, 10).await?;
    assert_eq!(counter(h, kind).await?.stage, 1);
    for n in 1..=MAGESLAYER_GOAL {
        death(o, p, energized, 10 + u64::from(n)).await?;
        assert_eq!(
            earned(h, MAGESLAYER).await?,
            i64::from(n == MAGESLAYER_GOAL)
        );
    }
    visit(o, p, a).await?;
    position(o, p, landing(a)?).await?;
    // Real deaths open and close the 2,000. The middle is a stored checkpoint, as both
    // counters would hold it, because 2,000 deaths alone run for over ten minutes.
    const OPENING: u64 = 5;
    const CLOSING: u64 = MAGES_TOWER_WORLD_KILLS - 10;
    for n in (1..=OPENING).chain(CLOSING + 1..=MAGES_TOWER_WORLD_KILLS) {
        if n == CLOSING + 1 {
            let before = counter(h, kind).await?;
            assert_eq!((before.stage, before.counts[0]), (1, OPENING));
            tower_checkpoint(h, kind, OPENING, CLOSING).await?;
        }
        // Spread deaths across the credited floor, avoiding one pile of corpses.
        let mut at = local(landing(a)?);
        at.x += i32::try_from(n % 32)?;
        at.y += i32::try_from((n / 32) % 32)?;
        let target = super::creature_death_fixtures::queue_death_at(
            o,
            p,
            "oteryn:creature.yielothax",
            100 + n,
            None,
            Some(at),
        )
        .await?;
        // A busy holder requeues the same death (kill_reward.rs:4515-4525).
        // Service ready demand as in engworldchg_journals_fixtures.rs:315-327.
        // Never issue another hit or discard a deferred settlement.
        use crate::gameplay_transport::kill_reward::DrainOutcome;
        for _ in 0..8 {
            if o.drain_kill_rewards(p.game_session_id).await == DrainOutcome::Drained {
                break;
            }
            o.root.maintain_ready_once().await.map_err(debug)?;
        }
        super::creature_death_fixtures::drain_deaths(o, p, &[target]).await?;
        if n == MAGES_TOWER_WORLD_KILLS - 1 {
            let short = counter(h, kind).await?;
            assert_eq!((short.stage, short.counts[0]), (1, n));
        }
    }
    let ready = counter(h, kind).await?;
    assert_eq!((ready.stage, ready.counts[0]), (1, MAGES_TOWER_WORLD_KILLS));
    let personal: i64 = sqlx::query_scalar(
        "SELECT counter::bigint FROM game_world_change_personal_counters WHERE change_key=$1",
    )
    .bind(kind.key())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(u64::try_from(personal)?, MAGES_TOWER_WORLD_KILLS);
    visit(o, p, b).await?;
    position(o, p, landing(b)?).await?;
    let balance = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT counter::bigint FROM game_world_change_personal_counters WHERE change_key=$1",
        )
        .bind(kind.key())
        .fetch_one(&h.pool)
        .await
    };
    super::tower_access::strike(o, p, raging, 4001).await?;
    assert_eq!(balance().await?, personal);
    let session = p.game_session_id;
    o.states.chat.admit(session, "Climber", o.owner_now());
    death(o, p, energized, 3001).await?;
    let converted = counter(h, kind).await?;
    assert_eq!((converted.stage, converted.counts[0]), (2, 0));
    assert_eq!(balance().await?, personal);
    for command in [4002, 4003] {
        super::tower_access::strike(o, p, raging, command).await?;
        assert_eq!(balance().await?, 0);
    }
    death(o, p, raging, 3002).await?;
    let final_state = counter(h, kind).await?;
    assert_eq!(final_state.stage, 3);
    assert!(final_state.deadline_ms.is_some());
    death(o, p, raging, 3003).await?;
    assert_eq!(counter(h, kind).await?.deadline_ms, final_state.deadline_ms);
    assert_eq!(earned(h, MAGESLAYER).await?, 1);
    visit(o, p, b).await?;
    position(o, p, landing(b)?).await?;
    let messages = o.states.chat.drain(session);
    for expected in [
        "GNAAAAAHRRRG!! WHAT? WHAT DID YOU DO TO ME!! I... I feel the energies crawling away... from me... DIE!!!!",
        "I WILL RETURN!! My death will just be a door to await my homecoming, my physical hull will be... my... argh...",
    ] {
        assert_eq!(messages.iter().filter(|line| matches!(line, oteryn_protocol_oteryn::chat::ChatLine::Private { speaker_name, text } if speaker_name == "Game" && text == expected)).count(), 1, "{messages:?}");
    }
    // Publish a future save so this test never races a short random delay.
    sqlx::raw_sql(
        "CREATE FUNCTION next_save_clock() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          NEW.activated_at = game_server_save_at(game_server_save_day(clock_timestamp(),false)+1);
          NEW.reset_month = to_char(NEW.activated_at AT TIME ZONE 'Europe/Berlin','YYYY-MM');
          RETURN NEW;
        END $$;
        CREATE TRIGGER next_save_clock BEFORE INSERT ON game_world_reset_epochs
        FOR EACH ROW EXECUTE FUNCTION next_save_clock()",
    )
    .execute(&h.pool)
    .await?;
    o.reset_epoch += 1;
    super::world_journey_day::publish(h, p.world_id, o.reset_epoch).await?;
    let pending = counter(h, kind).await?;
    assert_eq!(pending.stage, 4);
    let opens = pending.deadline_ms.ok_or("missing daily opening")?;
    assert_eq!(pending.tick(kind, opens - 1).map_err(debug)?.stage, 4);
    assert_eq!(pending.tick(kind, opens).map_err(debug)?.stage, 1);
    for _ in 0..2 {
        visit(o, p, a).await?;
        position(o, p, landing(b)?).await?;
        assert_eq!(counter(h, kind).await?, pending);
    }
    Ok(())
}

// Build the immutable stacks using the same ordinals as map/facts/world_change_phases.rs:72-154.
// All locations and appearances come from mummys-curse.json:2-86 and mummy-mechanics.json:2-14.
fn tomb(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<(crate::map::boot::BundleWorld, Position)> {
    use crate::map::{boot, overlay::TilePos};
    use oteryn_world_bundle::{bundle, sector};
    use std::collections::{BTreeMap, BTreeSet};
    let index = native.item_index().ok_or("items")?;
    let bindings = mummy::bindings().ok_or("jars")?;
    let jar = format!("oteryn:item.tibia.i{}", mummy::JAR);
    let wall = format!("oteryn:item.tibia.i{}", mummy::WALL);
    // coin_exchange.rs:700-703 uses zero-based compact ids for the native index.
    let compact = |key| {
        index
            .definition_ref("Item", key, "definition-r1")
            .map(|r| r.get() - 1)
            .ok_or("item reference")
    };
    let portal = "oteryn:item.tibia.i1949";
    let (bytes, mut pins) = boot::tests::bundle_with_item_states(
        (&jar, compact(&jar)?),
        (&wall, compact(&wall)?),
        &[(portal, compact(portal)?)],
    );
    let mut manifest = bundle::read(&bytes)?.manifest;
    let mut stacks = BTreeMap::new();
    for (placement, palette) in bindings
        .jars
        .iter()
        .map(|p| (p, 3))
        .chain(bindings.walls.iter().map(|p| (p, 4)))
    {
        let Position { x, y, floor } = cell(*placement)?;
        stacks.insert((floor, x, y), (placement.ordinal, palette));
        stacks.insert((floor, x + 1, y), (0, 0));
    }
    // Crystal 201189f8 world.otbm, both native entrance attributes.
    for x in [32942, 32943] {
        stacks.insert((-12, x, 32781), (0, 0));
        stacks.insert((-12, x, 32782), (1, 5));
        stacks.insert((-12, x, 32786), (0, 0));
    }
    let mut sectors = BTreeMap::<_, Vec<_>>::new();
    let item = |palette| sector::Item {
        palette,
        depth: 0,
        attrs: Default::default(),
    };
    for (&(floor, x, y), &(ordinal, palette)) in &stacks {
        let mut items = vec![item(0); usize::from(ordinal)];
        let mut top = item(palette);
        if palette == 5 {
            top.attrs.teleport = Some((x, 32786, (-12i8).to_ne_bytes()[0]));
        }
        items.push(top);
        sectors
            .entry((floor, x / 32, y / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: vec![],
                items,
            });
    }
    manifest.world = bundle::Extent {
        min_x: stacks.keys().map(|p| p.1).min().ok_or("min x")?,
        min_y: stacks.keys().map(|p| p.2).min().ok_or("min y")?,
        max_x: stacks.keys().map(|p| p.1).max().ok_or("max x")? + 1,
        max_y: stacks.keys().map(|p| p.2).max().ok_or("max y")? + 1,
        floors: stacks
            .keys()
            .map(|p| p.0)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    };
    let mut sectors: Vec<_> = sectors
        .into_iter()
        .map(|((floor, sx, sy), mut tiles)| {
            tiles.sort_by_key(|t| (t.y, t.x));
            bundle::Sector {
                floor,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    sectors.sort_by_key(bundle::order);
    let bytes = oteryn_world_bundle::writer::write(&manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let origin = east(cell(bindings.jars[0])?);
    let world = boot::boot(
        &bytes,
        &boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: TilePos {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            let solid = key == wall || key == format!("oteryn:item.tibia.i{}", mummy::BARRIER);
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: Some(solid),
                blocks_projectile: solid,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    Ok((world, origin))
}
fn cell(j: mummy::Placement) -> TestResult<Position> {
    let [x, y, z] = j.position;
    Ok(Position {
        x,
        y,
        floor: -i8::try_from(z)?,
    })
}
async fn jar_use(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    j: mummy::Placement,
) -> TestResult<UseDisposition> {
    use oteryn_protocol_oteryn::world_object::{
        WorldObjectTarget, decode_use_result, encode_use_intent,
    };
    let at = cell(j)?;
    seat(o, p, east(at)).await?;
    advance(o)?;
    let key =
        oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, j.ordinal).ok_or("jar")?;
    let map = o.bundle_map().ok_or("map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
    .map_err(debug)?;
    decode_use_result(
        &super::quest_world_callbacks_fixtures::wire(
            o,
            p,
            p.continuity.next_command_id,
            2,
            payload,
        )
        .await?,
    )
    .map_err(debug)
}
async fn ordered(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    epoch: u64,
) -> TestResult<oteryn_gameplay_world_change::counter::ordered_use::State> {
    let fence = p.item_fence.ok_or("fence")?;
    let mut state = None;
    assert!(
        o.root
            .project_world_change_counters(
                o.character,
                o.holder,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                epoch,
                &mut state,
                |_, _| Ok(vec![]),
                |state, _, _, projection| {
                    *state = Some(projection.state);
                    Ok(())
                }
            )
            .await?
    );
    state.ok_or_else(|| "missing ordered use projection".into())
}
async fn cross_portal(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    x: u16,
    expected_y: u16,
) -> TestResult {
    let at = |y| Position { x, y, floor: -12 };
    seat(o, p, at(32781)).await?;
    step(
        o,
        p,
        p.continuity.next_command_id,
        oteryn_protocol_oteryn::world_spatial::StepDirection::South,
    )
    .await?;
    position(o, p, at(expected_y)).await
}

async fn entry_credits(h: &Harness, p: &AdmittedSession) -> TestResult<i64> {
    let fence = p.item_fence.ok_or("fence")?;
    Ok(sqlx::query_scalar(
        "SELECT credits FROM game_world_change_entry_credits
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND change_key=$3",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(p.world_id.as_bytes().as_slice())
    .bind(mummy::KEY)
    .fetch_optional(&h.pool)
    .await?
    .unwrap_or_default())
}

async fn jars(
    h: &Harness,
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
) -> TestResult {
    use oteryn_gameplay_world_change::counter::ordered_use::Death;
    // connection.rs:2040-2051 preserves RequirementNotMet for ITEM_USE_V1.
    negotiate(
        o,
        p,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    )?;
    let binding = mummy::bindings().ok_or("binding")?;
    // Seed only the PG random stream on whichever pooled session takes the
    // ordered-use lock (durability/world_event/changes/counters/ordered_use.rs:46,143).
    // State, draw, eligibility and receipts stay entirely with the Use owner.
    sqlx::raw_sql(
        "CREATE FUNCTION seed_jar_draw() RETURNS trigger LANGUAGE plpgsql AS $$
      BEGIN
        FOR i IN 1..1000 LOOP
          PERFORM setseed(i/1000.0);
          IF floor(random()*TG_ARGV[0]::integer)=TG_ARGV[1]::integer THEN
            PERFORM setseed(i/1000.0);
            RETURN NEW;
          END IF;
        END LOOP;
        RAISE EXCEPTION 'no successful jar seed';
      END $$",
    )
    .execute(&h.pool)
    .await?;
    assert_eq!(mummy::RULES.chance_denominator, 10); // mummy-mechanics.json:12
    sqlx::query("CREATE TRIGGER seed_jar BEFORE INSERT ON game_world_change_ordered_use FOR EACH ROW EXECUTE FUNCTION seed_jar_draw('10','1')").execute(&h.pool).await?;
    let first_command = crate::foundation::CommandRef::new(
        p.game_session_id,
        crate::foundation::CommandId::new(p.continuity.next_command_id).map_err(debug)?,
    );
    let premium = o.premium_coordinator.take();
    for _ in 0..2 {
        assert_eq!(
            jar_use(o, p, binding.jars[0]).await?,
            UseDisposition::RequirementNotMet
        );
        assert_eq!(ordered(o, p, o.reset_epoch).await?, Default::default());
    }
    o.states
        .chat
        .admit(p.game_session_id, "Jar witness", o.owner_now());
    assert_eq!(
        o.root
            .reconcile_mummy_use(
                o.character,
                p.item_fence.ok_or("fence")?.runtime_scope,
                o.reset_epoch,
                first_command,
                0
            )
            .await?,
        Some(oteryn_gameplay_world_change::counter::ordered_use::Outcome::PremiumRequired)
    );
    assert_eq!(
        jar_use(o, p, binding.jars[1]).await?,
        UseDisposition::RequirementNotMet
    );
    assert_eq!(ordered(o, p, o.reset_epoch).await?, Default::default());
    o.premium_coordinator = premium;
    let guide = guide::place(o, p).await?;
    guide::ask(o,p,guide,100,"Horestis near Ankrahmun is slumbering in his tomb. I wouldn't disrupt his sleep if I were you - this might be better for us all. Seriously.").await?;
    cross_portal(o, p, 32942, 32782).await?;
    assert_eq!(entry_credits(h, p).await?, 0);
    let effects = |o: &ComposedFreshAdmission<'_, '_, '_>| -> TestResult<Vec<_>> {
        Ok(o.bundle_map().ok_or("map")?.facts.movement_effects_since(0))
    };
    assert!(effects(o)?.is_empty());
    let feedback = |o: &ComposedFreshAdmission<'_, '_, '_>, session, expected: &str| {
        let lines = o.states.chat.drain(session);
        assert!(
            lines.iter().any(|line| matches!(line,
                oteryn_protocol_oteryn::chat::ChatLine::System {text}
                | oteryn_protocol_oteryn::chat::ChatLine::Private {text, ..} if text == expected
            )),
            "missing {expected} among {lines:?}"
        );
    };
    assert_eq!(
        jar_use(o, p, binding.jars[0]).await?,
        UseDisposition::Exhausted
    );
    feedback(o, p.game_session_id, "Waaaaaah");
    let failed = effects(o)?;
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].2, 18); // Fandom Death Effect

    assert_eq!(mummy::RULES.failed_cooldown_ms, 3_600_000);
    assert_eq!(
        jar_use(o, p, binding.jars[2]).await?,
        UseDisposition::Exhausted
    );
    feedback(
        o,
        p.game_session_id,
        "You are too afraid to destroy this object",
    );
    assert_eq!(ordered(o, p, o.reset_epoch).await?, Default::default());
    assert_eq!(entry_credits(h, p).await?, 0);
    assert_eq!(effects(o)?, failed);
    // Advance the failed attempt by an hour; no progress, credits or draws are staged.
    let expired = sqlx::query("UPDATE game_world_change_use_cooldowns SET retry_at_ms=retry_at_ms-3600000 WHERE change_key=$1")
        .bind(mummy::KEY).execute(&h.pool).await?;
    assert_eq!(expired.rows_affected(), 1);
    sqlx::raw_sql("DROP TRIGGER seed_jar ON game_world_change_ordered_use;
        CREATE TRIGGER seed_jar BEFORE INSERT ON game_world_change_ordered_use FOR EACH ROW EXECUTE FUNCTION seed_jar_draw('10','0')")
        .execute(&h.pool).await?;
    for (i, jar) in binding.jars.iter().rev().enumerate() {
        assert_eq!(jar_use(o, p, *jar).await?, UseDisposition::Committed);
        let state = ordered(o, p, o.reset_epoch).await?;
        let cues = effects(o)?;
        assert_eq!(cues.len(), i + 2);
        let Position { x, y, floor } = cell(*jar)?;
        assert_eq!(cues[i + 1].1, crate::map::overlay::TilePos { x, y, floor });
        assert_eq!(cues[i + 1].2, 5); // Fandom Explosion Effect
        assert_eq!(usize::from(state.completed), i + 1);
        assert_eq!(entry_credits(h, p).await?, i64::from(state.completed));
        assert_eq!(state.opened_ms.is_some(), i + 1 == binding.jars.len());
    }
    feedback(
        o,
        p.game_session_id,
        "The great Pharaoh Horestis near Ankrahmun has risen from his slumber to crush all intruders.",
    );
    let open = ordered(o, p, o.reset_epoch).await?;
    let delivered = effects(o)?;
    assert_eq!(
        jar_use(o, p, binding.jars[0]).await?,
        UseDisposition::RequirementNotMet
    );
    assert_eq!(ordered(o, p, o.reset_epoch).await?, open);
    assert_eq!(effects(o)?, delivered);
    assert_eq!(entry_credits(h, p).await?, i64::from(open.completed));
    // variant-rules.json:12-13 awards Fearless after 50 successful uses.
    let fearless = "oteryn:achievement/fearless";
    let progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1",
    )
    .bind(fearless)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(progress, i64::from(mummy::RULES.steps));
    assert_eq!(earned(h, fearless).await?, 0);
    guide::ask(o,p,guide,110,"The great Pharaoh Horestis near Ankrahmun has risen from his slumber to crush all intruders.").await?;
    let opened = open.opened_ms.ok_or("tomb closed")?;
    let project = |o: &ComposedFreshAdmission<'_, '_, '_>, state, now, blocked, barrier| {
        let map = o.bundle_map().ok_or("map")?;
        assert!(
            map.facts
                .project_mummy_objects(map.overlay.base(), state, now)
        );
        for wall in binding.walls {
            let Position { x, y, floor } = cell(wall)?;
            let tile = crate::map::overlay::TilePos { x, y, floor };
            assert_eq!(
                map.facts
                    .quest_callback_blocked(map.overlay.base(), tile, true),
                blocked
            );
            assert_eq!(map.facts.movement_items(tile).len(), usize::from(barrier));
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    project(o, open, opened, false, false)?;
    assert!(mummy::active_spawn(open, Death::Boss));
    cross_portal(o, p, 32943, 32786).await?;
    let remaining = i64::from(open.completed) - 1;
    assert_eq!(entry_credits(h, p).await?, remaining);
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pending_arrivals")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(pending, 0);
    let home = binding
        .homes()
        .find(|(_, key)| *key == mummy::BOSS)
        .ok_or("boss")?;
    // Native spawn.x32922_y32741_z11 in spawns-40000-41999.json.
    let reward = ((32923, 32741, 11), "oteryn:creature.sandstone_scorpion");
    let priest = ((32940, 32743, 12), "oteryn:creature.death_priest");
    let actors = cohort(o, mummy::KEY, o.reset_epoch + 1, vec![home, reward, priest]).await?;
    let priest_visible = async |o: &ComposedFreshAdmission<'_, '_, '_>| {
        o.runtime
            .lock()
            .await
            .spawn_point_creatures()
            .iter()
            .any(|(_, at, actor)| (at.x, at.y, at.floor) == priest.0 && actor.is_some())
    };
    let world_id = p.world_id;
    let visible =
        async |o: &ComposedFreshAdmission<'_, '_, '_>, state, epoch| -> TestResult<bool> {
            let day = h
                .root
                .world_changes(world_id, epoch)
                .await?
                .ok_or("World day")?;
            let mut runtime = o.runtime.lock().await;
            let rewards = crate::gameplay_transport::world_change_reward::RewardSpawns::new(
                &runtime, state, &day,
            )
            .map_err(debug)?;
            runtime
                .project_world_spawn_cohorts(|base, at, _| rewards.point(base, at))
                .map_err(debug)?;
            Ok(runtime
                .spawn_point_creatures()
                .iter()
                .any(|(_, at, actor)| (at.x, at.y, at.floor) == reward.0 && actor.is_some()))
        };
    assert!(visible(o, open, o.reset_epoch).await?);
    assert!(visible(o, open, o.reset_epoch).await?);
    kill_actor(o, p, actors[0], 30).await?;
    let dead = ordered(o, p, o.reset_epoch).await?;
    assert!(dead.boss_defeated);
    assert!(priest_visible(o).await);
    assert_eq!(dead.defeated_guards, 0);
    assert!(!mummy::active_spawn(dead, Death::Boss));
    for slot in 0..mummy::RULES.guard_count {
        assert!(mummy::active_spawn(dead, Death::Guard(slot)));
    }
    project(o, dead, opened + mummy::WALL_MS - 1, false, false)?;
    project(o, dead, opened + mummy::WALL_MS, true, false)?;
    project(o, dead, opened + mummy::BARRIER_MS, true, true)?;
    guide::ask(o,p,guide,120,"Horestis's body has been desecrated. His curse now hangs over Ankrahmun like the shadow of the vulture and his tomb is almost empty.").await?;
    let next = o.reset_epoch + 1;
    super::world_journey_day::publish(h, p.world_id, next).await?;
    let fresh = ordered(o, p, next).await?;
    assert_eq!(fresh, Default::default());
    assert!(!visible(o, fresh, next).await?);
    assert!(!priest_visible(o).await);
    assert!(!visible(o, fresh, next).await?);
    assert!(!priest_visible(o).await);
    assert_eq!(entry_credits(h, p).await?, remaining);
    project(o, fresh, opened + mummy::BARRIER_MS + 1, true, false)?;
    Ok(())
}
