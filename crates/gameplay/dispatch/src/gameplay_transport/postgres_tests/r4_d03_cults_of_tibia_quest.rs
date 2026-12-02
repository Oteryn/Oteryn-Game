//! Petrified Scream delivery from the retained, untagged Cults chest.
use super::fixture::{Harness, debug, id};
use super::quest_callbacks_fixtures::wire_use_targets;
use super::questpc8_authored_programmes_fixtures::object_target;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{CommandStatus, world_object::UseDisposition};

const CLAIM: &str = "oteryn:reward-claim.kv.petrified_scream_quest";
const CHEST: TilePos = TilePos {
    x: 32739,
    y: 31426,
    floor: -8,
};
const APPROACH: TilePos = TilePos { y: 31427, ..CHEST };
const ORDINAL: u8 = 3;

#[test]
fn r4_d03_cults_petrified_scream_retained_chest_use_replay_and_restart() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let harness = Harness::create_quest_reward(admin, "r4_d03_cults_chest", false).await?;
        let result = exercise(&harness).await;
        let cleanup = harness.cleanup().await;
        result?;
        cleanup
    })
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native content")?;
    let world = super::source_world_crop::world(CHEST, APPROACH, APPROACH, native)?;
    let tile = world
        .base()
        .tile(CHEST.x, CHEST.y, CHEST.floor)
        .ok_or("retained Cults chest tile")?;
    assert_eq!(tile.appearance(ORDINAL), Some(2472));
    assert!((0..=ORDINAL).all(|index| tile.unique(index).is_none()));

    let frame = world.frame_binding_digest(world_id);
    let position = MovementLocalPosition {
        x: i32::from(APPROACH.x),
        y: i32::from(APPROACH.y),
        floor: -i16::from(APPROACH.floor),
    };
    let runtime_pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (position.x, position.y, position.floor),
    );
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        harness,
        &runtime_pin,
        &runtime_pin,
        world.map_revision(),
    )
    .await?;
    let deps = Dependencies::with_content(
        runtime_pin,
        activated.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(deps.actor, position)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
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
    harness
        .root
        .grant_starter_items(
            &authority,
            &harness.node,
            &fence,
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

    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    for cold in [false, true] {
        let mut owner = deps.owner(harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(catalogue.clone());
        let mut connection = deps.admitted;
        connection.first_entry = FirstEntryOutcome::Positioned;
        connection.item_fence = Some(fence);
        owner.admit_progression_session(&mut connection).await;
        owner.admit_quest_session(&connection).await;
        deps.initialize(&owner).await;
        let target = object_target(&owner, CHEST, ORDINAL)?;
        let wrong = object_target(&owner, CHEST, ORDINAL - 1)?;
        let last = if cold { 3 } else { 2 };
        let results = wire_use_targets(
            &owner,
            connection,
            &[(1, &wrong), (2, &target), (last, &target)],
        )
        .await?;
        assert_ne!(results[0].1, UseDisposition::Committed);
        assert_eq!(
            results[1],
            (CommandStatus::Accepted, UseDisposition::Committed)
        );
        let expected = if cold {
            (CommandStatus::Accepted, UseDisposition::NothingToUse)
        } else {
            (CommandStatus::DuplicateReplay, UseDisposition::Committed)
        };
        assert_eq!(results[2], expected);
        let delivered: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity::bigint
             FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING (item_instance_id)
             WHERE r.claim_production_key=$1",
        )
        .bind(CLAIM)
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(delivered, vec![("oteryn:item.tibia.i10420".to_owned(), 5)]);
    }
    Ok(())
}
