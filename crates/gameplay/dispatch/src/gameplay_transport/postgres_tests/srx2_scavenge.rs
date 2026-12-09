//! P01: normal composed tool use commits a minted source corpse exactly once.
use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintOutcome,
    ItemMintRequest, TypedDefinitionRef,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};

#[test]
fn srx2_scavenge_production_use_minted_corpse_atomic_replay_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(Case::Scavenge).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "scavenge PG panic")??;
    eprintln!(
        "SRX2_SCAVENGE_PG_EXECUTED elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

#[test]
fn rottin_rabbit_skinning_uses_mature_corpse_and_keeps_decay_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let started = std::time::Instant::now();
    eprintln!("POSTGRES_CASE_STARTED rottin-rabbit-skinning");
    let result = scenario_thread::run("rottin-rabbit-skinning", || scenario(Case::Rabbit));
    eprintln!(
        "POSTGRES_CASE_COMPLETED rottin-rabbit-skinning duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

#[test]
fn item_use_stale_fence_rejects_crusher_and_skinning() -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    scenario_thread::run("item-use-stale-fence", || scenario(Case::StaleFence))
}

enum Case {
    Scavenge,
    Rabbit,
    StaleFence,
}

fn scenario(case: Case) -> TestResult {
    let rabbit = matches!(case, Case::Rabbit);
    let stale_fence = matches!(case, Case::StaleFence);
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "srx2_scavenge", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        if stale_fence {
            super::atelier_fixtures::fixture::eligible(&harness.pool).await?;
        }
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = if rabbit {
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        } else {
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            )
        };
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let station = "oteryn:item.tibia.i3600";
        let bag = "oteryn:item.tibia.i2854";
        let tool = "oteryn:item.tibia.i5908";
        for key in [
            tool,
            station,
            "oteryn:item.tibia.i5969",
            "oteryn:item.tibia.i4012",
            "oteryn:item.tibia.i5878",
        ] {
            assert!(
                native.item_policy(key, "definition-r1").is_some(),
                "native skinning profile {key}"
            );
        }
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (station, reference(station).ok_or("water")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        };
        // The production boot policy: an unknown fact blocks and is not pickupable.
        let definitions = |key: &str| {
            let policy = native.item_policy(key, "definition-r1").map(|p| p.record());
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.and_then(|p| p.attributes.blocks_movement),
                blocks_projectile: policy.and_then(|p| p.attributes.blocks_projectile).unwrap_or(true),
                pickupable: policy.is_some_and(|p| matches!(&p.semantics.physical, crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true))),
                door: false,
            })
        };
        let map = crate::map::boot::boot(
            &bytes,
            &boot_pins,
            deps.admitted.world_id,
            deps.admitted.channel_id,
            definitions,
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
            map.map_revision_digest(),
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
            3, // Player and both distinct native corpse sources.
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
        // The entry-room route reaches skinning without the bundle rope preflight.
        if !stale_fence {
            owner.movement_cells = (&cells).into();
        }
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        deps.bind_lease(fence).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let tools = [
            (tool, 1),
            ("oteryn:item.tibia.i5942", 1),
            ("oteryn:item.tibia.i3469", 1),
            (bag, 1),
            ("oteryn:item.tibia.i12171", 1),
            ("oteryn:item.tibia.i9594", 1),
            ("oteryn:item.tibia.i9598", 1),
        ];
        let stale_tools = [
            (tool, 1),
            ("oteryn:item.tibia.i46627", 1),
            ("oteryn:item.tibia.i44608", 2),
        ];
        let entries = match case {
            Case::Scavenge => &tools[..2],
            Case::Rabbit => &tools,
            Case::StaleFence => &stale_tools,
        };
        super::item_look_fixtures::seed_main_backpack(&harness, entries).await?;

        if rabbit {
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            super::qengine_outfit_stories_fixtures::seed_production_progression_context(
                &harness, &owner, admitted.game_session_id,
            ).await?;
            owner.admit_progression_session(&mut admitted).await;
            assert!(owner.progression_binding(admitted.game_session_id).is_some());
            nest_rabbit_knives(&harness).await?;
            let result = async {
                exercise_rabbit(&owner, &harness, native, fence, deps.actor).await
                    .map_err(|error| format!("rabbit skinning fixture: {error}"))?;
                rabbit_jam_wire(&owner, &harness, native, admitted, fence).await
            }.await;
            drop(owner);
            drop(authority);
            drop(seal);
            return result.and(harness.cleanup().await);
        }

        let race = native
            .reward_table()
            .row("oteryn:creature.minotaur")
            .map_err(debug)?
            .race
            .clone()
            .ok_or("minotaur race")?;
        let corpse = mint_corpse(&owner, &harness, native, 5969, Some(race), 900).await?;
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_corpse_source_races WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).fetch_one(&harness.pool).await?,1);
        if stale_fence {
            let result = reject_stale_uses(&owner, &harness, deps.actor, fence, corpse).await;
            drop(owner);
            drop(authority);
            drop(seal);
            return result.and(harness.cleanup().await);
        }
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(
                std::num::NonZeroU64::new(2).ok_or("target handle")?,
            )),
            use_with_position: None,
        };
        let command = UseCommand {
            game_session_id: deps.admitted.game_session_id,
            command_id: 1,
            item_fence: Some(fence),
        };
        let result = owner
            .use_cooking_conversion(
                deps.actor,
                command,
                intent.clone(),
                Some(ItemKey::Instance(id(71))),
                Some(ItemKey::Instance(corpse)),
            )
            .await
            .ok_or("production USE outcome")?;
        assert_eq!(
            result.disposition,
            UseDisposition::Committed,
            "ordinary USE must consume the exact source-qualified corpse"
        );
        let state:(String,i64)=sqlx::query_as("SELECT definition_production_key,state_revision::bigint FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(state, ("oteryn:item.tibia.i4012".into(), 2));
        let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
            .fetch_one(&harness.pool)
            .await?;
        let replay = owner
            .use_cooking_conversion(deps.actor, command, intent, None, None)
            .await
            .ok_or("production replay")?;
        assert_eq!(replay.disposition, UseDisposition::Committed);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_instances")
                .fetch_one(&harness.pool)
                .await?,
            before
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_corpse_skinning_records")
                .fetch_one(&harness.pool)
                .await?,
            1
        );
        drag_skinning_corpse(&owner, &harness, native, &fence, corpse, 6, 80_000_001).await?;
        advance_corpse_decay(&owner, &harness, corpse, 611_000).await?;
        let state: String = sqlx::query_scalar(
            "SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(corpse))
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            state, "oteryn:item.tibia.i4013",
            "drag preserves spent Minotaur lineage"
        );
        timed_dragon_skinning(&owner, &harness, native, fence, deps.actor).await?;
        stages(&owner, &harness, native, fence, deps.actor).await?;
        for (creature, spent_key) in [
            ("minotaur", "oteryn:item.tibia.i4012"),
            ("minotaur_mage", "oteryn:item.tibia.i4048"),
        ] {
            entity_target(
                &owner, &harness, native, fence, deps.actor, creature, spent_key,
            )
            .await?;
        }
        refusals(&owner, &harness, native, fence, deps.actor).await?;
        Ok(())
    })
}

// The inputs are source-native corpse/race pairs. The deliberately narrow RNG windows
// straddle fractional percentages (11.2,13.3,15.4), not rounded whole percentages.
async fn stages(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let cases = [
        (
            1_i16,
            "minotaur",
            5969_u32,
            4012_u32,
            5878_u32,
            71_u8,
            111_000_000_u64,
            112_000_000_u64,
            true,
        ),
        (
            1,
            "minotaur",
            5969,
            4012,
            5878,
            71,
            112_000_000,
            113_000_000,
            false,
        ),
        (
            2,
            "minotaur",
            5969,
            4012,
            5878,
            71,
            132_000_000,
            133_000_000,
            true,
        ),
        (
            2,
            "minotaur",
            5969,
            4012,
            5878,
            71,
            133_000_000,
            134_000_000,
            false,
        ),
        (
            3,
            "minotaur",
            5969,
            4012,
            5878,
            71,
            153_000_000,
            154_000_000,
            true,
        ),
        (
            3,
            "minotaur",
            5969,
            4012,
            5878,
            71,
            154_000_000,
            155_000_000,
            false,
        ),
        (
            3, "demon", 5995, 4098, 5906, 72, 65_000_000, 66_000_000, true,
        ),
        // Another source race uses precisely the same corpse Item. Assignment remains minotaur.
        (
            3,
            "minotaur_cult_follower",
            5969,
            4012,
            5878,
            71,
            100_000_000,
            110_000_000,
            false,
        ),
    ];
    for (offset, (stage, species, source, spent, output, tool, low, high, success)) in
        cases.into_iter().enumerate()
    {
        super::maintain_ready(owner.root).await?;
        let race_key = format!("oteryn:creature.{species}");
        let race = native
            .reward_table()
            .row(&race_key)
            .map_err(debug)?
            .race
            .clone()
            .ok_or("fully admitted source race")?;
        seed_scavenge(
            harness,
            stage,
            if species == "minotaur_cult_follower" {
                "oteryn:creature.minotaur"
            } else {
                &race_key
            },
        )
        .await?;
        let corpse = mint_corpse(
            owner,
            harness,
            native,
            source,
            Some(race),
            u32::try_from(offset)? + 901,
        )
        .await?;
        let command_id = draw_command(
            native,
            fence.game_session_id,
            corpse,
            low,
            high,
            100 + u64::try_from(offset)? * 1_000_000,
        )?;
        let command = UseCommand {
            game_session_id: fence.game_session_id,
            command_id,
            item_fence: Some(fence),
        };
        let schedules_before: Vec<serde_json::Value> = sqlx::query_scalar(
            "SELECT to_jsonb(t) FROM game_spell_field_temporal_schedules t WHERE item_instance_id=encode($1,'hex')::uuid ORDER BY source_stage",
        ).bind(corpse.as_slice()).fetch_all(&harness.pool).await?;
        if species == "demon" {
            assert_eq!(schedules_before.len(), 3);
            let wrong_spent: bool = sqlx::query_scalar("SELECT game_corpse_skinning_temporal_allowed(encode($1,'hex')::uuid,'oteryn:item.tibia.i4099','definition-r1')")
                .bind(corpse.as_slice()).fetch_one(&harness.pool).await?;
            assert!(
                !wrong_spent,
                "the temporal exception admits only the donor spent body"
            );
        }
        let intent = skinning_intent()?;
        let result = owner
            .use_cooking_conversion(
                actor,
                command,
                intent.clone(),
                Some(ItemKey::Instance(id(tool))),
                Some(ItemKey::Instance(corpse)),
            )
            .await
            .ok_or("stage USE result")?;
        assert_eq!(
            result.disposition,
            UseDisposition::Committed,
            "stage{stage} {species}"
        );
        let schedules_after: Vec<serde_json::Value> = sqlx::query_scalar(
            "SELECT to_jsonb(t) FROM game_spell_field_temporal_schedules t WHERE item_instance_id=encode($1,'hex')::uuid ORDER BY source_stage",
        ).bind(corpse.as_slice()).fetch_all(&harness.pool).await?;
        assert_eq!(
            schedules_after, schedules_before,
            "skinning preserves original decay provenance and deadlines"
        );
        let (actual_spent,revision):(String,i64)=sqlx::query_as("SELECT definition_production_key,state_revision::bigint FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            (actual_spent, revision),
            (format!("oteryn:item.tibia.i{spent}"), 2)
        );
        let outputs:serde_json::Value=sqlx::query_scalar("SELECT outputs FROM game_item_craft_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric").bind(fence.game_session_id.as_bytes().as_slice()).bind(command_id.to_string()).fetch_one(&harness.pool).await?;
        assert_eq!(
            outputs.as_array().ok_or("output array")?.len(),
            usize::from(success),
            "stage{stage} exact fractional probability"
        );
        if success {
            assert_eq!(outputs[0]["key"], format!("oteryn:item.tibia.i{output}"));
        }
        let before = footprint(harness).await?;
        let replay = owner
            .use_cooking_conversion(actor, command, intent, None, None)
            .await
            .ok_or("stage replay")?;
        assert_eq!(replay.disposition, UseDisposition::Committed);
        assert_eq!(
            footprint(harness).await?,
            before,
            "replay cannot mint or audit again"
        );
    }
    // A canonical corpse without immutable Creature provenance must never infer a race
    // from its shared appearance, even on a draw that would certainly succeed.
    let corpse = mint_corpse(owner, harness, native, 5969, None, 950).await?;
    let command_id = draw_command(
        native,
        fence.game_session_id,
        corpse,
        0,
        10_000_000,
        20_000_100,
    )?;
    let before = footprint(harness).await?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let result = owner
        .use_cooking_conversion(
            actor,
            command,
            skinning_intent()?,
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Instance(corpse)),
        )
        .await
        .ok_or("unregistered corpse result")?;
    assert_ne!(result.disposition, UseDisposition::Committed);
    assert_eq!(footprint(harness).await?, before);
    provenance_refuses_late_binding(harness, corpse).await?;
    Ok(())
}

fn skinning_intent() -> TestResult<UseIntent> {
    Ok(UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            std::num::NonZeroU64::new(2).ok_or("corpse handle")?,
        )),
        use_with_position: None,
    })
}

fn draw_command(
    native: &crate::content::native_gameplay::NativeGameplayState,
    session: crate::foundation::GameSessionId,
    corpse: [u8; 16],
    low: u64,
    high: u64,
    first: u64,
) -> TestResult<u64> {
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    use sha2::{Digest, Sha256};
    for command in first..first + 1_000_000 {
        let digest = Sha256::new()
            .chain_update(session.as_bytes())
            .chain_update(command.to_be_bytes())
            .chain_update(corpse)
            .finalize();
        let mut occurrence = [0; 16];
        occurrence.copy_from_slice(&digest[..16]);
        let draw = deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(native.source_digest()),
            DecisionOccurrenceId::from_bytes(occurrence),
            "oteryn.skinning.v1",
            0,
        )
        .map_err(debug)?;
        let scaled = u128::from(draw) * 1_000_000_000;
        if scaled >= u128::from(low) << 64 && scaled < u128::from(high) << 64 {
            return Ok(command);
        }
    }
    Err("no bounded deterministic draw in test interval".into())
}

async fn footprint(harness: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_item_instances),(SELECT count(*) FROM game_item_craft_records),(SELECT count(*) FROM game_item_audit_outbox)").fetch_one(&harness.pool).await?)
}

async fn seed_scavenge(harness: &Harness, stage: i16, race: &str) -> TestResult {
    // Standard fixture admission only; production consumption must read the persisted
    // current unlock and exact race assignment under the actual item transaction.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_charm_unlocks(character_id,charm_key,unlocked_stage,committed_character_revision,last_charm_occurrence_id) VALUES(encode($1,'hex')::uuid,'oteryn:charm.scavenge',$2,2,encode($3,'hex')::uuid) ON CONFLICT(character_id,charm_key) DO UPDATE SET unlocked_stage=EXCLUDED.unlocked_stage").bind(id(41).as_slice()).bind(stage).bind(id(200).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_charm_assignments(character_id,charm_key,race_key,charm_category,committed_character_revision,charm_occurrence_id) VALUES(encode($1,'hex')::uuid,'oteryn:charm.scavenge',$2,2,2,encode($3,'hex')::uuid) ON CONFLICT(character_id,charm_key) DO UPDATE SET race_key=EXCLUDED.race_key").bind(id(41).as_slice()).bind(race).bind(id(201).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn mint_corpse(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    source: u32,
    race: Option<crate::domain::bestiary::BestiaryRace>,
    local: u32,
) -> TestResult<[u8; 16]> {
    let key = format!("oteryn:item.tibia.i{source}");
    native
        .item_index()
        .ok_or("item index")?
        .definition_ref("Item", &key, "definition-r1")
        .ok_or("source corpse admitted in current Item index")?;
    super::maintain_ready(owner.root).await?;
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: key,
        revision_ref: "definition-r1".into(),
    };
    let (generation, map_digest) = {
        let runtime = owner.runtime.lock().await;
        (
            runtime.owner_fence().map_err(debug)?.generation(),
            runtime.content_pin().map_revision_digest(),
        )
    };
    if let Some(race) = &race {
        let record = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == race.key())
            .ok_or("canonical source creature")?;
        let crate::content::ProjectV2AuthoringProfileData::Creature(profile) = &record.profile.data
        else {
            return Err("canonical Creature profile".into());
        };
        assert_eq!(
            profile
                .details
                .as_ref()
                .and_then(|d| d.corpse_item.as_ref())
                .map(|r| r.key.as_str()),
            Some(definition.production_key.as_str()),
            "fixture corpse must be the actual source Creature corpse"
        );
    }
    let mut cause = ItemMintCause::for_test(
        owner.world_id,
        owner.channel_id,
        generation,
        local,
        1,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    );
    if let Some(race) = race {
        cause = cause.with_corpse_race(race).map_err(debug)?;
    }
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
                    map_revision: crate::durability::map_item_mint_audit::map_revision_of(&map_digest),
                    content_revision: "content-1".into(),
                    native_room_placement_context: vec![6; 16],
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = candidate.fresh_death_lane_permit().await;
    match owner
        .root
        .commit_corpse_mint(
            &permit,
            owner.character,
            &harness.node,
            &mut candidate,
            id(41),
        )
        .await
        .map_err(debug)?
    {
        ItemMintOutcome::Committed(v) => Ok(v.item_instance_id),
        other => Err(format!("fresh corpse {other:?}").into()),
    }
}

async fn refusals(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let race = native
        .reward_table()
        .row("oteryn:creature.minotaur")
        .map_err(debug)?
        .race
        .clone()
        .ok_or("minotaur race")?;
    seed_scavenge(h, 3, "oteryn:creature.minotaur").await?;
    let corpse = mint_corpse(owner, h, native, 5969, Some(race), 960).await?;
    let command_id = draw_command(
        native,
        fence.game_session_id,
        corpse,
        0,
        10_000_000,
        30_000_100,
    )?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let before = full_footprint(h).await?;
    let stale = crate::durability::item_transfer::CurrentCharacterItemFence {
        character_lease_generation: fence.character_lease_generation + 1,
        ..fence
    };
    let result = owner
        .use_cooking_conversion(
            actor,
            UseCommand {
                item_fence: Some(stale),
                ..command
            },
            skinning_intent()?,
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Instance(corpse)),
        )
        .await;
    assert!(!result.is_some_and(|v| v.disposition == UseDisposition::Committed));
    assert_eq!(
        full_footprint(h).await?,
        before,
        "stale lease cannot transform, mint, or audit"
    );

    let tool_entry:serde_json::Value=sqlx::query_scalar("SELECT to_jsonb(e) FROM game_item_container_entries e WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let before = full_footprint(h).await?;
    let result = owner
        .use_cooking_conversion(
            actor,
            command,
            skinning_intent()?,
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Instance(corpse)),
        )
        .await;
    assert!(!result.is_some_and(|v| v.disposition == UseDisposition::Committed));
    assert_eq!(
        full_footprint(h).await?,
        before,
        "selected tool requires actual current backpack custody"
    );
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_container_entries SELECT (jsonb_populate_record(NULL::game_item_container_entries,$1)).*").bind(tool_entry).execute(&mut *tx).await?;
    tx.commit().await?;

    // A real corpse from a stale scope remains physically present but is not current authority.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_ground_locations SET runtime_scope_ownership_generation=2 WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let before = full_footprint(h).await?;
    let result = owner
        .use_cooking_conversion(
            actor,
            command,
            skinning_intent()?,
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Instance(corpse)),
        )
        .await;
    assert!(!result.is_some_and(|v| v.disposition == UseDisposition::Committed));
    assert_eq!(
        full_footprint(h).await?,
        before,
        "old Channel generation cannot be skinned"
    );
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_ground_locations SET runtime_scope_ownership_generation=1 WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_ground_locations SET channel_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).bind(id(44).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let before = full_footprint(h).await?;
    let result = owner
        .use_cooking_conversion(
            actor,
            command,
            skinning_intent()?,
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Instance(corpse)),
        )
        .await;
    assert!(!result.is_some_and(|v| v.disposition == UseDisposition::Committed));
    assert_eq!(
        full_footprint(h).await?,
        before,
        "another Channel's corpse cannot be selected"
    );
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_ground_locations SET channel_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid").bind(corpse.as_slice()).bind(id(43).as_slice()).execute(&mut *tx).await?;
    // Occupy every slot and make existing output stacks full so the selected successful
    // result must roll back. This is initial bag-state setup, never a bypass in the owner.
    sqlx::query("UPDATE game_item_instances SET quantity=100 WHERE definition_production_key='oteryn:item.tibia.i5878'").execute(&mut *tx).await?;
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid").bind(id(70).as_slice()).fetch_one(&mut *tx).await?;
    for offset in count..20 {
        sqlx::query("WITH i AS (INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(game_character_uuid_v7(),encode($1,'hex')::uuid,'Item','oteryn:item.tibia.i3600','definition-r1',1,1,game_character_uuid_v7()) RETURNING item_instance_id) INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,game_character_uuid_v7() FROM i").bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(100+offset).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let before = full_footprint(h).await?;
    let result = owner
        .use_cooking_conversion(
            actor,
            command,
            skinning_intent()?,
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Instance(corpse)),
        )
        .await
        .ok_or("full bag result")?;
    assert_eq!(result.disposition, UseDisposition::NoRoom);
    assert_eq!(
        full_footprint(h).await?,
        before,
        "full bag rolls back corpse, yield, provenance, receipt and audit"
    );
    Ok(())
}

async fn full_footprint(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('items',(SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i),'ground',(SELECT jsonb_agg(to_jsonb(g) ORDER BY item_instance_id) FROM game_item_ground_locations g),'bag',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id) FROM game_item_container_entries e),'craft',(SELECT count(*) FROM game_item_craft_records),'skinning',(SELECT count(*) FROM game_corpse_skinning_records),'source',(SELECT jsonb_agg(to_jsonb(p) ORDER BY item_instance_id) FROM game_corpse_source_races p),'audit',(SELECT count(*) FROM game_item_audit_outbox))").fetch_one(&h.pool).await?)
}

async fn reject_stale_uses(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    corpse: [u8; 16],
) -> TestResult {
    use crate::gameplay_transport::item_view::SessionItemView;
    use crate::gameplay_transport::mining::dispatch_map_use;

    let crusher_id = id(72);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision)
         VALUES(encode($1,'hex')::uuid,2,1)",
    )
    .bind(crusher_id.as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let timed_state = || {
        sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(crusher_id.as_slice())
        .fetch_one(&h.pool)
    };

    let [knife, crusher, gem] = [71, 72, 73].map(|seed| ItemKey::Instance(id(seed)));
    let corpse = ItemKey::Instance(corpse);
    let mut view = SessionItemView::resume(Default::default()).with_map_view();
    view.tree_delta(&[knife, crusher, gem], |_| Ok(Vec::new()))
        .map_err(debug)?;
    view.map_view(&[corpse], |_| Ok(())).map_err(debug)?;
    let handle = |item| view.table().handle(&item).ok_or("item USE handle");
    let stale = crate::durability::item_transfer::CurrentCharacterItemFence {
        character_lease_generation: fence.character_lease_generation + 1,
        ..fence
    };

    for (name, command_id, source, target) in
        [("Crusher", 1, crusher, gem), ("skinning", 2, knife, corpse)]
    {
        let intent = UseIntent {
            target: UseTarget::Item(handle(source)?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(handle(target)?)),
            use_with_position: None,
        };
        let command = UseCommand {
            game_session_id: fence.game_session_id,
            command_id,
            item_fence: Some(stale),
        };
        let before = (full_footprint(h).await?, timed_state().await?);
        let rejected = dispatch_map_use(owner, actor, command, intent.clone(), Some(&view)).await;
        assert_eq!(
            rejected.map(|outcome| outcome.disposition),
            Some(UseDisposition::Rejected),
            "{name} must return a terminal rejection for the stale lease"
        );
        assert_eq!(
            (full_footprint(h).await?, timed_state().await?),
            before,
            "{name} must leave items, receipts, audit, and Crusher charges unchanged"
        );
        let current = UseCommand {
            item_fence: Some(fence),
            ..command
        };
        let accepted = dispatch_map_use(owner, actor, current, intent, Some(&view)).await;
        assert_eq!(
            accepted.map(|outcome| outcome.disposition),
            Some(UseDisposition::Committed),
            "{name} must reach its real writer with the current lease"
        );
    }
    Ok(())
}

async fn entity_target(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    player: crate::foundation::ExactActorRef,
    creature: &str,
    spent_key: &str,
) -> TestResult {
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    let creature_key = format!("oteryn:creature.{creature}");
    let pickup = creature == "minotaur_mage";
    let position = MovementLocalPosition {
        x: 7,
        y: 0,
        floor: 7,
    };
    assert_eq!(
        owner
            .movement_cells()
            .index()
            .lookup(
                owner.movement_cells().scope(),
                crate::content::LogicalCell { x: 7, y: 0, z: 7 }
            )
            .map_err(debug)?,
        crate::content::CollisionClass::Walkable
    );
    let (actor, death, position, map_digest) = {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let map_digest = pin.map_revision_digest();
        // Both native corpses are produced in one runtime with distinct sources.
        let source = if pickup { u16::MAX - 1 } else { u16::MAX };
        let creature = runtime
            .realize_native_qualification_spawn_for_source(source, pin, &creature_key, position)
            .map_err(debug)?;
        let health = runtime
            .companion_snapshot(creature.actor)
            .map_err(debug)?
            .health;
        runtime
            .commit_monster_lab_damage(creature.actor, b"srx2-scavenge-native-corpse", health)
            .map_err(debug)?;
        let mut combat = runtime.borrow_combat_death();
        let projection =
            oteryn_gameplay_entities::project_fixed_one_creature_death(&mut combat, creature.actor)
                .map_err(debug)?;
        (
            creature.actor,
            projection.occurrence().death_key().map_err(debug)?,
            projection.position(),
            map_digest,
        )
    };
    let row = native.reward_table().row(&creature_key).map_err(debug)?;
    let race = row.race.clone().ok_or("canonical source race")?;
    let corpse = row.corpse_item.as_ref().ok_or("canonical source corpse")?;
    if pickup {
        assert_eq!(corpse.production_key, "oteryn:item.tibia.i5981");
    }
    seed_scavenge(h, 3, race.key()).await?;
    let definition = TypedDefinitionRef {
        family: corpse.family.clone(),
        production_key: corpse.production_key.clone(),
        revision_ref: corpse.revision_ref.clone(),
    };
    let cause = ItemMintCause::from_creature_death(
        death,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    )
    .map_err(debug)?
    .with_corpse_race(race)
    .map_err(debug)?;
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause,
                item: definition.clone(),
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(
                            position.x.try_into()?,
                            position.y.try_into()?,
                            position.floor.try_into()?,
                        ),
                    corpse_ref: crate::durability::party_kill_xp::encode_death_key(death),
                    map_revision: crate::durability::map_item_mint_audit::map_revision_of(&map_digest),
                    content_revision: "content-1".into(),
                    native_room_placement_context: vec![6; 16],
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = candidate.fresh_death_lane_permit().await;
    let corpse = match owner
        .root
        .commit_corpse_mint(&permit, owner.character, &h.node, &mut candidate, id(41))
        .await
        .map_err(debug)?
    {
        ItemMintOutcome::Committed(v) => v.item_instance_id,
        other => return Err(format!("native corpse mint {other:?}").into()),
    };
    drop(permit);
    owner
        .runtime
        .lock()
        .await
        .bind_corpse_item(
            actor,
            corpse,
            &definition.family,
            &definition.production_key,
            &definition.revision_ref,
        )
        .map_err(debug)?;
    let command_id = draw_command(
        native,
        fence.game_session_id,
        corpse,
        0,
        10_000_000,
        if pickup { 45_000_100 } else { 40_000_100 },
    )?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let intent = skinning_intent()?;
    let result = owner
        .use_cooking_conversion(
            player,
            command,
            intent.clone(),
            Some(ItemKey::Instance(id(71))),
            Some(ItemKey::Entity(actor.corpse_identity())),
        )
        .await
        .ok_or("native corpse Entity USE")?;
    assert_eq!(result.disposition, UseDisposition::Committed);
    let visible = owner
        .runtime
        .lock()
        .await
        .bound_corpse(actor.corpse_identity())
        .ok_or("transformed native corpse stays visible")?;
    assert_eq!(
        visible.item.production_key, spent_key,
        "the actual native Entity projection must update to the spent appearance"
    );
    let before = full_footprint(h).await?;
    let replay = owner
        .use_cooking_conversion(player, command, intent, None, None)
        .await
        .ok_or("native Entity replay")?;
    assert_eq!(replay.disposition, UseDisposition::Committed);
    assert_eq!(full_footprint(h).await?, before);
    if pickup {
        use crate::durability::item_loop_move::{LoopDestination, LoopMoveRequest};
        use crate::foundation::{CommandId, CommandRef};

        let (source, was_dropped, has_decay): (Vec<u8>, bool, bool) = sqlx::query_as(
            "SELECT g.spatial_position,game_item_loop_drop_ref(g.corpse_ref),
                    EXISTS(SELECT 1 FROM game_spell_field_temporal_receipts r
                           WHERE r.item_instance_id=g.item_instance_id)
             FROM game_item_ground_locations g WHERE g.item_instance_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(corpse))
        .fetch_one(&h.pool)
        .await?;
        assert!(
            !was_dropped && !has_decay,
            "the spent item retains its original Ground custody"
        );
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("corpse pickup lane")?;
        let receipt = owner
            .root
            .commit_item_loop_move(
                &permit,
                owner.character,
                owner.holder,
                &fence,
                CommandRef::new(
                    fence.game_session_id,
                    CommandId::new(45_000_001).map_err(debug)?,
                ),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                LoopMoveRequest {
                    item: corpse,
                    count: None,
                    pickup_cell: Some(source),
                    destination: LoopDestination::MainBackpack,
                },
            )
            .await
            .map_err(debug)?
            .map_err(|error| format!("direct spent-corpse pickup: {error:?}"))?;
        assert_eq!(receipt.operation, 5);
        let carried: String = sqlx::query_scalar(
            "SELECT i.definition_production_key FROM game_item_instances i
             JOIN game_item_container_entries e USING(item_instance_id)
             WHERE i.item_instance_id=$1 AND e.character_id=$2",
        )
        .bind(sqlx::types::Uuid::from_bytes(corpse))
        .bind(sqlx::types::Uuid::from_bytes(
            *fence.character_id.as_bytes(),
        ))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(carried, spent_key);
    }
    Ok(())
}

async fn provenance_refuses_late_binding(h: &Harness, unregistered: [u8; 16]) -> TestResult {
    let before:serde_json::Value=sqlx::query_scalar("SELECT COALESCE(jsonb_agg(to_jsonb(p) ORDER BY item_instance_id),'[]'::jsonb) FROM game_corpse_source_races p").fetch_one(&h.pool).await?;
    let error=sqlx::query("INSERT INTO game_corpse_source_races(item_instance_id,mint_transaction_id,race_key,race_definition_revision) SELECT item_instance_id,transaction_id,'oteryn:creature.minotaur','definition-r1' FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid").bind(unregistered.as_slice()).execute(&h.pool).await.err().ok_or("late source binding must fail")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514"),
        "a previous real corpse MINT cannot acquire a race in a later transaction"
    );
    for statement in [
        "UPDATE game_corpse_source_races SET race_key='oteryn:creature.demon'",
        "DELETE FROM game_corpse_source_races",
    ] {
        let error = sqlx::query(statement)
            .execute(&h.pool)
            .await
            .err()
            .ok_or("source race must be immutable")?;
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23514")
        );
    }
    let after:serde_json::Value=sqlx::query_scalar("SELECT COALESCE(jsonb_agg(to_jsonb(p) ORDER BY item_instance_id),'[]'::jsonb) FROM game_corpse_source_races p").fetch_one(&h.pool).await?;
    assert_eq!(after, before);
    Ok(())
}

#[path = "srx2_scavenge/m41.rs"]
mod m41;

async fn nest_rabbit_knives(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let moved = sqlx::query(
        "WITH knives AS (
            DELETE FROM game_item_container_entries
            WHERE parent_item_instance_id=encode($1,'hex')::uuid
              AND item_instance_id IN (encode($2,'hex')::uuid,encode($3,'hex')::uuid)
            RETURNING item_instance_id,world_id,placement_ordinal,placed_transaction_id
         )
         INSERT INTO game_item_nested_entries
            (item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
         SELECT item_instance_id,world_id,encode($4,'hex')::uuid,placement_ordinal,placed_transaction_id
         FROM knives",
    )
    .bind(id(70).as_slice())
    .bind(id(71).as_slice())
    .bind(id(73).as_slice())
    .bind(id(74).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(moved.rows_affected(), 2);
    tx.commit().await?;
    Ok(())
}

async fn exercise_rabbit(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::content::{ProjectV2DefinitionRef, ProjectV2Family};
    use oteryn_gameplay_items::item_craft::output_definition;
    use oteryn_protocol_oteryn::chat::ChatLine;

    for id in [12171, 12172, 12173] {
        let key = format!("oteryn:item.tibia.i{id}");
        let reference = ProjectV2DefinitionRef {
            family: ProjectV2Family::Item,
            key: key.clone(),
            revision: "definition-r1".into(),
        };
        assert!(
            output_definition(native, &reference).is_some(),
            "{key} must be eligible for actual Item minting"
        );
    }

    let session = fence.game_session_id;
    owner.states.chat.admit(session, "Aela", owner.owner_now());
    let obsidian_knife = 71;
    let stake = 72;
    let kitchen_knife = 73;
    let race = native
        .reward_table()
        .row("oteryn:creature.rabbit")
        .map_err(debug)?
        .race
        .clone()
        .ok_or("rabbit race")?;
    let corpse = mint_corpse(owner, h, native, 6017, Some(race.clone()), 900).await?;
    let command_id = draw_command(
        native,
        fence.game_session_id,
        corpse,
        250_000_000,
        350_000_000,
        100,
    )?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let intent = skinning_intent()?;
    let attempt = |corpse, command, tool| {
        owner.use_cooking_conversion(
            actor,
            command,
            intent.clone(),
            Some(ItemKey::Instance(id(tool))),
            Some(ItemKey::Instance(corpse)),
        )
    };
    let body = |corpse: [u8; 16]| async move {
        sqlx::query_scalar::<_, String>("SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(corpse.as_slice()).fetch_one(&h.pool).await
    };
    assert_eq!(
        attempt(corpse, command, obsidian_knife)
            .await
            .ok_or("rabbit refusal")?
            .disposition,
        UseDisposition::NothingToUse
    );
    assert_eq!(body(corpse).await?, "oteryn:item.tibia.i6017");
    assert!(matches!(
        owner.states.chat.drain(session).as_slice(),
        [ChatLine::Private { text, .. }]
            if text == "You have to wait a bit before you can skin this animal."
    ));

    advance_corpse_decay(owner, h, corpse, 11_000).await?;
    assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4301");
    assert_eq!(
        attempt(corpse, command, obsidian_knife)
            .await
            .ok_or("rabbit refusal")?
            .disposition,
        UseDisposition::NothingToUse
    );

    let (seed_fence, revision) =
        super::qengine_outfit_stories_fixtures::seed_quest_revision(owner, session, 93).await?;
    assert_eq!(seed_fence.expected_character_revision.get(), 1);
    assert_eq!(revision, 2);

    // The exact active track must belong to Rottin Wood's quest.
    let mission =
        "oteryn:quest-progress/crystalserver/quest/u8_7/rottin_wood_and_the_married_men/mission01";
    let quest = oteryn_gameplay_quests::quest::rottin_walls::QUEST;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let inserted = sqlx::query(
        "INSERT INTO game_character_quest_tracks
           (character_id, track_key, quest_key, value, committed_character_revision)
         SELECT character_id, $2, $3, 1, character_revision
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
            AND character_revision=$4::text::numeric",
    )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(mission)
        .bind("oteryn:quest.an_uneasy_alliance_quest")
        .bind(revision.to_string())
        .execute(&mut *tx)
        .await?;
    assert_eq!(inserted.rows_affected(), 1);
    tx.commit().await?;
    assert_eq!(
        attempt(corpse, command, obsidian_knife)
            .await
            .ok_or("rabbit refusal for the wrong quest owner")?
            .disposition,
        UseDisposition::NothingToUse
    );
    assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4301");

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        sqlx::query(
            "UPDATE game_character_quest_tracks SET quest_key=$3
             WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(mission)
        .bind(quest)
        .execute(&mut *tx)
        .await?
        .rows_affected(),
        1
    );
    tx.commit().await?;
    assert!(
        attempt(corpse, command, stake)
            .await
            .is_none_or(|outcome| outcome.disposition != UseDisposition::Committed)
    );
    assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4301");
    drag_skinning_corpse(owner, h, native, &fence, corpse, 6, 80_000_003).await?;
    let knife = ItemKey::Instance(id(kitchen_knife));
    let body_key = ItemKey::Instance(corpse);
    let mut view =
        crate::gameplay_transport::item_view::SessionItemView::resume(Default::default())
            .with_map_view();
    view.tree_delta(&[knife], |_| Ok(Vec::new())).map_err(debug)?;
    let body_handle = view
        .map_view(&[body_key], |table| Ok(table.handle(&body_key)))
        .map_err(debug)?
        .ok_or("mature rabbit handle")?;
    let nested_use = UseIntent {
        target: UseTarget::Item(view.table().handle(&knife).ok_or("nested knife handle")?),
        use_with_map_item: Some(MapUseTarget::Item(body_handle)),
        ..intent.clone()
    };
    for (phase, failures) in [("fresh with failed projection", usize::MAX), ("retry after losing feedback", 1)] {
        let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        assert_eq!(
            crate::gameplay_transport::item_craft::FAIL_SKINNING_PROJECTION.scope(
                (failures, std::sync::Arc::clone(&attempts)),
                crate::gameplay_transport::item_craft::dispatch(
                    owner, actor, command, nested_use.clone(), Some(&view)
                ),
            )
                .await
                .ok_or("kitchen knife rabbit USE")?
                .disposition,
            UseDisposition::Committed,
            "Crystal's kitchen knife action can skin a mature rabbit"
        );
        assert!(attempts.load(std::sync::atomic::Ordering::Relaxed) >= 2, "{phase}");
        assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4302");
        // Drain and discard the first delivery to simulate losing it before the retry.
        let lines = owner.states.chat.drain(session);
        assert!(
            matches!(
                lines.as_slice(),
                [ChatLine::Private { text, .. }]
                    if text == "You successfully gathered two rabbit's feet in excellent condition."
            ),
            "{phase}: {lines:?}"
        );
    }
    let retry = UseCommand {
        command_id: command_id + 1,
        ..command
    };
    let spent = owner
        .use_cooking_conversion(
            actor,
            retry,
            intent.clone(),
            Some(ItemKey::Instance(id(kitchen_knife))),
            Some(ItemKey::Instance(corpse)),
        )
        .await;
    assert!(spent.is_none_or(|outcome| outcome.disposition != UseDisposition::Committed));
    let attempts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_corpse_skinning_records WHERE corpse_item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(corpse.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(attempts, 1);
    let feet_count = || {
        sqlx::query_scalar::<_, i64>("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i12172' AND lifecycle=1")
            .fetch_one(&h.pool)
    };
    let feet = feet_count().await?;
    assert_eq!(feet, 2);
    let knife_quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1",
    )
    .bind(id(kitchen_knife).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(knife_quantity, 1);
    let schedules: Vec<i64> = sqlx::query_scalar("SELECT p.expires_at_unix_ms-m.materialized_at FROM game_spell_field_temporal_schedules p JOIN game_item_mint_receipts m USING(item_instance_id) WHERE p.item_instance_id=encode($1,'hex')::uuid ORDER BY source_stage")
        .bind(corpse.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(schedules, [10_000, 310_000, 610_000]);

    drag_skinning_corpse(owner, h, native, &fence, corpse, 7, 80_000_004).await?;
    // The third stage must accept the skinning receipt through the exact custody handoff.
    advance_corpse_decay(owner, h, corpse, 600_000).await?;
    assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4303");
    // With the mission finished, only the active Lucky Loop track admits skinning.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_quest_tracks SET value=2 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
        .bind(fence.character_id.as_bytes().as_slice())
        .bind("oteryn:quest-progress/crystalserver/quest/u8_7/rottin_wood_and_the_married_men/mission01")
        .execute(&mut *tx).await?;
    tx.commit().await?;

    let corpse = mint_corpse(owner, h, native, 6017, Some(race.clone()), 901).await?;
    advance_corpse_decay(owner, h, corpse, 11_000).await?;
    let closed = UseCommand {
        command_id: command_id + 2,
        ..command
    };
    assert_eq!(
        attempt(corpse, closed, obsidian_knife)
            .await
            .ok_or("rabbit refusal after Lucky Charms")?
            .disposition,
        UseDisposition::NothingToUse,
    );
    assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4301");
    assert_eq!(feet_count().await?, feet);

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let inserted = sqlx::query(
        "INSERT INTO game_character_quest_tracks
           (character_id, track_key, quest_key, value, committed_character_revision)
         SELECT character_id, $2, $3, 1, character_revision
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
            AND character_revision=$4::text::numeric",
    )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(
            "oteryn:quest-progress/crystalserver/quest/u8_7/rottin_wood_and_the_married_men/task01",
        )
        .bind("oteryn:quest.rottin_wood_and_the_married_men_quest")
        .bind(revision.to_string())
        .execute(&mut *tx)
        .await?;
    assert_eq!(inserted.rows_affected(), 1);
    tx.commit().await?;

    let failure = UseCommand {
        command_id: draw_command(
            native,
            session,
            corpse,
            350_000_000,
            1_000_000_000,
            closed.command_id + 1,
        )?,
        ..command
    };
    let knife_reference = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i5908", "definition-r1"))
        .ok_or("obsidian knife definition")?;
    let target = ItemKey::Instance(corpse);
    let mut view =
        crate::gameplay_transport::item_view::SessionItemView::resume(Default::default())
            .with_map_view();
    let handle = view
        .map_view(&[target], |table| Ok(table.handle(&target)))
        .map_err(debug)?
        .ok_or("mature rabbit handle")?;
    let hotkey = UseIntent {
        target: UseTarget::ItemByDefinition(knife_reference),
        use_with_map_item: Some(MapUseTarget::Item(handle)),
        ..intent
    };
    for _ in 0..2 {
        assert_eq!(
            crate::gameplay_transport::mining::dispatch_map_use(
                owner,
                actor,
                failure,
                hotkey.clone(),
                Some(&view)
            )
            .await
            .ok_or("Lucky Loop rabbit hotkey USE")?
            .disposition,
            UseDisposition::Committed,
            "a failed hotkey roll spends the corpse without minting feet"
        );
        assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4302");
        assert!(matches!(
            owner.states.chat.drain(session).as_slice(),
            [ChatLine::Private { text, .. }]
                if text.starts_with("Your attempt to skin the rabbit failed.")
        ));
    }
    assert_eq!(feet_count().await?, feet);

    let corpse = mint_corpse(owner, h, native, 6017, Some(race), 902).await?;
    advance_corpse_decay(owner, h, corpse, 11_000).await?;
    let single_foot = UseCommand {
        command_id: draw_command(
            native,
            session,
            corpse,
            0,
            250_000_000,
            failure.command_id + 1,
        )?,
        ..command
    };
    for _ in 0..2 {
        assert_eq!(
            attempt(corpse, single_foot, obsidian_knife)
                .await
                .ok_or("one-foot rabbit USE")?
                .disposition,
            UseDisposition::Committed
        );
        assert_eq!(body(corpse).await?, "oteryn:item.tibia.i4302");
        assert!(matches!(
            owner.states.chat.drain(session).as_slice(),
            [ChatLine::Private { text, .. }]
                if text == "You successfully gathered a rabbit's foot in excellent condition."
        ));
    }
    assert_eq!(feet_count().await?, feet + 1);
    let (retained_knives, nested_receipts): (i64, i64) = sqlx::query_as(
        "SELECT
         (SELECT count(*) FROM game_item_nested_entries n JOIN game_item_instances i USING(item_instance_id)
          WHERE n.parent_item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.quantity=1),
         (SELECT count(*) FROM game_item_craft_records
          WHERE recipe='oteryn:skinning.crystal' AND NOT consume_source
            AND event_source_location->>'parent_item_instance_id'=encode($1,'hex')::uuid::text)",
    )
    .bind(id(74).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((retained_knives, nested_receipts), (2, 3));
    Ok(())
}

async fn rabbit_jam_wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    use oteryn_protocol_oteryn::{CommandStatus, encode_command_result};
    let race = native.reward_table().row("oteryn:creature.rabbit").map_err(debug)?.race.clone().ok_or("rabbit race")?;
    let corpse = mint_corpse(owner, h, native, 6017, Some(race), 903).await
        .map_err(|error| format!("wire rabbit mint: {error}"))?;
    advance_corpse_decay(owner, h, corpse, 11_000)
        .await
        .map_err(|error| format!("wire rabbit decay: {error}"))?;
    for (command, seed) in [(1, 76), (2, 77)] {
        super::item_look_fixtures::force_seeded_tool_jam(h, admitted.game_session_id, command, seed).await?;
    }
    // The fixture's corpse is a genuine durable mint. Bind that instance to a
    // session handle and pass an encoded command through production USE routing.
    let target = ItemKey::Instance(corpse);
    let mut view = crate::gameplay_transport::item_view::SessionItemView::resume(Default::default()).with_map_view();
    let knife: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE definition_production_key='oteryn:item.tibia.i9594' AND lifecycle=1",
    ).fetch_one(&h.pool).await?;
    let knife = ItemKey::Instance(knife.as_slice().try_into()?);
    let (handle, knife_handle) = view.map_view(&[target, knife], |table| {
        Ok((table.handle(&target), table.handle(&knife)))
    }).map_err(debug)?;
    let handle = handle.ok_or("mature rabbit handle")?;
    let knife_handle = knife_handle.ok_or("selected Secret Agent tool handle")?;
    let mut items = Some(view);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18]).ok_or("rabbit capability offer")?;
    let index = native.item_index().ok_or("item index")?;
    let mut stream = SessionCommandStream::open(owner.session_commands(), &admitted)
        .ok_or("rabbit command stream")?;
    for (command_id, appearance) in [(1, 9594), (2, 9598)] {
        let key = format!("oteryn:item.tibia.i{appearance}");
        let definition = index.definition_ref("Item", &key, "definition-r1").ok_or("tool")?;
        let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&UseIntent {
            target: if appearance == 9594 {
                UseTarget::Item(knife_handle)
            } else {
                UseTarget::ItemByDefinition(definition)
            },
            use_with_map_item: Some(MapUseTarget::Item(handle)),
            ..skinning_intent()?
        }).map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        let generation = admitted.continuity.connection_generation;
        let sequence = admitted.continuity.server_sequence;
        if !matches!(
            stream.begin(command_id, generation, sequence, false),
            Ok(CommandAction::Execute)
        ) {
            return Err("reserve rabbit USE command".into());
        }
        // Redispatch the original reservation to exercise the durable jam receipt.
        for attempt in 1..=2 {
            let outcome = tokio::select! {
                result = crate::gameplay_transport::connection::test_use_frame(owner, &mut admitted, &frame, &mut items) => {
                    result.ok_or("rabbit USE dispatch")?
                }
                result = super::item_craft_fixtures::maintain_ready(owner) => {
                    result?;
                    return Err("rabbit readiness driver ended".into());
                }
            };
            assert_eq!(outcome.disposition, UseDisposition::Committed, "tool {appearance}, attempt {attempt}");
            if attempt == 2 {
                let payload = oteryn_protocol_oteryn::world_object::encode_use_result(outcome.disposition)
                    .map_err(debug)?;
                let reply = encode_command_result(
                    generation,
                    sequence + 1,
                    command_id,
                    CommandStatus::Accepted,
                    &payload,
                )?;
                stream
                    .terminalize(command_id, &reply)
                    .ok_or("terminalize rabbit USE")?;
                admitted.continuity.server_sequence = sequence + 1;
                admitted.continuity.next_command_id = stream.next_command_id();
            }
        }
        let definition: String = sqlx::query_scalar("SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(corpse.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(definition, "oteryn:item.tibia.i4301", "a jam leaves the rabbit unskinned");
        let timers: Vec<(String, i64)> = sqlx::query_as(
            "SELECT definition_production_key, duration_millis FROM game_spell_item_temporal_schedules WHERE target_production_key=$1",
        ).bind(key).fetch_all(&h.pool).await?;
        assert_eq!(timers, [(format!("oteryn:item.tibia.i{}", appearance + 1), 60_000)]);
    }
    Ok(())
}

async fn timed_dragon_skinning(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let race = native
        .reward_table()
        .row("oteryn:creature.dragon_lord")
        .map_err(debug)?
        .race
        .clone()
        .ok_or("dragon lord race")?;
    let corpse = mint_corpse(owner, h, native, 5984, Some(race), 980).await?;
    advance_corpse_decay(owner, h, corpse, 11_000).await?;
    drag_skinning_corpse(owner, h, native, &fence, corpse, 6, 80_000_002).await?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id: 80_000_005,
        item_fence: Some(fence),
    };
    assert_eq!(
        owner
            .use_cooking_conversion(
                actor,
                command,
                skinning_intent()?,
                Some(ItemKey::Instance(id(71))),
                Some(ItemKey::Instance(corpse)),
            )
            .await
            .ok_or("dragged Dragon Lord skinning outcome")?
            .disposition,
        UseDisposition::Committed,
    );
    let (spent, elapsed): (String, Vec<i64>) = sqlx::query_as(
        "SELECT i.definition_production_key,ARRAY(
            SELECT p.expires_at_unix_ms-m.materialized_at
            FROM game_spell_field_temporal_schedules p
            WHERE p.item_instance_id=i.item_instance_id ORDER BY p.source_stage)
         FROM game_item_instances i JOIN game_item_mint_receipts m USING(item_instance_id)
         WHERE i.item_instance_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(corpse))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(spent, "oteryn:item.tibia.i4063");
    assert_eq!(elapsed, [10_000, 310_000, 610_000]);
    Ok(())
}

async fn drag_skinning_corpse(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
    corpse: [u8; 16],
    target_x: u16,
    command: u64,
) -> TestResult {
    use crate::durability::item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest};
    use crate::durability::map_item_mint_audit::map_item_spatial_position;
    use crate::foundation::{CommandId, CommandRef};

    let (source, content_revision, placement_context) =
        sqlx::query_as::<_, (Vec<u8>, String, Vec<u8>)>(
            "SELECT spatial_position,content_revision,native_room_placement_context
             FROM game_item_ground_locations WHERE item_instance_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(corpse))
        .fetch_one(&h.pool)
        .await?;
    let destination = map_item_spatial_position(target_x, 0, -7);
    assert_ne!(source, destination);
    let permit = owner.optional_spell_lane_permit().await.ok_or("corpse drag lane")?;
    owner
        .root
        .commit_item_loop_move(
            &permit,
            owner.character,
            owner.holder,
            fence,
            CommandRef::new(
                fence.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            LoopMoveRequest {
                item: corpse,
                count: None,
                pickup_cell: Some(source),
                destination: LoopDestination::Ground(LoopGround {
                    spatial_position: destination,
                    map_revision: crate::map::overlay::map_revision(owner.bundle_map().ok_or("fixture bundle map")?.overlay.base()),
                    content_revision,
                    placement_context,
                }),
            },
        )
        .await
        .map_err(debug)?
        .map_err(|error| format!("corpse drag {error:?}"))?;
    let moved: bool = sqlx::query_scalar("SELECT game_ordinary_corpse_loop_ground($1)")
        .bind(sqlx::types::Uuid::from_bytes(corpse))
        .fetch_one(&h.pool)
        .await?;
    assert!(
        moved,
        "a genuine Item loop receipt names the current Ground custody"
    );
    Ok(())
}

/// Move the fixture's original clock, leaving the real deadline worker to produce receipts.
async fn advance_corpse_decay(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    corpse: [u8; 16],
    millis: i64,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_mint_receipts SET materialized_at=materialized_at-$2 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(corpse.as_slice()).bind(millis).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms=expires_at_unix_ms-$2 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(corpse.as_slice()).bind(millis).execute(&mut *tx).await?;
    tx.commit().await?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    Ok(())
}
