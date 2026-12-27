//! Dream Courts pickup rewards through retained map placements and literal USE.
use super::fixture::{Harness, debug, id, run};
use super::qcx_dream_courts_world::retained_world;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, load};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[test]
fn labyrinth_supplies_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "labyrinth_supplies_full_journey";
    let started = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            let rows = load()?;
            let supply = |suffix: &str| {
                rows.iter()
                    .find(|row| row.key.ends_with(suffix))
                    .ok_or("supply callback")
            };
            let mushroom = supply("dream-courts/colourful-mushroom")?;
            let book = supply("dream-courts/anatomy-book")?;
            // Fandom's route first. Crystal also allows collecting the book first.
            journey(mushroom, book, supply("dream-courts/anatomy-book-last")?)?;
            journey(
                book,
                mushroom,
                supply("dream-courts/colourful-mushroom-last")?,
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn journey(first: &Callback, second: &Callback, last: &Callback) -> TestResult {
    assert_eq!(first.quest, last.quest);
    assert_eq!(second.quest, last.quest);
    assert_eq!(second.selector, last.selector);
    assert_eq!(second.effects.item_reward, last.effects.item_reward);
    assert!(!first.completes && last.completes);
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "dream_supplies", false, false).await?;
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
        let approach = |row: &Callback| {
            let p = row
                .selector
                .native
                .as_ref()
                .ok_or("supply placement")?
                .position;
            retained_world((p.x, p.y, p.floor), native)
        };
        let world = approach(first)?;
        let next = approach(last)?.start();
        let start = world.start();
        let cells = world
            .movement_cells(deps.room.movement_cells())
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
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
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

            let target = |row: &Callback| -> TestResult<WorldObjectTarget> {
                let selector = row.selector.native.as_ref().ok_or("native supply")?;
                let p = selector.position;
                let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, selector.ordinal)
                    .ok_or("supply placement")?;
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                Ok(WorldObjectTarget { placement, expected_revision: 0 })
            };
            let first_target = target(first)?;
            let last_target = target(last)?;
            let stages = [first, last];
            for (command, object, expected, claimed) in [
                (1, &last_target, UseDisposition::TooFar, 0), // too far away
                (2, &first_target, UseDisposition::Committed, 1),
                (3, &first_target, UseDisposition::Rejected, 1),
                (4, &last_target, UseDisposition::Committed, 2),
                (5, &last_target, UseDisposition::Rejected, 2),
            ] {
                if command == 4 {
                    // Arrange only the approach to the next retained map object.
                    // Both USE commands still have to pass the server's reach check.
                    let actor = admitted.runtime_actor.ok_or("supply collector")?;
                    let mut runtime = owner.runtime.lock().await;
                    let context = runtime.encounter_position_context();
                    let (carrier, continuity) = runtime.encounter_parts_mut();
                    let before = carrier.read_position(continuity, actor.0).map_err(debug)?;
                    carrier.compare_commit_position(
                        continuity,
                        before,
                        context,
                        crate::domain::carrier_values::LocalPosition {
                            x: i32::from(next.x),
                            y: i32::from(next.y),
                            floor: -i16::from(next.floor),
                        },
                    ).map_err(debug)?;
                }
                let results = super::quest_callbacks_fixtures::wire_use_targets_retained(
                    &owner, &mut admitted, &[(command, object)]
                ).await?;
                assert_eq!(results[0].1, expected, "USE {command}");
                let completed: Option<bool> = sqlx::query_scalar(
                    "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1"
                ).bind(&first.quest).fetch_optional(&harness.pool).await?;
                assert_eq!(completed, (claimed > 0).then_some(claimed == stages.len()));
                let bag = harness.root.read_character_backpack(&authority, fence.character_id)
                    .await.map_err(debug)?.ok_or("backpack")?;
                assert_eq!(bag.entries.len(), claimed);
                for (index, row) in stages.iter().enumerate() {
                    let track = row.storage.iter().find(|s| !s.preserve).ok_or("claim track")?;
                    let value: Option<i64> = sqlx::query_scalar(
                        "SELECT value FROM game_character_quest_tracks WHERE track_key=$1"
                    ).bind(&track.track).fetch_optional(&harness.pool).await?;
                    let initial = catalogue.catalogue().track(&track.track).ok_or("supply track")?.initial;
                    let expected_value = if index < claimed { track.set } else { initial };
                    assert_eq!(value, (claimed > 0).then_some(expected_value), "{}", row.key);
                    let receipt: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1"
                    ).bind(&row.key).fetch_one(&harness.pool).await?;
                    assert_eq!(receipt, i64::from(index < claimed));
                    if index < claimed {
                        let reward = row.effects.item_reward.as_ref().ok_or("supply reward")?;
                        let item = bag.entries.iter().find(|entry| entry.item.definition.production_key == reward.item)
                            .ok_or("missing supply")?;
                        assert_eq!(item.item.quantity, u32::from(reward.count));
                    }
                }
            }
            Ok(())
        }.await;
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    })
}
