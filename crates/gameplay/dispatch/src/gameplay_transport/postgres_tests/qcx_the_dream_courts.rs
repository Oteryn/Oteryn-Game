//! Dream Courts pickup rewards through retained map placements and literal USE.
use super::fixture::{Harness, debug, id, run};
use super::qcx_dream_courts_world::retained_world;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const ANATOMY_BOOK: Chest = ((33671, 32203, -7), 1, 29991);
const COLOURFUL_MUSHROOM: Chest = ((33663, 32192, -7), 1, 30009);

type Chest = ((u16, u16, i8), u8, u16);

#[test]
fn anatomy_book_is_delivered_once() -> TestResult {
    pickup_case("dream-courts-anatomy-book", &[ANATOMY_BOOK])
}

#[test]
fn colourful_mushroom_is_delivered_once() -> TestResult {
    pickup_case("dream-courts-colourful-mushroom", &[COLOURFUL_MUSHROOM])
}

/// One session opens the anatomy book chest, walks through the labyrinth by real STEP
/// to the mushroom chest and opens it; each chest refuses a second claim.
#[test]
fn labyrinth_supplies_journey_claims_both_chests_once() -> TestResult {
    pickup_case(
        "dream-courts-labyrinth-supplies",
        &[ANATOMY_BOOK, COLOURFUL_MUSHROOM],
    )
}

fn pickup_case(name: &'static str, chests: &'static [Chest]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || pickup(chests));
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn pickup(chests: &[Chest]) -> TestResult {
    let &[(chest, _, _), ..] = chests else {
        return Err("no Dream Courts chest".into());
    };
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "qcx47_pickup", false, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated_pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let world = retained_world(chest, native)?;
        let start = world.start();
        let cells = world
            .movement_cells(activated_pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated_pin.frame_binding().digest(),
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
            2,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        deps.runtime.lock().await
            .bind_attacker_lease(deps.actor, deps.admitted.game_session_id, current.current_character_lease())
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated_pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let weights = NativeItemWeights(native);
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        harness
            .root
            .initialize_admission_equipment(
                &authority,
                &harness.node,
                &fence,
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        harness
            .root
            .grant_starter_items(&authority, &harness.node, &fence, &weights, &template)
            .await
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        let result: TestResult = async {
            let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?;
            let mut owner = deps.owner(&harness, &authority);
            owner.active_generation = Some(generation);
            owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
            owner.movement_cells = (&cells).into();
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            for (index, &(chest, ordinal, _)) in chests.iter().enumerate() {
                if index > 0 {
                    super::desert_earned_route_fixtures::walk_to_adjacent(
                        &mut owner,
                        &mut admitted,
                        MovementLocalPosition {
                            x: i32::from(chest.0),
                            y: i32::from(chest.1),
                            floor: -i16::from(chest.2),
                        },
                    )
                    .await?;
                }
                let key = oteryn_world_bundle::bundle::placement_key(chest.2, chest.0, chest.1, ordinal)
                    .ok_or("pickup placement")?;
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                let target = WorldObjectTarget { placement, expected_revision: 0 };
                let command = admitted.continuity.next_command_id;
                let results = super::quest_callbacks_fixtures::wire_use_targets_retained(
                    &owner,
                    &mut admitted,
                    &[(command, &target), (command + 1, &target)],
                )
                .await?;
                if results[0].1 != UseDisposition::Committed {
                    return Err(format!("source pickup USE {chest:?} returned {:?}", results[0]).into());
                }
                assert_eq!(results[1].1, UseDisposition::Rejected, "a second USE must not mint again");
            }
            let bag = harness.root.read_character_backpack(&authority, fence.character_id)
                .await.map_err(debug)?.ok_or("backpack")?;
            let mut delivered: Vec<_> = bag
                .entries
                .iter()
                .map(|entry| (entry.item.definition.production_key.clone(), entry.item.quantity))
                .collect();
            delivered.sort();
            let mut expected: Vec<_> = chests
                .iter()
                .map(|&(_, _, item)| (format!("oteryn:item.tibia.i{item}"), 1))
                .collect();
            expected.sort();
            assert_eq!(delivered, expected);
            let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_reward_claims WHERE claim_production_key LIKE 'oteryn:quest-callback/dream-courts/%'")
                .fetch_one(&harness.pool).await?;
            assert_eq!(receipts, i64::try_from(chests.len())?);
            Ok(())
        }.await;
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    })
}
