//! Prepare Premium, level, supplies and positions between sites. Earn passage through Sven,
//! then drive the published entry and claim document including replay across login.
use super::TestResult;
use super::classic_quests_fixtures::{install_published, talk, travel};
use super::fixture::{Harness, debug, id};
use super::qm48_mammoth_fixtures as trials;
use super::quest_journey_document_fixtures::{Action, load};
use super::quest_world_callbacks_fixtures as world;
use super::{Dependencies, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

use std::{sync::Arc, time::Instant};

#[test]
fn buddel_to_fishing_box_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let h = Harness::create_quest_reward(admin, "fishing_box", true).await?;
            let result = Box::pin(play(&h)).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED fishing-box duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let start = trials::horn_start(trials::BARREL);
    let (bytes, _) = super::qc_pinned_world::artifact()?;

    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let document = load("fishing_box_quest")?;
    let Action::Claim(chest, _) = document.steps.last().ok_or("box")?.action else {
        return Err("expected the fishing box last".into());
    };
    let service: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/services/travel/buddel.authoring.json"
    )))?;
    let key = service["npc"].as_str().ok_or("Buddel")?;
    let sailor = npcs
        .npcs
        .iter()
        .find(|n| n.key == key)
        .and_then(|n| n.placements.first())
        .ok_or("Buddel placement")?;
    let dock = Position {
        x: sailor.x,
        y: sailor.y,
        floor: sailor.floor,
    };
    let routes = service["routes"].as_array().ok_or("routes")?;
    let service_key = service["service"].as_str().ok_or("travel service")?;
    let route = routes
        .iter()
        .find(|r| r["key"] == "camp")
        .ok_or("Raider Camp")?;
    let target = &route["destination"];
    let camp = Position {
        x: serde_json::from_value(target["x"].clone())?,
        y: serde_json::from_value(target["y"].clone())?,
        floor: -serde_json::from_value::<i8>(target["floor"].clone())?,
    };
    let fare = route["price"].as_i64().ok_or("fare")?;
    let sites = [
        trials::BARREL,
        trials::TAVERN,
        trials::BEAR,
        trials::AT,
        dock,
        camp,
        document.start,
        chest,
    ];
    prepare_current_session(h).await?;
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
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    // Set up a level 130 character as in the quest NPC scenarios.
    let initial_level = 130_u32;
    let policy = generation
        .native_gameplay()
        .and_then(|n| n.progression())
        .ok_or("native progression")?
        .policy_for("profile-1", "ruleset-1", "content-1")
        .map_err(debug)?;
    let binding = crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
    let xp = binding
        .policy
        .thresholds
        .iter()
        .find(|t| t.level == initial_level)
        .ok_or("native initial level threshold")?
        .minimum_experience
        .get();
    let inserted = sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)")
                .bind(id(41).as_slice()).bind(i64::from(initial_level)).bind(xp).bind(&binding.context.simulation).bind(&binding.context.evidence)
                .bind(&binding.context.declaration).bind(&binding.policy_revision).bind(&binding.reward_revision).execute(&h.pool).await?;
    assert_eq!(inserted.rows_affected(), 1);
    let world = super::qc_pinned_world::crop(native, start, &sites)?;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let (premium, _expire) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::expiring_travel(
            id(40),
            &h.root,
        )
        .await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();

    world::scenario::install_rooms(&mut owner, &room, true);
    owner.test_step_wait_receipts = Some(true);
    owner.premium_coordinator = Some(&premium);
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal")?,
    );
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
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
    let template = StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    owner.admit_quest_session(&admitted).await;
    let (owner, admitted) = (&mut owner, &mut admitted);
    super::shards_research_fixtures::enable_native_views(owner, admitted)?;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1],
    )?;

    let [buddel, sven, dankwart] = install_published(
        owner,
        admitted,
        [key, "oteryn:npc.sven", trials::DANKWART],
        &npcs,
    )
    .await?;
    let beside = [
        oteryn_protocol_oteryn::world_spatial::StepDirection::South,
        oteryn_protocol_oteryn::world_spatial::StepDirection::North,
        oteryn_protocol_oteryn::world_spatial::StepDirection::East,
        oteryn_protocol_oteryn::world_spatial::StepDirection::West,
    ]
    .into_iter()
    .filter_map(|d| super::quest_journey_document_fixtures::toward(dock, d))
    .find(|p| super::classic_quest_native_fixtures::walkable(owner, *p))
    .ok_or("walkable dock")?;
    travel(owner, admitted, beside).await?;
    world::input_item(
        owner,
        fence.item_fence(),
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: beside,
            item: "oteryn:item.tibia.i3031".into(),
            count: fare.try_into()?,
        },
        971,
        true,
    )
    .await?;
    talk(owner, admitted, buddel, 901, "hi").await?;
    let refused = talk(owner, admitted, buddel, 902, "camp").await?.join(" ");
    assert!(refused.contains("don't sail there"), "{refused}");
    assert_eq!(
        super::shards_research_fixtures::quantity(h, owner, 3031).await?,
        fare
    );
    talk(owner, admitted, buddel, 903, "bye").await?;
    travel(owner, admitted, start).await?;
    Box::pin(trials::journey_with(owner, admitted, h, [sven, dankwart])).await?;
    travel(owner, admitted, beside).await?;
    // The fishing journey loads only the camp landing. Buddel's diversion is
    // tested separately. Choose a real, undiverted receipt before booking.
    let mut confirmation = None;
    for command in 906..906 + 1024 {
        let occurrence = crate::gameplay_transport::npc_trade_command::derived(
            b"oteryn:npc-travel:v1:0",
            admitted.game_session_id,
            command,
        );
        if h.root
            .ferry_diversion(fence.character_id, occurrence, service_key, routes.len())
            .await
            .map_err(debug)?
            .is_none()
        {
            confirmation = Some(command);
            break;
        }
    }
    let confirmation = confirmation.ok_or("no direct passage to Raider Camp")?;
    talk(owner, admitted, buddel, 904, "hi").await?;
    let quote = talk(owner, admitted, buddel, 905, "camp").await?.join(" ");
    assert!(quote.contains(&format!("{fare} gold")), "{quote}");
    talk(owner, admitted, buddel, confirmation, "yes").await?;
    let arrived = owner
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    assert_eq!(arrived, world::local(camp));
    let receipt: (i64, bool) = sqlx::query_as(
        "SELECT fare_gold_units, arrived_at IS NOT NULL FROM game_newhaven_travel_receipts WHERE route=$1"
    ).bind(format!("{service_key}/camp"))
    .fetch_one(&h.pool).await?;
    assert_eq!(receipt, (fare, true));
    travel(owner, admitted, document.start).await?;
    Box::pin(super::quest_journey_runner_fixtures::exercise(
        owner, admitted, h, &document,
    ))
    .await
}
