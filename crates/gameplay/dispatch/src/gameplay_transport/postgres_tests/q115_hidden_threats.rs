//! Hidden Threats carried transformations through the production USE dispatcher.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};

#[test]
fn q115_hidden_threats_polish_and_merge_keep_selected_target_and_replay() -> TestResult {
    run_case(false)
}

#[test]
fn q115_hidden_threats_rejects_invalid_operands_without_partial_mutation() -> TestResult {
    run_case(true)
}

fn run_case(refuse: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20)
        .spawn(move || scenario(refuse).map_err(|error| error.to_string()))?
        .join().map_err(|_| "Hidden Threats scenario panic")??;
    Ok(())
}

fn scenario(refuse: bool) -> TestResult {
    run(async move |admin| {
        let harness = Harness::create_with_admission_seed(
            admin,
            "q115_hidden_threats",
            true,
            false,
        )
        .await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let oven = "oteryn:item.tibia.i2535";
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (oven, reference(oven).ok_or("oven")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (6, 0, 7),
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
            content_pin,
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
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        let content: String = sqlx::query_scalar("SELECT content_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state(&content).map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
        let mut seed = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
        sqlx::query(include_str!("../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"))
            .bind(id(41).as_slice()).execute(&mut *seed).await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,'oteryn:quest.tibia_tales',3,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice())
            .bind("oteryn:quest-progress/quest/u11_50/hidden_threats/quest_line")
            .execute(&mut *seed).await?;
        seed.commit().await?;
        owner.refresh_quest_session(fence.game_session_id, true).await;
        let entries = [
            ("oteryn:item.tibia.i27270", 1),
            ("oteryn:item.tibia.i27261", 1),
            ("oteryn:item.tibia.i27266", 1),
            ("oteryn:item.tibia.i27266", 1),
            ("oteryn:item.tibia.i27265", 1),
        ];
        super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        let use_pair = async |command_id, source: u8, target: u8, replay: bool| -> TestResult<UseDisposition> {
            let intent = UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::new(u64::from(source)).ok_or("source")?),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Item(ItemHandle::new(u64::from(target)).ok_or("target")?)),
                use_with_position: None,
            };
            let command = UseCommand { game_session_id: fence.game_session_id, command_id, item_fence: Some(fence) };
            let result = owner.use_craft(
                deps.actor, command, intent,
                (!replay).then_some(ItemKey::Instance(id(source))),
                (!replay).then_some(ItemKey::Instance(id(target))),
            ).await.ok_or("carried quest recipe dispatch")?;
            Ok(result.disposition)
        };
        if refuse {
            assert_ne!(use_pair(1, 73, 73, false).await?, UseDisposition::Committed);
            assert_ne!(use_pair(2, 74, 72, false).await?, UseDisposition::Committed);
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
                .fetch_one(&harness.pool).await?;
            assert_eq!(count, 0);
            let source_quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(74).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(source_quantity, 1);
            return Ok(());
        }
        assert_eq!(use_pair(1, 71, 72, false).await?, UseDisposition::Committed);
        assert_eq!(use_pair(1, 71, 72, true).await?, UseDisposition::Committed);
        assert_eq!(use_pair(2, 74, 75, false).await?, UseDisposition::Committed);
        assert_eq!(use_pair(2, 74, 75, true).await?, UseDisposition::Committed);
        assert_ne!(use_pair(2, 73, 75, false).await?, UseDisposition::Committed);
        let read = async |number| -> TestResult<(String, i64)> {
            Ok(sqlx::query_as("SELECT definition_production_key,quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
               .bind(id(number).as_slice()).fetch_one(&harness.pool).await?)
        };
        assert_eq!(read(71).await?, (entries[0].0.into(), 1));
        assert_eq!(read(72).await?, ("oteryn:item.tibia.i27263".into(), 1));
        assert_eq!(read(73).await?, (entries[2].0.into(), 1));
        assert_eq!(read(74).await?, (entries[3].0.into(), 0));
        assert_eq!(read(75).await?, ("oteryn:item.tibia.i27267".into(), 1));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions").fetch_one(&harness.pool).await?;
        assert_eq!(count, 3);
        Ok(())
    })
}
