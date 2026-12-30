//! Reload the selected Spirit journey through a fresh gameplay owner.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::scenario::install_rooms;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.the_spirit_will_get_you_quest";
const CRONE: &str = "oteryn:npc.cranky_lizard_crone";
const FINISH: &str = "oteryn:quest-reward/l6-spirit-confession";
const START: Position = Position {
    x: 33081,
    y: 31159,
    floor: -8,
};

#[test]
fn r4_d08_the_spirit_will_get_you_quest_journey_and_reload() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("d08-spirit-reload", journey)
}

fn journey() -> TestResult {
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "d08_spirit_reload", true).await?;
        let result: TestResult = async {
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut deps = Dependencies::new()?;
            let world_id = deps.admitted.world_id;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id, "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native policies")?;
            let world = super::l6_spirit_fixtures::world(native)?;
            let cells = world.movement_cells(activated.qualified_room().movement_cells()).map_err(debug)?;
            let frame = world.frame_binding_digest(world_id);
            let entry = crate::content::NativeEntryStart {
                x: START.x.into(), y: START.y.into(), floor: -i16::from(START.floor),
            };
            let room = activated.qualified_room().bundle_view(
                cells.clone(), frame, world.map_revision_digest(), entry,
            ).ok_or("Spirit Bundle room")?;
            let pin = ChannelContentPin::from_activation(
                world_id, 1, generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(), frame, world.map_revision_digest(),
                (entry.x, entry.y, entry.floor),
            );
            let mut admitted = deps.admitted;
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world_id, admitted.channel_id, NodeId::decode(&id(1)).map_err(debug)?,
                1, 1, 1, "runtime-scope-assignment:1", 2, pin,
            ).map_err(debug)?;
            runtime.use_classic_creature_deaths().map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(admitted.game_session_id).map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime.initialize_pinned_test_position(
                deps.actor, super::quest_world_callbacks_fixtures::local(START),
            ).map_err(debug)?;
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id).await?.0;
            runtime.bind_attacker_lease(
                deps.actor, admitted.game_session_id, current.current_character_lease(),
            ).map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);

            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
            let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
            h.root.initialize_admission_equipment(
                &authority, &h.node, &fence, generation.identity().server_artifact_digest(), fresh.operation(),
            ).await.map_err(debug)?;
            let starter = StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            };
            h.root.grant_starter_items(
                &authority, &h.node, &fence, &NativeItemWeights(native), &starter,
            ).await.map_err(debug)?;
            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root.latch_premium_activation(
                &activation.activation_id, activation.switch_over_us, activation.switch_over_us + 60_000_000,
            ).await?;
            let premium = SpellPremiumCoordinator::new(
                consumer, Some(clock), Some(activation), Some(h.root.clone()),
            );
            let catalogue = Arc::new(load_embedded_quest_state("content-1").map_err(debug)?.catalogue().clone());
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.premium_coordinator = Some(&premium);
            owner.quest_catalogue = Some(catalogue.clone());
            owner.movement_cells = (&cells).into();
            install_rooms(&mut owner, &room, true);
            super::qengine_outfit_stories_fixtures::seed_production_progression_context(
                &h, &owner, admitted.game_session_id,
            ).await?;
            let expected_xp: i64 = sqlx::query_scalar(
                "SELECT total_experience + level * 50 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
            ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            Box::pin(super::l6_spirit_fixtures::exercise(&mut owner, &mut admitted, &h, &authority)).await?;
            let clock_origin = owner.clock_origin;
            drop(owner);

            let mut reloaded = deps.owner(&h, &authority);
            reloaded.clock_origin = clock_origin;
            reloaded.active_generation = Some(generation);
            reloaded.premium_coordinator = Some(&premium);
            reloaded.quest_catalogue = Some(catalogue);
            reloaded.movement_cells = (&cells).into();
            install_rooms(&mut reloaded, &room, true);
            reloaded.admit_progression_session(&mut admitted).await;
            deps.initialize(&reloaded).await;
            reloaded.admit_quest_session(&admitted).await;

            let npc_data = crate::content::NpcDataCatalogue::load(
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
                std::ffi::OsStr::new("world"),
                crate::content::npc_catalogue_preproduction_limits(),
            ).map_err(debug)?;
            let model = npc_data.service_model_for_project().map_err(debug)?;
            reloaded.states.chat.install_npc_talk(Arc::new(
                crate::gameplay_transport::npc_talk::NpcTalkBook::from_model_with_native_quests(&model, &[CRONE]),
            ));
            reloaded.states.chat.admit(admitted.game_session_id, "Quest witness", reloaded.owner_now());
            reloaded.states.chat.set_npc_service(admitted.game_session_id);
            let npc = {
                let runtime = reloaded.runtime.lock().await;
                let visible = runtime.visible_entities().npcs.into_iter()
                    .find(|npc| runtime.npc_key(npc.actor) == Some(CRONE)).ok_or("retained Crone")?;
                oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                    identity: visible.actor.placement_identity(),
                    generation: visible.generation,
                }
            };
            super::classic_quests_fixtures::talk(&mut reloaded, &admitted, npc, 9400, "hi").await?;
            let lines = super::classic_quests_fixtures::talk(
                &mut reloaded, &admitted, npc, 9401, "confession",
            ).await?;
            assert!(lines.iter().any(|line| line.contains("You know my confession now")));
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND transition_key=$2",
            ).bind(QUEST).bind(FINISH).fetch_one(&h.pool).await?;
            assert_eq!(receipts, 1);
            assert_eq!(super::rottin_rewards_fixtures::experience(&h).await?, expected_xp);
            assert_eq!(
                super::classic_quests_fixtures::progress(
                    &reloaded, &admitted, &authority, "oteryn:quest-progress/l6/spirit/stage",
                ).await?,
                2,
            );
            Ok(())
        }.await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)
    })
}
