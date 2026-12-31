//! Orockle's scent exchange and both Hive checkpoints on the pinned World.
use std::{sync::Arc, time::Duration};

use super::engworldchg_journals_fixtures::{use_marker_at_depth, value};
use super::fixture::{Harness, debug, id};
use super::full_world_support::{journey_log, position, reopen_journey_session};
use super::qengine_kill_stories_fixtures::{death, move_actor};
use super::quest_world_callbacks_fixtures::local;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::QuestLogLines,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    hive_access,
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    shared_world_progress,
    world_callbacks::{self, Callback, Position},
};
use oteryn_gameplay_world_change::counter::CounterKind;
use oteryn_protocol_oteryn::{
    npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
        decode_npc_intent_result, encode_npc_talk_intent,
    },
    quest_log::{QuestLogQuery, QuestLogView},
    world_object::UseDisposition,
    world_spatial::StepDirection::{East, West},
    world_spatial_entities::EntityRef,
};

const NAME: &str = "hive_born_world_change_full_journey";
const QUEST: &str = "oteryn:quest.authored.hive_born_world_change";
const PHASE: &str = "oteryn:quest-progress/world-change-journal/hive_born/phase";
const KILLS: &str = "oteryn:quest-progress/world-change-journal/hive_born/kills";
const OROCKLE: &str = "oteryn:npc.orockle";

#[test]
fn hive_born_world_change_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "hive_born_journey", false, false).await?;
        let result = play(&h).await;
        h.cleanup().await?;
        result
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let callbacks = world_callbacks::load()?;
    let cell = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/hive-cell/east-1")
        .ok_or("missing weekly cell")?;
    let cell_position = cell.selector.position.ok_or("cell position")?;
    let approach = Position {
        x: cell_position.x - 1,
        ..cell_position
    };
    let checkpoint = |name| {
        callbacks
            .iter()
            .find(|row| row.key == format!("oteryn:quest-callback/worldchg-m31/hive_born/{name}"))
            .ok_or("Hive checkpoint")
    };
    let east = checkpoint("eastern-inner")?
        .selector
        .position
        .ok_or("eastern checkpoint")?;
    let west = checkpoint("western-inner")?
        .selector
        .position
        .ok_or("western checkpoint")?;
    let gates = hive_access::callbacks();
    let gate_at = |position| {
        gates
            .iter()
            .find(|gate| gate.selector.position == Some(position))
            .ok_or("native Hive gate")
    };
    let east_gate_position = Position {
        x: east.x - 1,
        ..east
    };
    let west_gate_position = Position {
        x: west.x + 1,
        ..west
    };
    let east_gate = gate_at(east_gate_position)?;
    let west_gate = gate_at(west_gate_position)?;
    let east_approach = Position {
        x: east.x - 2,
        ..east
    };
    let west_approach = Position {
        x: west.x + 2,
        ..west
    };

    let npc_content: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let npc = npc_content["records"]
        .as_array()
        .ok_or("NPC placements")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|row| row["npc"] == OROCKLE)
        .ok_or("Orockle's native placement")?;
    let npc_position = Position {
        x: u16::try_from(npc["cell"]["x"].as_u64().ok_or("Orockle x")?)?,
        y: u16::try_from(npc["cell"]["y"].as_u64().ok_or("Orockle y")?)?,
        floor: -i8::try_from(npc["cell"]["floor"].as_u64().ok_or("Orockle floor")?)?,
    };
    let start = Position {
        x: npc_position.x + 1,
        ..npc_position
    };
    let world = super::qc_pinned_world::crop(
        native,
        start,
        &[
            npc_position,
            cell_position,
            approach,
            east_approach,
            east_gate_position,
            east,
            Position {
                x: east.x + 1,
                ..east
            },
            west_approach,
            west_gate_position,
            west,
        ],
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        world_id,
        &cells,
    )?;
    let origin = local(start);
    let frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        native.spell_book().clone(),
        64,
    )?;
    deps.combat_room = Some(room);
    {
        let mut runtime = deps.runtime.lock().await;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }

    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|row| row.key == QUEST)
            .ok_or("Hive Born log index")?,
    )?;
    let goal = lowered
        .catalogue()
        .track(KILLS)
        .ok_or("Hive kill track")?
        .max;
    let terminal = lowered
        .catalogue()
        .track(PHASE)
        .ok_or("Hive phase track")?
        .max;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);

    let mut a = deps.admitted;
    a.first_entry = FirstEntryOutcome::Positioned;
    a.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 15, 16])
            .ok_or("Hive journey capabilities")?;
    let first = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    a.item_fence = Some(first.item_fence());
    deps.bind_lease(first.item_fence()).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &first.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &first.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    let [orockle, guide] = super::classic_quests_fixtures::install_positions(
        &owner,
        &a,
        [OROCKLE, "oteryn:npc.guide_alexena"],
        [
            npc_position,
            Position {
                x: start.x + 1,
                ..start
            },
        ],
    )
    .await?;
    owner.admit_progression_session(&mut a).await;
    owner.admit_premium(id(40), a.game_session_id);
    owner.admit_quest_session(&a).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        a.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        first
    ));

    // Publish the World epochs and the contribution of other players. This character's
    // task credit and scent transaction must come through Orockle.
    seed_world(h, world_id).await?;
    advance_world(h, &mut owner, world_id, 1).await?;
    let mut news_id = 31000;
    let mut news = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                          player: &mut AdmittedSession,
                          npc,
                          keyword: &str|
           -> TestResult<Vec<String>> {
        use super::qengine_rewards_fixtures::talk_outcome;
        owner
            .states
            .chat
            .admit(player.game_session_id, "Quest witness", owner.owner_now());
        owner.states.chat.set_npc_service(player.game_session_id);
        news_id += 3;
        talk_outcome(owner, player, npc, news_id, "hi").await?;
        let result = talk_outcome(owner, player, npc, news_id + 1, keyword).await?;
        assert!(!result.inventory_changed);
        talk_outcome(owner, player, npc, news_id + 2, "bye").await?;
        Ok(result.conversation.ok_or("Hive status")?.lines)
    };
    let initial = news(&mut owner, &mut a, guide, "hive").await?;
    assert_eq!(
        initial,
        [
            "The hive is well defended and prepared for war. ...",
            "0 actions have been taken against the Hive Born. 200 actions are necessary to advance further into the hive."
        ]
    );
    assert_eq!(news(&mut owner, &mut a, orockle, "status").await?, initial);
    advance_world(h, &mut owner, world_id, 2).await?;
    let breached = news(&mut owner, &mut a, guide, "hive").await?;
    assert_eq!(
        breached[0],
        "The defences of the hive are breached. The hive structure to the east is open. ..."
    );
    assert_eq!(breached[1], initial[1]);
    assert_eq!(position(&owner, deps.actor).await?, local(start));
    journal(&owner, &mut a, journal_index, None).await?;
    talk(&mut owner, &mut a, orockle, &["hi", "permit"]).await?;
    assert_eq!(value(h, hive_access::PURCHASED).await?, 0);
    move_actor(&owner, deps.actor, local(approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, cell).await?,
        UseDisposition::Rejected
    );
    move_actor(&owner, deps.actor, local(east_approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, east_gate).await?,
        UseDisposition::Rejected
    );
    assert_eq!(position(&owner, deps.actor).await?, local(east_approach));
    move_actor(&owner, deps.actor, local(start)).await?;
    journal(&owner, &mut a, journal_index, None).await?;

    let task = &shared_world_progress::BINDINGS[4];
    let favour_per_task = hive_access::favour_reward(4);
    let mut death_command = 10_000;
    for reported in 1..=50 / favour_per_task {
        talk(&mut owner, &mut a, orockle, &["hi", "kollos"]).await?;
        let mut corpses = Vec::new();
        for _ in 0..task.required {
            use super::qengine_kill_stories_fixtures::{drain_deaths, queue_death};

            let target = queue_death(&owner, &a, "oteryn:creature.kollos", death_command).await?;
            drain_deaths(&owner, &a, &[target]).await?;
            let corpse = owner
                .runtime
                .lock()
                .await
                .visible_corpses()
                .into_iter()
                .find(|corpse| corpse.identity == target.corpse_identity())
                .ok_or("Kollos corpse after its native death")?;
            corpses.push(corpse.item.item_instance_id);
            death_command += 1;
        }
        super::corpse_decay_fixtures::retire_hunted_corpses(&owner, h, &corpses).await?;
        assert_eq!(value(h, task.track).await?, task.required);
        owner.refresh_quest_session(a.game_session_id, false).await;
        talk(&mut owner, &mut a, orockle, &["hi", "report"]).await?;
        assert_eq!(
            value(h, hive_access::FAVOUR).await?,
            favour_per_task * reported
        );
        journal(&owner, &mut a, journal_index, None).await?;
    }
    talk(&mut owner, &mut a, orockle, &["hi", "permit", "yes"]).await?;
    let purchased = value(h, hive_access::PURCHASED).await?;
    assert!(purchased > 0);
    assert_eq!(value(h, hive_access::FAVOUR).await?, 0);
    journal(&owner, &mut a, journal_index, None).await?;

    move_actor(&owner, deps.actor, local(approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, cell).await?,
        UseDisposition::Committed
    );
    // Seat at the approaches between disconnected parts of the World crop. The doors,
    // their spatial effects, and the checkpoint steps themselves go through dispatch.
    move_actor(&owner, deps.actor, local(east_approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, east_gate).await?,
        UseDisposition::Committed
    );
    super::annihilator_route_fixtures::step(&mut owner, &mut a, East).await?;
    super::annihilator_route_fixtures::step(&mut owner, &mut a, West).await?;
    assert_eq!(value(h, PHASE).await?, 4);
    journal(&owner, &mut a, journal_index, Some((0, goal, false))).await?;

    move_actor(&owner, deps.actor, local(west_approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, west_gate).await?,
        UseDisposition::Rejected
    );
    move_actor(&owner, deps.actor, local(start)).await?;
    let progress = news(&mut owner, &mut a, orockle, "status").await?;
    assert!(progress[1].starts_with("25 actions"));
    advance_world(h, &mut owner, world_id, 3).await?;
    let fallen = news(&mut owner, &mut a, guide, "hive").await?;
    assert_eq!(
        fallen,
        [
            "The hives defences have fallen. Its armies are confused and in shambles. All structures are open for invaders. ...",
            "0 actions have been taken against the Hive Born. This position will hold for a while."
        ]
    );
    assert_eq!(news(&mut owner, &mut a, guide, "hive").await?, fallen);
    move_actor(&owner, deps.actor, local(west_approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, west_gate).await?,
        UseDisposition::Committed
    );
    for kills in 1..=goal {
        death(&owner, &a, "oteryn:creature.crawler", death_command).await?;
        death_command += 1;
        assert_eq!(value(h, KILLS).await?, kills);
        journal(&owner, &mut a, journal_index, Some((kills, goal, false))).await?;
    }
    super::annihilator_route_fixtures::step(&mut owner, &mut a, West).await?;
    super::annihilator_route_fixtures::step(&mut owner, &mut a, East).await?;
    assert_eq!(value(h, PHASE).await?, terminal);
    journal(&owner, &mut a, journal_index, Some((goal, goal, true))).await?;

    let prior = a.game_session_id;
    reopen_journey_session(&mut owner, &mut a, &h.pool, false).await?;
    assert_ne!(a.game_session_id, prior);
    assert_eq!(
        a.item_fence
            .ok_or("successor fence")?
            .character_lease_generation,
        first.character_lease_generation + 1
    );
    let state = h
        .root
        .read_character_quest_state(&authority, first.character_id)
        .await
        .map_err(debug)?;
    assert!(
        state
            .states()
            .get(QUEST)
            .is_some_and(|state| state.completed)
    );
    assert_eq!(state.tracks().get(PHASE), Some(&terminal));
    assert_eq!(state.tracks().get(KILLS), Some(&goal));
    journal(&owner, &mut a, journal_index, Some((goal, goal, true))).await?;
    assert_receipts(h, purchased).await?;

    let player = a.runtime_actor.ok_or("successor actor")?;
    assert_eq!(position(&owner, player).await?, local(west));
    for (approach, gate, inside) in [
        (east_approach, east_gate, east),
        (west_approach, west_gate, west),
    ] {
        move_actor(&owner, player, local(approach)).await?;
        assert_eq!(
            use_gate(&mut owner, &mut a, gate).await?,
            UseDisposition::Committed
        );
        assert_eq!(position(&owner, player).await?, local(inside));
    }
    move_actor(&owner, player, local(approach)).await?;
    assert_eq!(
        use_gate(&mut owner, &mut a, cell).await?,
        UseDisposition::Rejected
    );
    move_actor(&owner, player, local(start)).await?;
    let minted: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i14172'").fetch_one(&h.pool).await?;
    assert_eq!(minted, 1);
    owner
        .states
        .chat
        .admit(a.game_session_id, "Quest witness", owner.owner_now());
    owner.states.chat.set_npc_service(a.game_session_id);
    let command = a.continuity.next_command_id;
    assert_eq!(
        super::qengine_rewards_fixtures::talk(&mut owner, &mut a, orockle, command, "hi").await?,
        NpcIntentDisposition::Ok
    );
    let refusal = super::qengine_rewards_fixtures::talk_outcome(
        &mut owner,
        &mut a,
        orockle,
        command + 1,
        "permit",
    )
    .await?;
    let reply = refusal.conversation.ok_or("Orockle's refusal")?;
    assert!(
        reply
            .lines
            .iter()
            .any(|line| line.contains("before buying the seven-day scent"))
    );
    assert_receipts(h, purchased).await
}

async fn assert_receipts(h: &Harness, purchased: i64) -> TestResult {
    assert_eq!(value(h, hive_access::PURCHASED).await?, purchased);
    assert_eq!(value(h, hive_access::FAVOUR).await?, 0);
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND (transition_key=$2 OR (quest_key=$3 AND completes))
         ORDER BY transition_key",
    ).bind(id(41).as_slice()).bind(hive_access::BUY).bind(QUEST).fetch_all(&h.pool).await?;
    assert_eq!(
        receipts,
        [
            "oteryn:quest-callback/worldchg-m31/hive_born/western-inner",
            hive_access::BUY,
        ]
    );
    Ok(())
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    npc: EntityRef,
    words: &[&str],
) -> TestResult {
    advance_clock(owner)?;
    // Disconnect closes the NPC conversation. Keep greeting and request on one connection.
    let commands = words
        .iter()
        .copied()
        .zip(a.continuity.next_command_id..)
        .map(|(words, command)| {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: words.into(),
            })
            .map_err(debug)?;
            Ok((command, COMMAND_TYPE_NPC_TALK_INTENT, payload))
        })
        .collect::<TestResult<_>>()?;
    let replies = super::questl2_fixture::wire_sequence(owner, a, commands).await?;
    assert_eq!(replies.len(), words.len());
    for (words, reply) in words.iter().zip(replies) {
        assert_eq!(
            decode_npc_intent_result(&reply).map_err(debug)?,
            NpcIntentDisposition::Ok,
            "Orockle: {words}"
        );
    }
    Ok(())
}

fn advance_clock(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    Ok(())
}

async fn use_gate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    gate: &Callback,
) -> TestResult<UseDisposition> {
    advance_clock(owner)?;
    let position = gate.selector.position.ok_or("gate position")?;
    let appearance = gate.selector.appearance.ok_or("gate appearance")?;
    let world = owner.bundle_map().ok_or("Hive map")?.overlay.base();
    let tile = world
        .tile(position.x, position.y, position.floor)
        .ok_or("native gate tile")?;
    let ordinal = (0..=u8::MAX)
        .find(|&ordinal| tile.appearance(ordinal) == Some(appearance))
        .ok_or("native gate appearance")?;
    let command_id = a.continuity.next_command_id;
    use_marker_at_depth(owner, a, gate, command_id, ordinal).await
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    index: u32,
    expected: Option<(i64, i64, bool)>,
) -> TestResult {
    let query = if expected.is_some() {
        QuestLogQuery::Quest { quest_index: index }
    } else {
        QuestLogQuery::List
    };
    match (expected, journey_log(owner, a, query.clone()).await?) {
        (None, QuestLogView::List(entries)) => {
            assert!(entries.iter().all(|row| row.quest_index != index));
            return Ok(());
        }
        (Some((kills, goal, complete)), QuestLogView::Line(line)) => {
            assert_eq!(line.quest_index, index);
            assert_eq!(line.completed, complete);
            assert_eq!(line.missions.len(), 1);
            let mission = &line.missions[0];
            assert_eq!(mission.name, "Hive Born World Change");
            assert_eq!(mission.done, complete);
            assert!(
                mission
                    .text
                    .ends_with(&format!(" Progress: {kills}/{goal}.")),
                "{mission:?}"
            );
            return Ok(());
        }
        _ => {}
    }
    Err(format!("Hive Born Quest Log response missing for {query:?}, expected {expected:?}").into())
}

async fn seed_world(h: &Harness, world: crate::foundation::WorldId) -> TestResult {
    for epoch in 1..=3_i64 {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind([7_u8;32].as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys) VALUES(encode($1,'hex')::uuid,$2,false,'',1,'{}')")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    Ok(())
}

async fn advance_world(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    world: crate::foundation::WorldId,
    stage: u8,
) -> TestResult {
    if stage > 1 {
        sqlx::query("UPDATE game_world_change_counters SET state=jsonb_set(state, ARRAY['counts',$1], '200') WHERE world_id=encode($2,'hex')::uuid AND change_key='hive_born'")
            .bind((stage - 2).to_string()).bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$1 WHERE world_id=encode($2,'hex')::uuid")
            .bind(i64::from(stage)).bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    }
    owner.reset_epoch = u64::from(stage);
    let snapshot = h
        .root
        .world_changes(world, owner.reset_epoch)
        .await?
        .ok_or("Hive world snapshot")?;
    assert_eq!(
        snapshot.counter_stages[CounterKind::HiveBorn.index()],
        stage
    );
    Ok(())
}
