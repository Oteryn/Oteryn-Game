use super::*;
use crate::durability::item_craft::{GatheringCraft, ItemCraftRequest};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::terrain_tool::{TerrainMutation, TerrainScope};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_items::fishing::GatheringAttempt;
use oteryn_gameplay_world_change::{counter::CounterKind, phase};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn thornfire_bucket_refill_and_extinction_are_atomic_and_replayable() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "thornfire_craft", true, false)
                    .await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Thornfire craft thread failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    reset();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let session = deps.admitted.game_session_id;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let weights = NativeItemWeights(native);
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[
            ("oteryn:item.tibia.i11466", 1),
            ("oteryn:item.tibia.i2873", 1),
        ],
    )
    .await?;
    for epoch in 1..=2_i64 {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,$4,$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,now(),'2031-06')")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind(native.source_digest().as_slice())
            .bind(format!("sha256:{}", "00".repeat(32))).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    h.root
        .world_changes(world, 1)
        .await?
        .ok_or("restored day")?;
    let membership = phase::membership().ok_or("membership")?;
    let complete = (1_u64 << membership.homes(phase::RESTORED).len()) - 1;
    sqlx::query("UPDATE game_world_change_counters SET state=jsonb_set(state,'{counts,0}',to_jsonb($2::bigint)) WHERE world_id=encode($1,'hex')::uuid AND change_key='thornfire'")
        .bind(world.as_bytes().as_slice()).bind(i64::try_from(complete)?).execute(&h.pool).await?;
    sqlx::query(
        "UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    assert_eq!(
        h.root
            .world_changes(world, 2)
            .await?
            .ok_or("burning day")?
            .thornfire_stage,
        phase::BURNING
    );

    let permit =
        crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(fence.runtime_scope)
            .await
            .map_err(debug)?;
    let perform = async |request| {
        h.root
            .craft_item(
                &permit, &authority, &h.node, fence, request, native, &weights, false,
            )
            .await
    };
    let definition = |item| TypedDefinitionRef {
        family: "Item".into(),
        production_key: format!("oteryn:item.tibia.i{item}"),
        revision_ref: "definition-r1".into(),
    };
    assert_eq!(
        perform(ItemCraftRequest {
            command: CommandRef::new(session, CommandId::new(900).map_err(debug)?),
            source: id(71),
            ingredient: Some(id(72)),
            tool: None,
            station: Some(definition(2873)),
            intent: vec![91, 0],
            gathering: None,
            enchanting: None,
        })
        .await?,
        Some(UseDisposition::Committed)
    );

    let live_id = async |appearance: u16| -> TestResult<[u8; 16]> {
        let bytes: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1 LIMIT 1")
            .bind(definition(appearance).production_key).fetch_one(&h.pool).await?;
        bytes.try_into().map_err(|_| "invalid Item identity".into())
    };
    let station = |source,
                   material,
                   position: phase::Position,
                   appearance,
                   id: u8|
     -> TestResult<ItemCraftRequest> {
        let mut placement = vec![0; 32];
        let key = (u64::from(position.0) << 32)
            | (u64::from(position.1) << 16)
            | (u64::try_from(position.2)? << 8);
        placement.extend_from_slice(&key.to_be_bytes());
        let attempt = GatheringAttempt {
            after: (appearance == phase::BOG).then_some(appearance),
            yield_item: phase::station_output(phase::BURNING, material, appearance),
            consumes_bait: true,
        };
        Ok(ItemCraftRequest {
            command: CommandRef::new(session, CommandId::new(900 + u64::from(id)).map_err(debug)?),
            source,
            tool: None,
            ingredient: None,
            station: Some(definition(appearance)),
            intent: vec![91, id],
            enchanting: None,
            gathering: Some(GatheringCraft {
                fishing_credit: None,
                scope: TerrainScope {
                    map_revision: format!("sha256:{}", "00".repeat(32)),
                    content_generation: native.source_digest(),
                    reset_epoch: 2,
                },
                mutation: TerrainMutation {
                    quest_catalogue: None,
                    tool: source,
                    tool_key: definition(material).production_key,
                    tool_revision: "definition-r1".into(),
                    placement,
                    expected_revision: 0,
                    before: u32::from(appearance),
                    after: attempt.after.map_or(0, u32::from),
                    decay: Vec::new(),
                },
                attempt,
                fishing_credit: None,
            }),
        })
    };
    let &(bog, _) = membership
        .stations
        .iter()
        .find(|(_, id)| *id == phase::BOG)
        .ok_or("bog")?;
    let refill = station(
        live_id(phase::EMPTY_BUCKET).await?,
        phase::EMPTY_BUCKET,
        bog,
        phase::BOG,
        1,
    )?;
    assert_eq!(perform(refill).await?, Some(UseDisposition::Committed));
    let filled = live_id(phase::FILLED_BUCKET).await?;
    let lifetime: i64=sqlx::query_scalar("SELECT duration_millis FROM game_spell_item_temporal_schedules WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(filled.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(lifetime, 3_600_000);
    let &(flame, appearance) = membership
        .stations
        .iter()
        .find(|(_, id)| *id != phase::BOG)
        .ok_or("flame")?;
    let extinguish = station(filled, phase::FILLED_BUCKET, flame, appearance, 2)?;
    assert_eq!(
        perform(extinguish.clone()).await?,
        Some(UseDisposition::Committed)
    );
    assert_eq!(perform(extinguish).await?, Some(UseDisposition::Committed));
    assert_eq!(
        h.root
            .world_changes(world, 2)
            .await?
            .ok_or("burning credit")?
            .counter_progress[CounterKind::Thornfire.index()][1],
        1
    );
    assert!(live_id(phase::EMPTY_BUCKET).await.is_ok());
    Ok(())
}
