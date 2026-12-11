//! Same-instance rotation under the real PostgreSQL item owner.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_rotate::ChannelRotateTarget;
use crate::durability::terrain_tool::TerrainScope;
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::item_rotate::{self as wire, UseDisposition as Reply};
use oteryn_protocol_oteryn::world_object::UseTarget;

#[test]
fn generic_item_rotate_postgres_preserves_custody_count_and_fences_replay() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("ordinary-item-rotate", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "ordinary_item_rotate", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        deps.initialize(&owner).await;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native")?;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(fence.character_id.as_bytes().as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        let scope = TerrainScope {
            map_revision: "map-1".into(),
            content_generation: native.source_digest(),
            reset_epoch: 0,
        };
        let chair = "oteryn:item.tibia.i2358";
        let successor = crate::durability::item_rotate::rotation_successor(
            native,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: chair.into(),
                revision_ref: "definition-r1".into(),
            },
        )
        .ok_or("content rotation")?;
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for (item, key) in [
            (70, "oteryn:item.tibia.i2854"),
            (71, chair),
            (72, chair),
            (73, chair),
        ] {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
                .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(key).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($1,'hex')::uuid)")
            .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,
            runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,
            native_room_placement_context,stack_ordinal)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,
             int4send(6)||int4send(0)||int2send(-7::smallint),decode('01','hex'),'map-1','definition-r1',
             decode('01','hex'),nextval('game_item_ground_stack_ordinal_seq'))")
            .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(fence.scope_ownership_generation.get().to_string()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,encode($1,'hex')::uuid)")
            .bind(id(73).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id)
            VALUES(encode($1,'hex')::uuid,123,encode($1,'hex')::uuid)",
        )
        .bind(id(73).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        let permit = owner.optional_spell_lane_permit().await.ok_or("Channel lane")?;
        let rotate = async |command, item, origin, fence| -> TestResult<Reply> {
            let command = CommandRef::new(
                deps.admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            );
            let intent = wire::encode(&UseTarget::Item(
                std::num::NonZeroU64::new(u64::from(item)).ok_or("handle")?,
            ))
            .map_err(debug)?;
            Ok(harness
                .root
                .rotate_channel_item(
                    &permit,
                    &authority,
                    owner.holder,
                    fence,
                    command,
                    scope.clone(),
                    oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
                    intent,
                    ChannelRotateTarget::Instance {
                        item: id(item),
                        origin,
                    },
                    native,
                )
                .await?)
        };
        assert_eq!(rotate(1, 72, (10, 0, -7), fence).await?, Reply::TooFar);
        assert_eq!(rotate(1, 72, (7, 0, -7), fence).await?, Reply::Committed);
        assert_eq!(rotate(1, 72, (7, 0, -7), fence).await?, Reply::Committed);
        assert_eq!(rotate(2, 71, (7, 0, -7), fence).await?, Reply::Committed);
        let mut replaced = fence;
        replaced.connection_generation =
            crate::foundation::ConnectionGeneration::new(fence.connection_generation.get() + 1)
                .map_err(debug)?;
        super::set_receipt_replay_generation(&harness.pool, fence, replaced.connection_generation.get()).await?;
        let blocker = super::lock_character_root(&harness.pool).await?;
        assert_eq!(rotate(1, 72, (7, 0, -7), fence).await?, Reply::Committed);
        assert_eq!(rotate(1, 72, (7, 0, -7), replaced).await?, Reply::StaleState);
        blocker.rollback().await?;
        super::set_receipt_replay_generation(&harness.pool, fence, fence.connection_generation.get()).await?;
        assert_eq!(
            rotate(3, 71, (7, 0, -7), replaced).await?,
            Reply::StaleState
        );
        assert_eq!(rotate(4, 73, (7, 0, -7), fence).await?, Reply::NotPossible);
        // Exercise the guard independently of the Rust preflight's key check.
        let applied: bool = sqlx::query_scalar(
            "SELECT game_generic_rotate_item(encode($1,'hex')::uuid,5,$2::text::numeric,
              encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,
              1,$7,'definition-r1',$8,'definition-r1','map-1',NULL,decode('ab','hex'))",
        )
        .bind(fence.game_session_id.as_bytes().as_slice())
        .bind(fence.connection_generation.get().to_string())
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(id(42).as_slice())
        .bind(id(43).as_slice())
        .bind(id(73).as_slice())
        .bind(chair)
        .bind(&successor.production_key)
        .fetch_one(&harness.pool)
        .await?;
        assert!(!applied, "a keyed instance cannot change definition in SQL");
        for item in [71, 72] {
            let state: (String, i64, String) = sqlx::query_as(
                "SELECT definition_production_key,quantity,state_revision::text
                 FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(item).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(state, (successor.production_key.clone(), 1, "2".into()));
        }
        let locations:(i64,i64,i64)=sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid),
              (SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id=encode($2,'hex')::uuid),
              (SELECT count(*) FROM game_generic_item_rotate_receipts)",
        ).bind(id(71).as_slice()).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(locations, (1, 1, 2));
        drop(permit);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
