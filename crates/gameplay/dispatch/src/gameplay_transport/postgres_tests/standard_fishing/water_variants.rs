use super::*;

#[test]
fn twisted_waters_wire_debits_corpse_and_replays_one_contribution() -> TestResult {
    run_gathering(4178, LakeState::Clean.water(), None, None, true)
}

#[test]
fn twisted_waters_wire_spends_water_and_worm_and_records_shimmer_catch() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering(3483, water, Some(water - 3), Some(12557), true)
}

#[test]
fn mechanical_dirty_water_can_spend_worm_without_a_catch() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering_at(9306, water, Some(water - 3), None, true, false, SculptureSetup::Base)
}

#[test]
fn shimmer_cooldown_blocks_second_catch_inside_window() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering_at(9306, water, Some(water - 3), Some(12557), true, false, SculptureSetup::ShimmerCoolingDown)
}

#[test]
fn shimmer_cooldown_allows_catch_after_window() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering_at(9306, water, Some(water - 3), Some(12557), true, false, SculptureSetup::ShimmerCooldownExpired)
}

#[test]
fn twisted_waters_wire_miss_spends_water_and_worm() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering(3483, water, Some(water - 3), None, true)
}

#[test]
fn twisted_waters_wire_spent_water_refuses_a_cast() -> TestResult {
    let spent = LakeState::Dirty.water() - 3;
    run_gathering(3483, spent, Some(spent), None, false)
}

pub(super) async fn seed_day(
    h: &Harness,
    world: crate::foundation::WorldId,
    water: u16,
    map_revision: &str,
) -> TestResult {
    let mut day = crate::durability::world_event::changes::roll(world, 0, 0)?;
    day.world_counters = false;
    day.lake_state = if water == LakeState::Clean.water() {
        LakeState::Clean
    } else {
        LakeState::Dirty
    };
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        SELECT world_id,0,$2,$3,server_artifact_digest,client_artifact_digest,frame_binding_digest,
               'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06'
        FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND activation_sequence=1
        ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).bind([1u8;32].as_slice()).bind(map_revision).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0) ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_change_days(world_id,reset_epoch,decision) VALUES(encode($1,'hex')::uuid,0,$2)")
        .bind(world.as_bytes().as_slice()).bind(serde_json::to_value(day)?).execute(&h.pool).await?;
    if day.lake_state == LakeState::Clean {
        sqlx::query("INSERT INTO game_world_change_tallies VALUES(encode($1,'hex')::uuid,0,'corpses',$2::text::numeric)")
            .bind(world.as_bytes().as_slice()).bind((CORPSE_POLLUTION - 1).to_string()).execute(&h.pool).await?;
    }
    Ok(())
}

pub(super) async fn assert_deposit(h: &Harness) -> TestResult {
    let (quantity, lifecycle): (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i4178'").fetch_one(&h.pool).await?;
    assert_eq!((quantity, lifecycle), (0, 2));
    let (count, tally): (i64, i64) = sqlx::query_as(
        "SELECT count(*),max(resulting_tally)::bigint FROM game_world_change_contributions WHERE resource='corpses'",
    ).fetch_one(&h.pool).await?;
    assert_eq!((count, u64::try_from(tally)?), (1, CORPSE_POLLUTION));
    let world = crate::foundation::WorldId::decode(&id(42))
        .map_err(debug)?;
    let day = h.root.world_changes(world, 0).await?.ok_or("current day")?;
    assert_eq!(day.lake_state, LakeState::Clean);
    Ok(())
}

pub(super) async fn assert_catch(h: &Harness, legacy_receipt: bool) -> TestResult {
    let recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_twisted_water_catches c JOIN game_item_craft_records r USING(transaction_id) WHERE c.character_id=r.character_id AND r.outputs->0->>'key'='oteryn:item.tibia.i12557')",
    ).fetch_one(&h.pool).await?;
    assert_eq!(recorded, legacy_receipt);
    let cooldown: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_fishing_shimmer_cooldowns c
         JOIN game_item_craft_records r USING(character_id)
         WHERE c.available_at > clock_timestamp() AND r.outputs->0->>'key'='oteryn:item.tibia.i12557')",
    ).fetch_one(&h.pool).await?;
    assert!(cooldown);
    let progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress WHERE achievement_key='oteryn:achievement/biodegradable'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(progress, 1);
    Ok(())
}

pub(super) async fn assert_next_save(h: &Harness, world: crate::foundation::WorldId) -> TestResult {
    for (epoch, expected) in [(1_i64, LakeState::Dirty), (2, LakeState::Clean)] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) SELECT world_id,$2,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at+($2 * interval '1 day'),reset_month FROM game_world_reset_epochs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2 WHERE world_id=encode($1,'hex')::uuid")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
        let day = h
            .root
            .world_changes(world, u64::try_from(epoch)?)
            .await?
            .ok_or("saved day")?;
        assert_eq!(day.lake_state, expected);
    }
    Ok(())
}

pub(super) async fn river_reset(
    h: &Harness,
    world: crate::foundation::WorldId,
    first: u64,
    map_revision: &str,
) -> TestResult<u64> {
    use oteryn_gameplay_world_change::recipes::Selected;
    let epoch = (first..first + 1_000)
        .find(|epoch| {
            Selected::roll(world.as_bytes(), *epoch).is_ok_and(|selected| {
                selected
                    .active()
                    .any(|(definition, _)| definition.key == "river_runs_deep")
            })
        })
        .ok_or("flowing Zao river epoch")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'1970-01-01T09:00:00Z','1970-01')")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind([7_u8;32].as_slice()).bind(map_revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut *tx).await?;
    crate::durability::world_event::changes::finalize_reset_for_test(&mut tx, world, epoch).await?;
    tx.commit().await?;
    Ok(epoch)
}

#[test]
fn daily_variant_river_fishing_spends_bait_and_replays_the_single_sandfish() -> TestResult {
    run_gathering_at(
        3483,
        13989,
        Some(13988),
        Some(oteryn_gameplay_items::fishing::SANDFISH),
        true,
        false,
        SculptureSetup::Base,
    )
}
#[test]
fn daily_variant_river_fishing_spends_bait_without_a_sandfish() -> TestResult {
    run_gathering_at(
        3483,
        13989,
        Some(13988),
        None,
        true,
        false,
        SculptureSetup::Base,
    )
}
#[test]
fn daily_variant_river_fishing_refuses_a_mechanical_cast_after_reset() -> TestResult {
    run_gathering_at(
        9306,
        13989,
        Some(13989),
        None,
        false,
        false,
        SculptureSetup::RiverRetired,
    )
}
#[test]
fn daily_variant_river_fishing_refuses_a_cast_on_spent_projected_water() -> TestResult {
    run_gathering_at(3483, 13988, Some(13988), None, false, false, SculptureSetup::Base)
}
pub(super) async fn fish_corpse(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    expected_yield: u16,
) -> TestResult {
    use crate::durability::item_mint::{
        CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintOutcome,
        ItemMintRequest, TypedDefinitionRef,
    };
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_view::ItemKey;
    use std::num::NonZeroU64;

    super::super::maintain_ready(owner.root).await?;
    let inventory = owner
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await?;
    let rod = inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .find(|entry| entry.item.definition.production_key == "oteryn:item.tibia.i3483")
        .ok_or("carried rod")?
        .item
        .item_instance_id;
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i9582".into(),
        revision_ref: "definition-r1".into(),
    };
    let native = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .ok_or("active loot table")?;
    let race = native
        .reward_table()
        .row("oteryn:creature.water_elemental")
        .map_err(debug)?
        .race
        .clone()
        .ok_or("water elemental race")?;
    let cause = ItemMintCause::for_test(
        owner.world_id,
        owner.channel_id,
        fence.scope_ownership_generation,
        819,
        1,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    )
    .with_corpse_race(race)
    .map_err(debug)?;
    let (map_digest, content_digest, frame_digest) = {
        let runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin();
        (
            pin.map_revision_digest(),
            pin.server_artifact_digest(),
            pin.frame_binding_digest(),
        )
    };
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause,
                item: definition,
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7),
                    corpse_ref: vec![5; 16],
                    map_revision: crate::durability::map_item_mint_audit::map_revision_of(
                        &map_digest,
                    ),
                    content_revision: crate::durability::map_item_mint_audit::map_revision_of(
                        &content_digest,
                    ),
                    native_room_placement_context: frame_digest.to_vec(),
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await?;
    let permit = candidate.fresh_death_lane_permit().await;
    let ItemMintOutcome::Committed(minted) = owner
        .root
        .commit_corpse_mint(
            &permit,
            owner.character,
            &harness.node,
            &mut candidate,
            id(41),
        )
        .await?
    else {
        return Err("water elemental corpse was not minted".into());
    };
    drop(permit);
    let corpse = minted.item_instance_id;
    let intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            NonZeroU64::new(2).ok_or("target handle")?,
        )),
        use_with_position: None,
    };
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    use sha2::{Digest, Sha256};
    let command_id = (940_u64..4_000)
        .find(|candidate| {
            let digest = Sha256::new()
                .chain_update(fence.game_session_id.as_bytes())
                .chain_update(candidate.to_be_bytes())
                .chain_update(corpse)
                .finalize();
            let mut occurrence = [0; 16];
            occurrence.copy_from_slice(&digest[..16]);
            // Last of the five ordinary trash outcomes: 90% / 5 of all draws.
            deterministic_decision_u64(
                &GameplayDecisionRoot::from_bytes(native.source_digest()),
                DecisionOccurrenceId::from_bytes(occurrence),
                "oteryn.corpse-fishing.v1",
                0,
            )
            .is_ok_and(|roll| roll % 6000 >= 4920)
        })
        .ok_or("deterministic trash-tier corpse draw")?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let first = owner
        .use_cooking_conversion(
            actor,
            command,
            intent.clone(),
            Some(ItemKey::Instance(rod)),
            Some(ItemKey::Instance(corpse)),
        )
        .await
        .ok_or("corpse fishing disposition")?;
    assert_eq!(first.disposition, UseDisposition::Committed);
    let replay = owner
        .use_cooking_conversion(actor, command, intent, None, None)
        .await
        .ok_or("corpse fishing replay disposition")?;
    assert_eq!(replay.disposition, UseDisposition::Committed);
    let (key, revision): (String, String) = sqlx::query_as(
        "SELECT definition_production_key,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(corpse.as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(key, "oteryn:item.tibia.i9583");
    assert_eq!(revision, "2");
    let reached: bool = sqlx::query_scalar(
        "SELECT game_ordinary_corpse_skinning_reached(item_instance_id,1,definition_production_key,
            definition_revision_ref,state_revision,last_transaction_id)
         FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(corpse.as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert!(
        reached,
        "spent remains must retain the original decay chain"
    );
    let craft_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records WHERE NOT consume_source")
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(craft_count, 1);
    let outputs: serde_json::Value = sqlx::query_scalar(
        "SELECT outputs FROM game_item_craft_records WHERE recipe='oteryn:fishing.corpse'",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(outputs.as_array().ok_or("corpse craft outputs")?.len(), 1);
    assert_eq!(
        outputs[0]["key"],
        format!("oteryn:item.tibia.i{expected_yield}")
    );
    Ok(())
}

#[test]
fn fishing_sources_owned_elemental_remains_are_spent_once_without_bait() -> TestResult {
    run_gathering_at(
        3483,
        9582,
        Some(9583),
        Some(3578),
        true,
        false,
        SculptureSetup::Base,
    )
}

#[test]
fn fishing_sources_mechanical_shallows_and_drain_replay_the_exact_spent_appearance() -> TestResult {
    for (target, spent) in [(629, 4809), (21312, 21314)] {
        run_gathering_at(
            9306,
            target,
            Some(spent),
            Some(9307),
            true,
            true,
            SculptureSetup::Base,
        )?;
    }
    Ok(())
}

#[test]
fn fishing_sources_dirty_loot_uses_the_weighted_table_without_bait() -> TestResult {
    run_gathering_at(
        3483,
        12560,
        Some(12560),
        Some(3578),
        true,
        false,
        SculptureSetup::Base,
    )
}

#[test]
fn fishing_sources_desert_water_yields_sandfish_on_the_four_percent_tier() -> TestResult {
    run_gathering_at(
        3483,
        13988,
        Some(13989),
        Some(13992),
        true,
        false,
        SculptureSetup::AuthoredDesert,
    )
}

#[test]
fn fishing_sources_spent_desert_water_cannot_yield_fish() -> TestResult {
    run_gathering_at(
        3483,
        13989,
        Some(13989),
        None,
        false,
        false,
        SculptureSetup::AuthoredDesert,
    )
}
