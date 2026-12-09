//! The untagged Library chest mints the canonical numbered key through native USE.

use super::fixture::{Harness, debug, id, run};
use super::quest_callbacks_fixtures::wire_use_targets;
use super::quest_catalogue_chests_fixtures::cases_including;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::content::world_reward_claims::bind_embedded_reward_claims;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const CLAIM: &str = "oteryn:reward-claim.quest.key.id0909";

#[test]
fn r4_d01_the_secret_library_quest_key0909_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("library-key0909", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "library_key0909", false, false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result?;
            println!(
                "POSTGRES_CASE_COMPLETED r4_d01_the_secret_library_quest_key0909_use_refusal_and_replay"
            );
            Ok(())
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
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
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated_pin).await?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    let cases = cases_including(|key| key == CLAIM)?;
    let mut placements = cases.iter().filter(|case| case.claim == CLAIM);
    let expected = placements.next().ok_or("canonical numbered key")?;
    assert!(placements.next().is_none());
    let (x, y, floor) = expected.position;
    let source = Position { x, y, floor };
    let start = Position {
        x: source.x - 1,
        ..source
    };
    let world = super::qc_pinned_world::crop(native, start, &[source])?;
    let base = world.base();
    let tile = base
        .tile(source.x, source.y, source.floor)
        .ok_or("key source tile")?;
    let ordinal = super::qc_pinned_world::ordinal(tile, expected.appearance, None)?;
    assert!(
        tile.unique(ordinal).is_none(),
        "exercise the bare native source"
    );
    let key = oteryn_world_bundle::bundle::placement_key(source.floor, source.x, source.y, ordinal)
        .ok_or("key placement")?;
    let report = bind_embedded_reward_claims(base.as_ref(), &|_| true)?;
    let claim = report
        .served
        .iter()
        .find(|row| row.key.as_str() == CLAIM)
        .ok_or("bound canonical key claim")?;
    let [bound] = claim.placements.as_slice() else {
        return Err("expected one canonical key placement".into());
    };
    assert_eq!(bound.bundle_placement_key, key);
    let key_number = expected.key_number.ok_or("key number in canonical claim")?;
    assert_eq!(bound.placement.key_number.map(i32::from), Some(key_number));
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
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    let weights = NativeItemWeights(native);
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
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
    h.root
        .grant_starter_items(&authority, &h.node, &fence, &weights, &template)
        .await
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    deps.bind_lease(fence).await?;

    let target = |key: u64| {
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        WorldObjectTarget {
            placement,
            expected_revision: 0,
        }
    };
    let chest = target(key);
    let ground = target(
        oteryn_world_bundle::bundle::placement_key(source.floor, source.x, source.y, 0)
            .ok_or("wrong ordinal placement")?,
    );
    for cold in [false, true] {
        let mut owner = deps.owner(h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        let result = wire_use_targets(
            &owner,
            admitted,
            &[(1, &ground), (2, &chest), (2, &chest), (3, &chest)],
        )
        .await?;
        assert_eq!(result.len(), 4);
        assert_ne!(result[0].1, UseDisposition::Committed, "wrong ordinal");
        assert_eq!(
            result[1..],
            [
                (CommandStatus::Accepted, UseDisposition::Committed),
                (CommandStatus::DuplicateReplay, UseDisposition::Committed),
                (CommandStatus::Accepted, UseDisposition::NothingToUse),
            ],
            "cold={cold}"
        );
    }

    let keys: Vec<(String, i64, i32)> = sqlx::query_as(
        "SELECT i.definition_production_key, r.quantity, k.key_number
             FROM game_reward_claim_mint_receipts r
             JOIN game_item_instances i USING (item_instance_id)
             JOIN game_item_keys k USING (item_instance_id)
             WHERE r.claim_production_key=$1",
    )
    .bind(CLAIM)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        keys,
        [(
            expected.root.clone(),
            i64::from(expected.quantity),
            key_number
        )]
    );
    Ok(())
}
