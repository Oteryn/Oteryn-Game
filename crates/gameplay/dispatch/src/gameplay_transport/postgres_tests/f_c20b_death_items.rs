//! C20b durable item settlement, replay and donor parity.
use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::CharacterId;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_death::CommittedCharacterDeath;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::player_death_items::{
    PlayerDeathAmuletCause, PlayerDeathItemOutcome, PlayerDeathItemRequest,
};
use crate::foundation::ConnectionGeneration;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use crate::spell::mana_training::CompiledTrainingFormula;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sqlx::types::Uuid;

const AMULET: &str = "oteryn:item.tibia.i3057";
const HEAD: &str = "oteryn:item.tibia.i3354";
const ARMOR: &str = "oteryn:item.tibia.i3359";
const REPLACEMENT_BAG: &str = "oteryn:item.tibia.i2853";

#[derive(Clone, Copy)]
enum Case {
    Refusals,
    BurnReplay,
    StaleDrop,
    Parity { blessings: u8, amulet: bool },
}

#[test]
fn rejected_death_items_leave_custody_unchanged_and_respawn_pending() -> TestResult {
    scenario(
        stringify!(rejected_death_items_leave_custody_unchanged_and_respawn_pending),
        Case::Refusals,
    )
}

#[test]
fn successor_replays_unacknowledged_amulet_burn_exactly_once() -> TestResult {
    scenario(
        stringify!(successor_replays_unacknowledged_amulet_burn_exactly_once),
        Case::BurnReplay,
    )
}

#[test]
fn stale_owner_cannot_finish_interrupted_drops_after_generation_advances() -> TestResult {
    scenario(
        stringify!(stale_owner_cannot_finish_interrupted_drops_after_generation_advances),
        Case::StaleDrop,
    )
}

#[test]
fn death_item_selection_uses_independent_slot_draws_and_five_blessing_boundary() -> TestResult {
    let name =
        stringify!(death_item_selection_uses_independent_slot_draws_and_five_blessing_boundary);
    for (blessings, amulet) in [(1, false), (4, true), (5, true)] {
        scenario(name, Case::Parity { blessings, amulet })?;
    }
    Ok(())
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_c20b_items", true, false).await?;
            let result = settle_case(&h, case).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn equip(h: &Harness, items: &[(i16, u8, &str)]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES($1,1) ON CONFLICT DO NOTHING")
        .bind(Uuid::from_bytes(id(41))).execute(&mut *tx).await?;
    for &(slot, tag, definition) in items {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES($1,$2,'Item',$3,'definition-r1',1,1,$4)")
            .bind(Uuid::from_bytes(id(tag))).bind(Uuid::from_bytes(id(42))).bind(definition)
            .bind(Uuid::from_bytes(id(tag + 10))).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES($1,$2,$3,$4,$5)")
            .bind(Uuid::from_bytes(id(41))).bind(slot).bind(Uuid::from_bytes(id(tag)))
            .bind(Uuid::from_bytes(id(42))).bind(Uuid::from_bytes(id(tag + 10))).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn set_skull(h: &Harness, skull: i16) -> TestResult {
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES($1,$2,$3,clock_timestamp()+interval '1 day')")
        .bind(Uuid::from_bytes(id(41))).bind(Uuid::from_bytes(id(42))).bind(skull)
        .execute(&h.pool).await?;
    Ok(())
}

async fn settle_case(h: &Harness, case: Case) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "content-1",
    )
    .map_err(debug)?;
    let before = DurableBuildState::default();
    let after = convert_vocation(&formula, &before, "druid").map_err(debug)?;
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
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3031", 5)]).await?;
    let amulet = !matches!(case, Case::Parity { amulet: false, .. });
    equip(h, &[(1, 73, HEAD), (2, 74, ARMOR)]).await?;
    if amulet {
        equip(h, &[(7, 75, AMULET)]).await?;
    }
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let mut request = death_request(90)?;
    if let Case::Parity { blessings, amulet } = case {
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *seed)
            .await?;
        for index in 0..blessings {
            let key = format!("blessing-{index}");
            sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES($1,$2,'fixture')")
                .bind(Uuid::from_bytes(id(41))).bind(&key).execute(&mut *seed).await?;
            request.held_blessings.push(key);
        }
        seed.commit().await?;
        let root = GameplayDecisionRoot::from_bytes(
            deps.runtime
                .lock()
                .await
                .content_pin()
                .server_artifact_digest(),
        );
        if !amulet {
            // Select a discriminating occurrence with a mix of losses and retains.
            for tag in 101..=254 {
                request.occurrence = death_request(tag)?.occurrence;
                let lost = donor_draws(&root, &request.occurrence)?;
                if lost.contains(&id(70)) && lost.contains(&id(73)) != lost.contains(&id(74)) {
                    break;
                }
            }
        }
        // Crystal 201189f8, data/libs/systems/blessing.lua:82–92 puts the skull
        // check before protection and skips the draw with five blessings or AoL.
        // The four/five AoL burn boundary follows the Oteryn death decision §4.3.3.
        let expected = match (blessings, amulet) {
            (1, false) => {
                let lost = donor_draws(&root, &request.occurrence)?;
                assert!(lost.contains(&id(70)) && lost.len() == 2);
                (None, lost)
            }
            (4, true) => (Some(id(75)), vec![]),
            (5, true) => (None, vec![]),
            _ => return Err("unexpected parity fixture".into()),
        };
        let death = owner
            .settle_source_player_death(current, request, None, None)
            .await
            .map_err(debug)?;
        assert_eq!(death.blessings_before.len(), usize::from(blessings));
        assert!(death.blessings_after.is_empty());
        let selected = death.items.ok_or("missing death selection")?;
        assert_eq!((selected.amulet, selected.lost), expected);
        let mut ground = expected.1;
        ground.sort();
        assert_eq!(ground_items(h).await?, ground);
        if amulet {
            assert_eq!(
                amulet_lifecycle(h).await?,
                if blessings == 4 { 2 } else { 1 }
            );
            assert_eq!(
                item_records(h).await?,
                if blessings == 4 { vec![id(75)] } else { vec![] }
            );
        }
        return Ok(());
    }
    if matches!(case, Case::StaleDrop) {
        set_skull(h, 1).await?;
    }
    if !matches!(case, Case::BurnReplay) {
        sqlx::raw_sql(
            "CREATE FUNCTION f_c20b_interrupt() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE EXCEPTION 'fixture interrupted death item write'; END $$;
            CREATE TRIGGER f_c20b_interrupt BEFORE INSERT ON game_player_death_item_records
            FOR EACH ROW EXECUTE FUNCTION f_c20b_interrupt()",
        )
        .execute(&h.pool)
        .await?;
    }
    let original_custody = custody(h).await?;
    let result = owner
        .settle_source_player_death(current, request.clone(), None, None)
        .await;
    let death = h
        .root
        .reconcile_character_death(&authority, request.occurrence)
        .await
        .map_err(debug)?
        .ok_or("missing durable death receipt")?;
    current.expected_character_revision = death.committed_character_revision;
    if matches!(case, Case::BurnReplay) {
        // Discard the result as the disconnected client would discard an inventory update.
        drop(result);
        assert_eq!(item_records(h).await?, vec![id(75)]);
        assert_eq!(amulet_lifecycle(h).await?, 2);
    } else {
        assert!(
            matches!(result, Err(CharacterProgressionError::Unavailable(_))),
            "{result:?}"
        );
        assert_eq!(amulet_lifecycle(h).await?, 1);
        assert!(item_records(h).await?.is_empty());
        assert!(ground_items(h).await?.is_empty());
        assert_eq!(custody(h).await?, original_custody);
        assert_pending(&owner, current, &death).await?;
        sqlx::query("DROP TRIGGER f_c20b_interrupt ON game_player_death_item_records")
            .execute(&h.pool)
            .await?;
    }
    let settled_custody = custody(h).await?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("death item lane")?;
    if matches!(case, Case::Refusals) {
        // A busy holder is named, so that the login after the death waits and asks again.
        let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        let busy = owner
            .apply_player_death_items(&permit, current, &death)
            .await;
        held.return_to_pool_observed_until(
            std::time::Instant::now() + std::time::Duration::from_secs(1),
        )
        .await;
        drop(held);
        assert!(
            matches!(&busy, Err(CharacterProgressionError::Unavailable(error))
                if error.is_holder_unavailable()),
            "{busy:?}"
        );
        assert!(item_records(h).await?.is_empty());
        assert_pending(&owner, current, &death).await?;
        let wrong_character = CurrentCharacterGameplayFence {
            character_id: CharacterId::from_bytes(id(99)).map_err(debug)?,
            ..current
        };
        assert!(matches!(
            owner
                .apply_player_death_items(&permit, wrong_character, &death)
                .await,
            Err(CharacterProgressionError::AuthorityRejected)
        ));
        let mut forged = death.clone();
        forged
            .items
            .as_mut()
            .ok_or("missing item selection")?
            .amulet = Some([0; 16]);
        assert!(matches!(
            owner
                .apply_player_death_items(&permit, current, &forged)
                .await,
            Err(CharacterProgressionError::InvalidInput)
        ));
        // The helmet is a valid drop target with live custody, but the immutable
        // receipt selects only the amulet burn.
        let selected = forged.items.as_mut().ok_or("missing item selection")?;
        selected.amulet = None;
        selected.lost.push(id(73));
        let rejected = owner
            .apply_player_death_items(&permit, current, &forged)
            .await;
        assert!(
            matches!(rejected, Err(CharacterProgressionError::Unavailable(_))),
            "unselected helmet drop returned {rejected:?}"
        );
        assert_eq!(amulet_lifecycle(h).await?, 1);
        assert!(item_records(h).await?.is_empty());
        assert!(ground_items(h).await?.is_empty());
        assert_eq!(custody(h).await?, original_custody);
        assert_pending(&owner, current, &death).await?;
        return Ok(());
    }
    let generation = current.connection_generation.get() + 1;
    assert_eq!(sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=$1")
        .bind(Uuid::from_bytes(*current.game_session_id.as_bytes())).execute(&h.pool).await?.rows_affected(), 1);
    if matches!(case, Case::StaleDrop) {
        assert!(matches!(
            owner
                .apply_player_death_items(&permit, current, &death)
                .await,
            Err(CharacterProgressionError::Unavailable(_))
        ));
        assert!(item_records(h).await?.is_empty());
        assert!(ground_items(h).await?.is_empty());
        assert_eq!(custody(h).await?, original_custody);
    }
    drop(permit);
    let successor_fence = CurrentCharacterGameplayFence {
        connection_generation: ConnectionGeneration::new(generation).map_err(debug)?,
        ..current
    };
    let restarted = Dependencies::new()?;
    let successor = restarted.owner(h, &authority);
    let permit = successor
        .optional_spell_lane_permit()
        .await
        .ok_or("successor lane")?;
    successor
        .resume_pending_player_death_items(&permit, successor_fence)
        .await
        .map_err(debug)?;
    if matches!(case, Case::BurnReplay) {
        let cause = PlayerDeathAmuletCause {
            death_occurrence: *death.occurrence.as_bytes(),
            item_instance: id(75),
        };
        assert_eq!(
            h.root
                .commit_player_death_amulet(
                    &permit,
                    &authority,
                    &h.node,
                    successor_fence.item_fence(),
                    cause,
                    PlayerDeathItemRequest::selected(&death, id(75), true).map_err(debug)?,
                )
                .await
                .map_err(debug)?,
            PlayerDeathItemOutcome::Replay
        );
        assert_eq!(item_records(h).await?, vec![id(75)]);
        assert_eq!(amulet_lifecycle(h).await?, 2);
        assert_eq!(custody(h).await?, settled_custody);
        assert!(ground_items(h).await?.is_empty());
    } else {
        assert_eq!(item_records(h).await?, vec![id(70), id(73), id(74), id(75)]);
        assert_eq!(ground_items(h).await?, vec![id(70), id(73), id(74), id(75)]);
        assert_eq!(amulet_lifecycle(h).await?, 1);
    }
    drop(permit);
    assert!(
        h.root
            .consume_pending_respawn(&authority, &h.node, successor_fence, Some(death.occurrence))
            .await
            .map_err(debug)?
            .is_some()
    );
    Ok(())
}

fn donor_draws(
    root: &GameplayDecisionRoot,
    occurrence: &crate::durability::character_death::PlayerDeathOccurrence,
) -> TestResult<Vec<[u8; 16]>> {
    // Crystal 201189f8, data/libs/systems/blessing.lua:36–45,82–92,101–115.
    // One blessing gives the container 70% and each other slot its own 7%.
    // Use Oteryn's seeded draw primitive to feed the donor probabilities.
    let mut dropped = Vec::new();
    for (slot, item, percent) in [(0, 73, 7), (2, 70, 70), (3, 74, 7)] {
        let draw = deterministic_decision_u64(
            root,
            DecisionOccurrenceId::from_bytes(*occurrence.as_bytes()),
            "oteryn.death.item_loss.v1",
            slot,
        )
        .map_err(debug)?;
        if u128::from(draw) * 100 < percent * (1_u128 << 64) {
            dropped.push(id(item));
        }
    }
    Ok(dropped)
}

async fn assert_pending(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    current: CurrentCharacterGameplayFence,
    death: &CommittedCharacterDeath,
) -> TestResult {
    assert!(
        owner
            .root
            .consume_pending_respawn(
                owner.character,
                owner.holder,
                current,
                Some(death.occurrence)
            )
            .await
            .is_err()
    );
    assert_eq!(
        owner
            .root
            .pending_player_death_item_occurrence(owner.character, owner.holder, current)
            .await
            .map_err(debug)?,
        Some(death.occurrence)
    );
    Ok(())
}

async fn item_records(h: &Harness) -> TestResult<Vec<[u8; 16]>> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT item_instance_id FROM game_player_death_item_records ORDER BY item_instance_id LIMIT 11")
        .fetch_all(&h.pool).await?;
    Ok(ids.into_iter().map(|value| *value.as_bytes()).collect())
}

/// The dropped items. The one Ground row a death may create is the corpse that holds all of them.
async fn ground_items(h: &Harness) -> TestResult<Vec<[u8; 16]>> {
    let ground: Vec<Uuid> = sqlx::query_scalar("SELECT item_instance_id FROM game_item_ground_locations ORDER BY item_instance_id LIMIT 11")
        .fetch_all(&h.pool).await?;
    let held: Vec<(Uuid, Uuid)> = sqlx::query_as("SELECT item_instance_id,parent_item_instance_id FROM game_item_corpse_container_entries ORDER BY item_instance_id LIMIT 11")
        .fetch_all(&h.pool).await?;
    assert_eq!(ground.len(), usize::from(!held.is_empty()));
    assert!(held.iter().all(|(_, corpse)| ground.contains(corpse)));
    Ok(held
        .into_iter()
        .map(|(value, _)| *value.as_bytes())
        .collect())
}

/// The tile read of every step and spell answers for a cell a player died on: the body is one
/// ordinary Ground item that blocks nothing. A body of another map revision is not on the tile.
async fn assert_body_leaves_its_tile_open(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    room: &crate::content::QualifiedNativeEntryRoom,
    cell: crate::foundation::MovementLocalPosition,
    has_body: bool,
) -> TestResult {
    use crate::durability::native_world_items::SpellGroundTarget;
    use crate::durability::spell_item_transaction as item_tx;

    let (target, scope, generation) = {
        let runtime = owner.runtime.lock().await;
        (
            SpellGroundTarget::for_native_tile_read(room, &runtime, cell)?,
            runtime.binding().runtime_scope(),
            runtime.binding().scope_generation().get(),
        )
    };
    let body: Option<Uuid> =
        sqlx::query_scalar("SELECT item_instance_id FROM game_item_ground_locations LIMIT 1")
            .fetch_optional(&h.pool)
            .await?;
    assert_eq!(body.is_some(), has_body);
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("item lane")?;
    let mut tx = h.pool.begin().await?;
    let proof = item_tx::assert_spell_item_scope_in_transaction(
        &mut tx, &permit, &h.root, authority, &h.node, scope, generation,
    )
    .await
    .map_err(debug)?;
    let read = item_tx::read_qualification_scope_tile_in_transaction(&mut tx, &proof, &target)
        .await
        .map_err(debug)?;
    let found = read
        .items
        .iter()
        .find(|item| Some(item.item_instance_id) == body.map(Uuid::into_bytes));
    assert_eq!(found.is_some(), has_body);
    if let Some(item) = found {
        assert_eq!(item.definition.production_key, "oteryn:item.tibia.i4240");
        assert!(!item.blocks_movement && !item.blocks_projectile && !item.immovable_block_solid);
    }
    if let Some(body) = body {
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_item_ground_locations SET map_revision='map:'||repeat('08',32) WHERE item_instance_id=$1")
            .bind(body)
            .execute(&mut *tx)
            .await?;
        let read = item_tx::read_qualification_scope_tile_in_transaction(&mut tx, &proof, &target)
            .await
            .map_err(debug)?;
        assert!(
            read.items
                .iter()
                .all(|item| item.item_instance_id != body.into_bytes())
        );
    }
    tx.rollback().await?;
    Ok(())
}

async fn custody(h: &Harness) -> TestResult<Vec<(Uuid, i16, String, Option<i16>)>> {
    Ok(sqlx::query_as(
        "SELECT i.item_instance_id, i.lifecycle, i.state_revision::text, COALESCE(s.slot, CASE WHEN b.item_instance_id IS NOT NULL THEN 9::smallint END)
           FROM game_item_instances i
           LEFT JOIN game_character_equipment_slots s USING (item_instance_id)
           LEFT JOIN game_item_container_slots b USING (item_instance_id)
          ORDER BY i.item_instance_id LIMIT 11",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn amulet_lifecycle(h: &Harness) -> TestResult<i16> {
    Ok(
        sqlx::query_scalar("SELECT lifecycle FROM game_item_instances WHERE item_instance_id=$1")
            .bind(Uuid::from_bytes(id(75)))
            .fetch_one(&h.pool)
            .await?,
    )
}

#[test]
fn connected_lethal_combat_publishes_retained_equipment_and_exact_skull_drops() -> TestResult {
    let name =
        stringify!(connected_lethal_combat_publishes_retained_equipment_and_exact_skull_drops);
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        for skull in [0, 1, 2] {
            connected_death(skull, name)?;
        }
        Ok(())
    })
}

fn connected_death(skull: i16, name: &str) -> TestResult {
    use super::death_ml_loss_composed_fixtures::current_fence;
    use super::full_world_support::world_scenario;
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceRewardOccurrence,
    };
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn as protocol;
    use oteryn_simulation_determinism::ExactI64;
    use protocol::death_protection::{
        CAPABILITY_DEATH_AND_BLESSINGS_V1, CAPABILITY_DEATH_PROTECTION_V1,
        COMMAND_TYPE_DEATH_REPORT_QUERY, DeathReportReply,
    };
    use protocol::item_view::{self, CharacterInventory};

    world_scenario!(
        "f_c20b_connected",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let current = current_fence(&owner, session).await?;
            let formula = native.training_formula().ok_or("training formula")?;
            let before = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let after = convert_vocation(formula, &before, "druid").map_err(debug)?;
            owner
                .revision_sequencer
                .acquire(fence.character_id)
                .await
                .commit_build(
                    owner.root,
                    owner.character,
                    owner.holder,
                    current,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(100)).map_err(debug)?,
                        cause: BuildCause::VocationChoice,
                        before,
                        after,
                        pruned_stance: None,
                    },
                    formula,
                    None,
                )
                .await
                .map_err(debug)?;
            let current = current_fence(&owner, session).await?;
            let binding = owner
                .progression_binding(session)
                .ok_or("progression binding")?;
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    current,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(101))
                            .map_err(debug)?,
                        amount: ExactI64::new(98_800),
                        context: binding.context.clone(),
                        policy_revision: binding.policy_revision.clone(),
                        reward_revision: binding.reward_revision.clone(),
                        policy: binding.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
            owner.revision_sequencer =
                crate::durability::character_revision_sequencer::CharacterRevisionSequencer::new()
                    .into();
            equip(&h, &[(7, 75, AMULET), (1, 73, HEAD)]).await?;
            if skull != 0 {
                set_skull(&h, skull).await?;
            }
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    protocol::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
                    CAPABILITY_DEATH_PROTECTION_V1,
                    CAPABILITY_DEATH_AND_BLESSINGS_V1,
                    protocol::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                    protocol::cyclopedia_character::blessings_dialog::CAPABILITY_BLESSINGS_DIALOG_V1,
                ],
            )
            .ok_or("equipment capability selection")?;
            let backpack: Uuid = sqlx::query_scalar(
                "SELECT item_instance_id FROM game_item_container_slots WHERE character_id=$1",
            )
            .bind(Uuid::from_bytes(id(41)))
            .fetch_one(&h.pool)
            .await?;
            let death_cell = step_west(&mut owner, actor, session).await?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
            };
            let live_owner = &owner;
            let observing = async move {
                let mut initial = None;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == protocol::MessageType::SnapshotCommit {
                        break;
                    }
                    if envelope.message_type() == protocol::MessageType::SnapshotChunk {
                        for domain in protocol::decode_snapshot_chunk(envelope.payload())
                            .map_err(debug)?
                            .1
                        {
                            if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                                initial = Some(
                                    item_view::decode_character_inventory_with_equip_drop(
                                        domain.payload,
                                        true,
                                    )
                                    .map_err(debug)?,
                                );
                            }
                        }
                    }
                }
                let initial = initial.ok_or("initial inventory snapshot")?;
                assert!(initial.main_backpack.is_some());
                assert_eq!(initial.entries.len(), 1);
                assert_eq!(
                    initial
                        .equipment
                        .iter()
                        .map(|entry| entry.slot)
                        .collect::<Vec<_>>(),
                    [
                        item_view::EquipmentSlot::Head,
                        item_view::EquipmentSlot::Necklace
                    ]
                );
                {
                    let runtime = live_owner.runtime.lock().await;
                    let mut states = live_owner.states.spell_states.lock().await;
                    let lethal = states
                        .apply_creature_damage_native(
                            &runtime,
                            actor,
                            session,
                            100_000,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                live_owner.owner_now().get(),
                            ),
                        )
                        .ok_or("lethal creature damage")?;
                    assert_eq!(lethal.damage.health_after, 0);
                    assert!(states.player_death(&runtime, actor, session).is_some());
                }
                let published = loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == protocol::MessageType::StateDelta {
                        let delta =
                            protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            break item_view::decode_character_inventory_with_equip_drop(
                                delta.payload,
                                true,
                            )
                            .map_err(debug)?;
                        }
                    }
                };
                let expected = if skull == 0 {
                    CharacterInventory {
                        equipment: vec![initial.equipment[0]],
                        ..initial
                    }
                } else {
                    // The lost backpack is replaced by an empty bag, the fifth projected handle.
                    let bag = native
                        .item_index()
                        .and_then(|index| {
                            index.definition_ref("Item", REPLACEMENT_BAG, "definition-r1")
                        })
                        .ok_or("replacement bag reference")?;
                    CharacterInventory {
                        main_backpack: Some(item_view::ItemEntry {
                            appearance_id: 0,
                            handle: std::num::NonZeroU64::new(5).ok_or("handle")?,
                            item_definition_ref: bag,
                            count: std::num::NonZeroU32::MIN,
                            sub_type: 0,
                        }),
                        ..CharacterInventory::default()
                    }
                };
                assert_eq!(published, expected);
                let command_id = admitted.continuity.next_command_id;
                let command = protocol::encode_client_command(
                    admitted.continuity.connection_generation,
                    &protocol::ClientCommandValue {
                        command_id,
                        command_type: COMMAND_TYPE_DEATH_REPORT_QUERY,
                        payload: &[],
                    },
                )
                .map_err(debug)?;
                write_frame(&mut client, &command).await?;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == protocol::MessageType::CommandResult {
                        let result =
                            protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(result.status, protocol::CommandStatus::Accepted);
                        let report = DeathReportReply::decode(result.payload)
                            .and_then(|reply| reply.0)
                            .ok_or("durable death report")?;
                        break Ok::<_, Box<dyn std::error::Error>>(report.protection.occurrence);
                    }
                }
            };
            let observed = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(biased; observing, serving).0
            })
            .await
            .map_err(|_| "timed out waiting for connected death inventory")?;
            let result = async {
                let occurrence = observed?;
                let durable = h
                    .root
                    .reconcile_character_death(
                        &authority,
                        crate::durability::character_death::PlayerDeathOccurrence::from_bytes(
                            occurrence,
                        )
                        .map_err(debug)?,
                    )
                    .await
                    .map_err(debug)?
                    .ok_or("missing death receipt from client report")?;
                let selection = durable
                    .items
                    .ok_or("missing item selection from client report")?;
                let mut drops = if skull == 0 {
                    vec![]
                } else {
                    vec![*backpack.as_bytes(), id(73), id(75)]
                };
                drops.sort();
                assert_eq!(ground_items(&h).await?, drops);
                let mut selected_drops = selection.lost;
                selected_drops.sort();
                assert_eq!(selected_drops, drops);
                assert_eq!(selection.amulet, (skull == 0).then_some(id(75)));
                assert_eq!(amulet_lifecycle(&h).await?, if skull == 0 { 2 } else { 1 });
                assert_eq!(
                    item_records(&h).await?,
                    if skull == 0 { vec![id(75)] } else { drops }
                );
                assert_body_leaves_its_tile_open(
                    &h,
                    &owner,
                    &authority,
                    &room,
                    death_cell,
                    skull != 0,
                )
                .await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            }
            .await;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        }
    )
}
