//! C20b: production dispatch death settlement on routed PostgreSQL, including durable replay.
use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::death::{EquipmentSlot, EquippedItem, PveDeathInput, calculate_pve_death};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use crate::spell::mana_training::CompiledTrainingFormula;
use oteryn_simulation_determinism::{DecisionOccurrenceId, ExactI64, GameplayDecisionRoot};
use sqlx::ConnectOptions;

#[derive(Default)]
struct Case {
    amulet: bool,
    skull: i16,
    blessings: u8,
    interrupt: bool,
    exempt: bool,
    report: bool,
    pickup: bool,
}

fn scenario(case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| run_case(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "death test thread panicked")?
        .map_err(Into::into)
}

async fn run_case(admin: String, case: Case) -> TestResult {
    let Case {
        amulet,
        skull,
        blessings,
        interrupt,
        exempt,
        report,
        pickup,
    } = case;
    let h = Harness::create_with_admission_seed(admin, "dispatch_death_items", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "content-1",
    )
    .map_err(debug)?;
    let before = DurableBuildState::default();
    let after = convert_vocation(&formula, &before, "druid").map_err(debug)?;
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    if !exempt {
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(100)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before,
                    after,
                    pruned_stance: None,
                },
                &formula,
            )
            .await
            .map_err(debug)?;
    }
    let mut entries = vec![("oteryn:item.tibia.i3031", 5)];
    if pickup {
        entries.push(("oteryn:item.tibia.i2854", 1));
    }
    super::item_look_fixtures::seed_main_backpack(&h, &entries).await?;
    let child = id(if pickup { 72 } else { 71 });
    let child_before = backpack_child_snapshot(&h, child).await?;
    assert_eq!(child_before.len(), 1);
    // Initial custody fixture only; death and all item changes use the real runtime writers.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    if pickup {
        // Seed the custody left by a Store claim. Death and pickup use the real writers.
        sqlx::query(
            "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause)
             VALUES($1,$2,$3,'STORE_PURCHASE')",
        )
        .bind(sqlx::types::Uuid::from_bytes(child))
        .bind(sqlx::types::Uuid::from_bytes(id(42)))
        .bind(sqlx::types::Uuid::from_bytes(id(41)))
        .execute(&mut *tx)
        .await?;
    }
    if amulet {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3057','definition-r1',1,1,encode($3,'hex')::uuid)")
            .bind(id(75).as_slice()).bind(id(42).as_slice()).bind(id(76).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,7,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(75).as_slice()).bind(id(42).as_slice()).bind(id(76).as_slice()).execute(&mut *tx).await?;
    }
    if skull > 0 {
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,clock_timestamp()+interval '1 day')")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(skull).execute(&mut *tx).await?;
    }
    let blessing_keys: Vec<String> = (0..blessings).map(|i| format!("blessing-{i}")).collect();
    for key in &blessing_keys {
        sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,$2,'fixture')")
            .bind(id(41).as_slice()).bind(key).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(&h, &authority);
    let mut request = death_request(90)?;
    request.held_blessings = blessing_keys;
    if interrupt {
        sqlx::raw_sql("CREATE FUNCTION test_interrupt_death() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.source_slot=9 THEN RAISE EXCEPTION 'injected crash before backpack drop'; END IF; RETURN NEW; END $$; CREATE TRIGGER test_interrupt_death BEFORE INSERT ON game_player_death_item_records FOR EACH ROW EXECUTE FUNCTION test_interrupt_death()")
            .execute(&h.pool).await?;
        assert!(
            owner
                .settle_source_player_death(current, request.clone(), None, None)
                .await
                .is_err()
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_death_item_records")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        let stored = h
            .root
            .reconcile_character_death(&authority, request.occurrence)
            .await
            .map_err(debug)?
            .ok_or("death receipt lost")?;
        let after = crate::durability::character_progression::CurrentCharacterGameplayFence {
            expected_character_revision: stored.committed_character_revision,
            ..current
        };
        assert!(
            h.root
                .consume_pending_respawn(&authority, &h.node, after, Some(stored.occurrence))
                .await
                .is_err()
        );
        sqlx::raw_sql("DROP TRIGGER test_interrupt_death ON game_player_death_item_records; DROP FUNCTION test_interrupt_death()")
            .execute(&h.pool).await?;
        // Reconstruct both owner and runtime, just as restart admission does.
        let restarted = Dependencies::new()?;
        let reconnect = restarted.owner(&h, &authority);
        let permit = reconnect
            .optional_spell_lane_permit()
            .await
            .ok_or("lane unavailable")?;
        reconnect
            .resume_pending_player_death_items(&permit, after)
            .await
            .map_err(debug)?;
        drop(permit);
    }
    let committed = owner
        .settle_source_player_death(current, request.clone(), None, None)
        .await
        .map_err(debug)?;
    let mut equipment = vec![EquippedItem {
        slot: EquipmentSlot::Container,
        item: id(70),
    }];
    if amulet {
        equipment.push(EquippedItem {
            slot: EquipmentSlot::Necklace,
            item: id(75),
        });
    }
    equipment.sort_by_key(|entry| entry.slot);
    let (expected_amulet, expected_lost) = if exempt {
        (None, Vec::new())
    } else if skull > 0 {
        (None, equipment.iter().map(|entry| entry.item).collect())
    } else {
        let root = deps
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        let expected = calculate_pve_death(
            &PveDeathInput {
                level: 50,
                total_experience: ExactI64::new(1000),
                regular_blessings: blessings,
                promotion_benefit_current: false,
                has_vocation: true,
                equipment: &equipment,
                necklace_is_amulet_of_loss: amulet,
            },
            &GameplayDecisionRoot::from_bytes(root),
            DecisionOccurrenceId::from_bytes(*request.occurrence.as_bytes()),
        )
        .map_err(debug)?;
        (
            expected.amulet_of_loss_consumed,
            expected
                .lost_items
                .into_iter()
                .map(|entry| entry.item)
                .collect::<Vec<_>>(),
        )
    };
    let selection = committed
        .items
        .as_ref()
        .ok_or("missing persisted selection")?;
    assert_eq!(selection.amulet, expected_amulet);
    assert_eq!(selection.lost, expected_lost);
    let should_burn = expected_amulet.is_some();
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(DISTINCT e.parent_item_instance_id),count(e.item_instance_id),count(g.item_instance_id)
         FROM game_player_death_item_records r
         LEFT JOIN game_item_corpse_container_entries e ON e.item_instance_id=r.item_instance_id
         LEFT JOIN game_item_ground_locations g ON g.item_instance_id=r.item_instance_id
         WHERE r.death_occurrence_id=encode($1,'hex')::uuid AND r.operation=1",
    )
    .bind(committed.occurrence.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(counts, (i64::from(!expected_lost.is_empty()), i64::try_from(expected_lost.len())?, 0));
    // A lost backpack carries its child by identity, without expanding the death plan.
    let parent_query = if expected_lost.contains(&id(70)) && !pickup {
        "SELECT parent_item_instance_id::text FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid"
    } else {
        "SELECT parent_item_instance_id::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid"
    };
    let parent: String = sqlx::query_scalar(parent_query)
        .bind(child.as_slice())
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        parent.replace('-', ""),
        id(70)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert_eq!(
        backpack_child_snapshot(&h, child).await?,
        child_before,
        "death preserves the child ItemInstance and exact logical placement"
    );
    if amulet {
        let lifecycle: i16 = sqlx::query_scalar("SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(75).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(lifecycle, if should_burn { 2 } else { 1 });
    }
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_death_item_records")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        records,
        i64::try_from(expected_lost.len() + usize::from(should_burn))?
    );
    // Reconstruct the dispatch owner: no in-memory plan survives, and replay must read the receipt.
    drop(owner);
    drop(deps);
    drop(authority);
    let options = h.pool.connect_options();
    let reopened =
        crate::durability::DurabilityRoot::connect_test_runtime(options.to_url_lossy().as_str())?;
    assert!(reopened.maintain_ready_once().await?);
    let authority = reopened
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let restarted = Dependencies::new()?;
    let mut owner = restarted.owner(&h, &authority);
    owner.root = &reopened;
    let replay = owner
        .settle_source_player_death(current, request, None, None)
        .await
        .map_err(debug)?;
    assert_eq!(committed, replay);
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_death_item_records")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(after, records);
    assert_eq!(
        backpack_child_snapshot(&h, child).await?,
        child_before,
        "death replay preserves the same child and placement provenance"
    );
    reopened
        .consume_pending_respawn(
            &authority,
            &h.node,
            crate::durability::character_progression::CurrentCharacterGameplayFence {
                expected_character_revision: committed.committed_character_revision,
                ..current
            },
            Some(committed.occurrence),
        )
        .await
        .map_err(debug)?
        .ok_or("pending respawn lost")?;
    if report {
        check_death_outcome(&h, &restarted, &owner, current, &committed, pickup).await?;
    }
    eprintln!(
        "C20b_POSTGRES_EXECUTED: amulet={amulet} skull={skull} corpse_entries={} records={records}; replay and respawn durable", counts.1
    );
    drop(owner);
    drop(authority);
    drop(reopened);
    drop(seal);
    h.cleanup().await
}

async fn backpack_child_snapshot(
    h: &Harness,
    child: [u8; 16],
) -> TestResult<Vec<(String, String)>> {
    Ok(sqlx::query_as("SELECT to_jsonb(i)::text,e.data::text FROM game_item_instances i JOIN (SELECT item_instance_id,to_jsonb(e)-'character_id' AS data FROM game_item_container_entries e WHERE item_instance_id=encode($1,'hex')::uuid UNION ALL SELECT item_instance_id,to_jsonb(n) FROM game_item_nested_entries n WHERE item_instance_id=encode($1,'hex')::uuid) e USING(item_instance_id) ORDER BY e.data::text LIMIT 2")
        .bind(child.as_slice()).fetch_all(&h.pool).await?)
}

#[test]
fn player_death_dispatch_drops_backpack_and_recovers() -> TestResult {
    scenario(Case::default())
}
#[test]
fn player_death_dispatch_burns_amulet_and_recovers() -> TestResult {
    scenario(Case {
        amulet: true,
        ..Case::default()
    })
}
#[test]
fn player_death_dispatch_red_skull_drops_amulet_and_backpack() -> TestResult {
    scenario(Case {
        amulet: true,
        skull: 1,
        ..Case::default()
    })
}

#[test]
fn player_death_dispatch_black_skull_full_loss() -> TestResult {
    scenario(Case {
        amulet: true,
        skull: 2,
        ..Case::default()
    })
}
#[test]
fn player_death_dispatch_five_blessings_preserve_amulet_and_items() -> TestResult {
    scenario(Case {
        amulet: true,
        blessings: 5,
        ..Case::default()
    })
}
#[test]
fn player_death_dispatch_no_vocation_preserves_amulet_and_items() -> TestResult {
    scenario(Case {
        amulet: true,
        exempt: true,
        ..Case::default()
    })
}
#[test]
fn player_death_dispatch_reconnect_resumes_partial_drops_before_respawn() -> TestResult {
    scenario(Case {
        amulet: true,
        skull: 1,
        interrupt: true,
        ..Case::default()
    })
}

#[test]
fn player_death_dispatch_one_blessing_uses_canonical_draw() -> TestResult {
    scenario(Case {
        blessings: 1,
        ..Case::default()
    })
}

#[test]
fn player_death_dispatch_reports_retained_magic_loss_and_committed_backpack() -> TestResult {
    scenario(Case {
        report: true,
        ..Case::default()
    })
}

#[test]
fn player_death_dispatch_reports_empty_losses_for_no_loss_death() -> TestResult {
    scenario(Case {
        exempt: true,
        report: true,
        ..Case::default()
    })
}

#[test]
fn player_death_report_survives_pickup_into_retained_backpack() -> TestResult {
    scenario(Case {
        skull: 1,
        report: true,
        pickup: true,
        ..Case::default()
    })
}

async fn check_death_outcome(
    h: &Harness,
    deps: &Dependencies,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    current: crate::durability::character_progression::CurrentCharacterGameplayFence,
    death: &crate::durability::character_death::CommittedCharacterDeath,
    pickup: bool,
) -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    use crate::domain::character_build::{BuildFormula, MIN_SKILL_LEVEL};
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use oteryn_protocol_oteryn::{CommandStatus, death_protection::DeathReportReply};

    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.initialize(owner).await;
    let mut admitted = deps.admitted;
    admitted.item_fence = Some(current.item_fence());
    admitted.continuity.connection_generation = current.connection_generation.get();
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let offer = |id, requires| OfferedCapability { id, requires };
    let offers = [
        offer(199, &[]),
        offer(382, &[]),
        offer(503, &[199]),
        offer(584, &[382, 503]),
        offer(692, &[584]),
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offers, &[199, 382, 503, 584]).ok_or("legacy selection")?;
    let (status, legacy) = exchange(owner, &mut admitted, 1, 6331, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let report = DeathReportReply::decode(&legacy)
        .and_then(|reply| reply.0)
        .ok_or("legacy report")?;
    assert_eq!(report.protection.occurrence, *death.occurrence.as_bytes());
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offers, &[199, 382, 503, 584, 692])
            .ok_or("outcome selection")?;
    if pickup {
        return check_outcome_after_pickup(h, owner, &mut admitted, death).await;
    }
    let selection = death.items.as_ref().ok_or("committed item selection")?;
    if selection.lost.is_empty() && selection.amulet.is_none() {
        let (status, bytes) = exchange(owner, &mut admitted, 2, 6331, &[]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(bytes, [legacy.as_slice(), &[0, 0, 0]].concat());
        eprintln!("DEATH_OUTCOME_POSTGRES_EXECUTED: empty skill and item losses");
        return Ok(());
    }

    let (controller, _) = super::death_ml_loss_composed::production_generation_with_pin(
        deps.admitted.world_id,
        "content-1",
    )?;
    let active = controller.active().ok_or("active generation")?;
    let formula = active
        .native_gameplay()
        .and_then(|native| native.training_formula())
        .ok_or("training formula")?;
    let required = formula
        .required("druid", 0, 2)
        .ok_or("druid magic level two")?;
    let mana_spent = required / 4;
    assert_eq!(mana_spent * 4, required);

    // Current deaths preserve skills. Load the shape a historical writer
    // stored for magic level 1 -> 0. The item audit came from the real writer.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_character_death_receipts d
         SET vocation='druid', magic_level_before=1, mana_spent_before=$2,
             magic_level_after=0, mana_spent_after=0,
             fist_level_before=$3, club_level_before=$3, sword_level_before=$3,
             axe_level_before=$3, distance_level_before=$3, shielding_level_before=$3,
             fishing_level_before=$3, fist_tries_before=0, club_tries_before=0,
             sword_tries_before=0, axe_tries_before=0, distance_tries_before=0,
             shielding_tries_before=0, fishing_tries_before=0,
             fist_level_after=$3, club_level_after=$3, sword_level_after=$3,
             axe_level_after=$3, distance_level_after=$3, shielding_level_after=$3,
             fishing_level_after=$3, fist_tries_after=0, club_tries_after=0,
             sword_tries_after=0, axe_tries_after=0, distance_tries_after=0,
             shielding_tries_after=0, fishing_tries_after=0,
             stamina_minutes_before=b.stamina_minutes, stamina_minutes_after=b.stamina_minutes,
             offline_pool_s_before=b.offline_pool_s, offline_pool_s_after=b.offline_pool_s,
             offline_skill_before=b.offline_skill, offline_skill_after=b.offline_skill,
             command_binding=decode('02','hex') || $4 || substring(d.command_binding from 2)
         FROM game_character_build_state b
         WHERE d.death_occurrence_id=encode($1,'hex')::uuid AND b.character_id=d.character_id",
    )
    .bind(death.occurrence.as_bytes().as_slice())
    .bind(i64::try_from(mana_spent)?)
    .bind(i32::from(MIN_SKILL_LEVEL))
    .bind(formula.digest().as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    // Simulate a later definition and quantity change to prove the report
    // reads the immutable death-time item state.
    let (item_type, count): (String, i64) = sqlx::query_as(
        "SELECT definition_production_key,quantity FROM game_item_instances
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(70).as_slice())
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE game_item_instances SET definition_production_key='oteryn:item.tibia.i3031',
         quantity=2 WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(70).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let (status, bytes) = exchange(owner, &mut admitted, 2, 6331, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let percent_at = legacy.len() + 4; // Skill count, family and level.
    let mut expected = legacy;
    expected.extend_from_slice(&[1, 0, 1, 0]);
    expected.extend_from_slice(&i16::MIN.to_le_bytes());
    expected.extend_from_slice(&1_u16.to_le_bytes());
    expected.extend_from_slice(&id(70));
    expected.extend_from_slice(&[u8::try_from(count)?, 1]);
    expected.extend_from_slice(&u16::try_from(item_type.len())?.to_le_bytes());
    expected.extend_from_slice(item_type.as_bytes());
    assert_eq!(
        bytes, expected,
        "historical formula is absent from the admission owner"
    );

    // Use the original pinned formula for the same historical receipt.
    let mut original_formula_owner = deps.owner_from(owner.root, owner.holder, owner.character);
    original_formula_owner.active_generation = Some(active);
    // The same login keeps its command stream across the content projection.
    original_formula_owner.states = owner.states.clone();
    let (status, bytes) = exchange(&original_formula_owner, &mut admitted, 3, 6331, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    expected[percent_at..percent_at + 2].copy_from_slice(&2_500_i16.to_le_bytes());
    assert_eq!(bytes, expected);
    eprintln!("DEATH_OUTCOME_POSTGRES_EXECUTED: retained magic loss and committed backpack");
    Ok(())
}

async fn check_outcome_after_pickup(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    death: &crate::durability::character_death::CommittedCharacterDeath,
) -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    use crate::durability::item_loop_move::ItemLoopContent as _;
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_transfer::{
        ItemTransferDestination, ItemTransferOutcome, ItemTransferRequest, ItemWeightLookup as _,
    };
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use crate::interaction_chest_use::entry_chest;
    use oteryn_protocol_oteryn::{
        CommandStatus,
        death_protection::{COMMAND_TYPE_DEATH_REPORT_QUERY, DeathReportReply},
    };

    let (status, before) =
        exchange(owner, admitted, 2, COMMAND_TYPE_DEATH_REPORT_QUERY, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let (_, outcome) = DeathReportReply::decode_with_outcome(&before).ok_or("completed report")?;
    let items = outcome.ok_or("death outcome")?.items;
    assert_eq!(items.len(), 1);
    let item = id(71);
    assert_eq!(items[0].instance, item);
    assert!(!items[0].backpack);

    let (generation, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        admitted.world_id,
        None,
    );
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let native = generation
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native item rules")?;
    // The death writer put the loss in the corpse. Take it out with the same
    // fenced corpse-to-backpack TRANSFER that a corpse pickup command commits.
    let weights = NativeItemWeights(native);
    let facts = |key: &str| {
        weights.loop_facts(&TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "definition-r1".into(),
        })
    };
    let fence = admitted.item_fence.ok_or("pickup fence")?;
    let mut candidate = owner
        .root
        .freeze_item_transfer(
            owner.character,
            owner.holder,
            fence,
            ItemTransferRequest {
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(800).map_err(debug)?,
                ),
                source_item_instance_id: item,
                weight_generation_digest: weights.generation_digest(),
                destination: ItemTransferDestination::MainBackpack,
                item: facts("oteryn:item.tibia.i3031").ok_or("lost item facts")?,
                backpack: Some(facts("oteryn:item.tibia.i2854").ok_or("backpack facts")?),
                content_revision: entry_chest::CONTENT_REVISION.to_owned(),
                ruleset_revision: entry_chest::RULESET_REVISION.to_owned(),
                sim_revision: entry_chest::SIM_REVISION.to_owned(),
            },
            &weights,
        )
        .await
        .map_err(debug)?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("pickup lane")?;
    let outcome = owner
        .root
        .commit_item_transfer(
            &permit,
            owner.character,
            owner.holder,
            fence,
            &mut candidate,
            &weights,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, ItemTransferOutcome::Committed(_)));
    drop(permit);

    let live_complete: bool = sqlx::query_scalar("SELECT game_player_death_items_complete($1)")
        .bind(sqlx::types::Uuid::from_bytes(*death.occurrence.as_bytes()))
        .fetch_one(&h.pool)
        .await?;
    assert!(!live_complete, "pickup must invalidate the live predicate");
    let (status, after) =
        exchange(owner, admitted, 3, COMMAND_TYPE_DEATH_REPORT_QUERY, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(after, before);
    Ok(())
}
