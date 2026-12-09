use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const CLAIM: &str = "oteryn:reward-claim.quest.u7_8.oriental_outfits.coral_comb";

#[test]
fn r4_d05_oriental_outfits_coral_comb_uses_retained_chest_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("oriental-outfits-coral-comb", || {
        routed_claim()
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED r4_d05_oriental_outfits_coral_comb_uses_retained_chest_once"
    );
    Ok(())
}

fn routed_claim() -> TestResult {
    let mut cases = super::quest_catalogue_chests_fixtures::cases_including(|key| key == CLAIM)?
        .into_iter()
        .filter(|case| case.claim == CLAIM);
    let case = cases.next().ok_or("canonical Coral Comb claim")?;
    assert!(case.servable && cases.next().is_none());
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "coral_comb", false, false).await?;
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
        let (x, y, floor) = case.position;
        // The retained tile immediately west of the chest is bare ground.
        let entry = TilePos {
            x: x.checked_sub(1).ok_or("approach x")?,
            y,
            floor,
        };
        let chest = TilePos { x, y, floor };
        let world = super::source_world_crop::world(entry, chest, entry, native)?;
        let tile = world
            .base()
            .tile(x, y, floor)
            .ok_or("retained chest tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, case.appearance, None)?;
        assert!(
            (0..tile.depths().len()).all(|index| {
                u8::try_from(index).is_ok_and(|index| tile.unique(index).is_none())
            }),
            "this case must exercise the alias on the untagged native map"
        );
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
                    x: i32::from(entry.x),
                    y: i32::from(entry.y),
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
        deps.bind_lease(fence).await?;
        let target_at = |ordinal| -> TestResult<WorldObjectTarget> {
            let key = oteryn_world_bundle::bundle::placement_key(floor, x, y, ordinal)
                .ok_or("retained placement key")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            Ok(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })
        };
        assert_ne!(ordinal, 0, "the ground entry is a distinct target");
        let wrong = target_at(0)?;
        let target = target_at(ordinal)?;
        let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
            world.base().as_ref(),
            &|item| {
                native
                    .item_policy(item.key().as_str(), item.revision().as_str())
                    .is_some_and(|policy| policy.record().admission.materializable)
            },
        )?;
        let bound = report
            .served
            .iter()
            .find(|row| row.key.as_str() == CLAIM)
            .ok_or("embedded Coral Comb alias must bind on the retained map")?;
        assert_eq!(bound.placements.len(), 1);
        assert_eq!(
            Some(bound.placements[0].bundle_placement_key),
            oteryn_world_bundle::bundle::placement_key(floor, x, y, ordinal)
        );
        let outcome: TestResult = async {
            let use_targets = super::quest_callbacks_fixtures::wire_use_targets;
            for cold in [false, true] {
                let mut owner = deps.owner(&harness, &authority);
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                owner.admit_progression_session(&mut admitted).await;
                owner.admit_quest_session(&admitted).await;
                deps.initialize(&owner).await;
                if cold {
                    assert_eq!(
                        use_targets(&owner, admitted, &[(1, &wrong), (2, &target)]).await?,
                        [
                            (CommandStatus::Accepted, UseDisposition::NothingToUse),
                            (CommandStatus::Accepted, UseDisposition::Committed),
                        ]
                    );
                } else {
                    assert_eq!(
                        use_targets(
                            &owner,
                            admitted,
                            &[(1, &wrong), (2, &target), (2, &target), (3, &target)],
                        )
                        .await?,
                        [
                            (CommandStatus::Accepted, UseDisposition::NothingToUse),
                            (CommandStatus::Accepted, UseDisposition::Committed),
                            (CommandStatus::DuplicateReplay, UseDisposition::Committed),
                            (CommandStatus::Accepted, UseDisposition::NothingToUse),
                        ]
                    );
                }
                let receipts: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key, i.quantity \
                     FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING (item_instance_id) \
                     WHERE r.claim_production_key=$1",
                )
                .bind(CLAIM)
                .fetch_all(&harness.pool)
                .await?;
                assert_eq!(receipts, [(case.root.clone(), i64::from(case.quantity))]);
                let bag = harness
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .ok_or("backpack")?;
                assert_eq!(bag.entries.len(), 1);
                assert_eq!(bag.entries[0].item.definition.production_key, case.root);
            }
            Ok(())
        }
        .await;
        drop(authority);
        drop(seal);
        let cleanup = harness.cleanup().await;
        outcome.and(cleanup)
    })
}
