use super::{
    Dependencies, TestResult,
    charm_progression_fixtures::seed,
    death_ml_loss_composed_fixtures::production_generation_with_pin,
    fixture::{Harness, debug, id, run},
    guild_wire_fixtures::exchange,
    prepare_current_session,
};
use crate::domain::bestiary::BestiaryRace;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::charm::{CharmAssignDisposition, CharmUnlockDisposition};
use oteryn_protocol_oteryn::charm_progression::{
    self as wire, CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
    CharmRemoveDisposition,
};
use std::num::NonZeroU32;

async fn exchange_payload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let ordinal = admitted.continuity.next_command_id;
    exchange(
        owner,
        admitted,
        ordinal,
        wire::COMMAND_TYPE_CHARM_PROGRESSION,
        payload,
    )
    .await
}

async fn reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: CharmProgressionAction,
) -> TestResult<CharmProgressionReply> {
    let payload = wire::encode_charm_progression_request(&action).map_err(debug)?;
    let (status, bytes) = exchange_payload(owner, admitted, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted, "{action:?}");
    wire::decode_charm_progression_reply(&bytes).map_err(debug)
}

#[test]
fn p01_expanded_charm_fees_make_exact_change_and_refund_points_only_on_reset() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p01-expanded-charm-fees", scenario)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED p01_expanded_charm_fees_make_exact_change_and_refund_points_only_on_reset"
    );
    Ok(())
}

async fn purse(harness: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT balance FROM game_account_bank_balances),
                COALESCE(sum(i.quantity) FILTER (WHERE i.definition_production_key = 'oteryn:item.tibia.i3035'), 0)::bigint,
                COALESCE(sum(i.quantity) FILTER (WHERE i.definition_production_key = 'oteryn:item.tibia.i3031'), 0)::bigint,
                (SELECT COALESCE(sum(fee_gold_units),0)::bigint FROM game_item_fee_burns)
           FROM game_item_container_entries e
           JOIN game_item_instances i USING (item_instance_id, world_id)
          WHERE i.lifecycle = 1",
    ).fetch_one(&harness.pool).await?)
}

async fn fill_backpack(harness: &Harness) -> TestResult {
    use crate::durability::item_fee_burn::test_support::{item, uuid};

    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for slot in 2_u8..=20 {
        let tag = 100 + slot;
        let row = format!(
            "{} INSERT INTO game_item_container_entries
             (character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
             VALUES ({},{},{},{},{slot},{});",
            item(tag, "oteryn:item.tibia.i2854", "definition-r1", 1),
            uuid(41), uuid(70), uuid(tag), uuid(42), uuid(150 + slot),
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(row))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn remove_backpack_fillers(harness: &Harness) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let count = sqlx::query(
        "WITH fillers AS (
             DELETE FROM game_item_container_entries WHERE placement_ordinal BETWEEN 2 AND 20
             RETURNING item_instance_id
         )
         DELETE FROM game_item_instances USING fillers
         WHERE game_item_instances.item_instance_id = fillers.item_instance_id",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    assert_eq!(count, 19);
    tx.commit().await?;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "p01_fee_parity", true, false).await?;
        prepare_current_session(&harness).await?;
        let races = crate::gameplay_transport::charm_progression::canonical_races()
            .ok_or("canonical Bestiary")?;
        let completed: Vec<&BestiaryRace> = races
            .iter()
            .filter(|race| race.final_kill_threshold() == 5000)
            .take(3)
            .collect();
        assert_eq!(completed.len(), 3);
        seed(&harness, &completed).await?;
        let level: i64 = sqlx::query_scalar("SELECT level FROM game_character_progression_state")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(level, 50);
        let mut inventory = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *inventory)
            .await?;
        assert_eq!(sqlx::query(
            "UPDATE game_item_instances SET definition_production_key = 'oteryn:item.tibia.i3035', quantity = 40
              WHERE definition_production_key = 'oteryn:item.tibia.i3031'"
        ).execute(&mut *inventory).await?.rows_affected(), 1);
        inventory.commit().await?;
        sqlx::query("INSERT INTO game_character_charm_expansions(character_id) VALUES(encode($1,'hex')::uuid)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = generation.active();
        dependencies.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(dependencies.actor)
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            dependencies.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        let mut admitted = dependencies.admitted;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                dependencies.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                        .map_err(debug)?,
                    current.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let offer = crate::gameplay_transport::charm_progression::offered(
            PRODUCTION_OFFERED_CAPABILITIES,
            owner.charm_progression_available(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offer,
            &[1, wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1],
        )
        .ok_or("selection")?;

        let clean = reply(&owner, &mut admitted, CharmProgressionAction::Query).await?;
        assert_eq!(clean.charms.charm_points_available, 300);
        let dodge_key = "oteryn:charm.dodge";
        let index = owner
            .imported_charms
            .catalogue()
            .definitions()
            .position(|definition| definition.key.as_str() == dodge_key)
            .ok_or("Dodge catalogue entry")?;
        let dodge = NonZeroU32::new(u32::try_from(index + 1)?).ok_or("Dodge wire ID")?;
        let race = clean.bestiary.first().ok_or("completed race")?.race;
        // Exercise the one-time waiver before the paid reset scenario.
        let unlocked = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Unlock {
                charm: dodge,
                expected_stage: 0,
            },
        )
        .await?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        let free = reply(&owner, &mut admitted, CharmProgressionAction::ResetAll).await?;
        assert_eq!(
            free.outcome,
            CharmProgressionOutcome::ResetAll(CharmRemoveDisposition::Removed)
        );
        assert_eq!(free.fee_gold, 0);
        assert_eq!(free.charms, clean.charms);
        let unlocked = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Unlock {
                charm: dodge,
                expected_stage: 0,
            },
        )
        .await?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        let assigned = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Assign { charm: dodge, race },
        )
        .await?;
        assert_eq!(
            assigned.outcome,
            CharmProgressionOutcome::Assign(CharmAssignDisposition::Assigned)
        );
        assert_eq!(assigned.charms.charm_points_available, 60);

        let before = purse(&harness).await?;
        assert_eq!((before.1, before.2, before.3), (40, 0, 0));

        fill_backpack(&harness).await?;
        let no_change_room = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Remove { charm: dodge },
        )
        .await?;
        assert_eq!(
            no_change_room.outcome,
            CharmProgressionOutcome::Remove(CharmRemoveDisposition::ChangeDoesNotFit)
        );
        assert_eq!(no_change_room.fee_gold, 0);
        assert_eq!(no_change_room.charms, assigned.charms);
        assert_eq!(purse(&harness).await?, before);
        remove_backpack_fillers(&harness).await?;

        // TibiaWiki, Charm Expansion and Charms: level times 100 gold, with
        // 25% off. At level 50 the carried 40 platinum need exactly 250 gold
        // change. There is no bank debit on this removal.
        let removed = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Remove { charm: dodge },
        )
        .await?;
        assert_eq!(
            removed.outcome,
            CharmProgressionOutcome::Remove(CharmRemoveDisposition::Removed)
        );
        assert_eq!(removed.fee_gold, 3_750);
        assert_eq!(removed.charms.charm_points_available, 60);
        assert!(
            removed
                .charms
                .charms
                .iter()
                .all(|charm| charm.assigned_race.is_none())
        );
        assert_eq!(purse(&harness).await?, (before.0, 2, 50, 3_750));

        let assigned_again = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Assign { charm: dodge, race },
        )
        .await?;
        assert_eq!(
            assigned_again.outcome,
            CharmProgressionOutcome::Assign(CharmAssignDisposition::Assigned)
        );
        let request = wire::encode_charm_progression_request(&CharmProgressionAction::ResetAll)
            .map_err(debug)?;
        let (status, reset_bytes) = exchange_payload(&owner, &mut admitted, &request).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let reset = wire::decode_charm_progression_reply(&reset_bytes).map_err(debug)?;
        assert_eq!(
            reset.outcome,
            CharmProgressionOutcome::ResetAll(CharmRemoveDisposition::Removed)
        );
        // Tibia news #8140: level 50 is below the 100-level reset surcharge.
        // The expansion reduces 100,000 to 75,000 and the prior change pays 250.
        assert_eq!(reset.fee_gold, 75_000);
        assert_eq!(reset.charms, clean.charms);
        assert_eq!(purse(&harness).await?, (before.0 - 74_750, 0, 0, 78_750));
        let request = wire::encode_charm_progression_request(&CharmProgressionAction::Unlock {
            charm: dodge,
            expected_stage: 0,
        })
        .map_err(debug)?;
        let (status, unlock_bytes) = exchange_payload(&owner, &mut admitted, &request).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let unlocked = wire::decode_charm_progression_reply(&unlock_bytes).map_err(debug)?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        assert_eq!(unlocked.charms.charm_points_available, 60);
        assert!(
            unlocked
                .charms
                .charms
                .iter()
                .all(|entry| entry.assigned_race.is_none())
        );

        let request = wire::encode_charm_progression_request(&CharmProgressionAction::Query)
            .map_err(debug)?;
        let (status, query_bytes) = exchange_payload(&owner, &mut admitted, &request).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let query = wire::decode_charm_progression_reply(&query_bytes).map_err(debug)?;
        assert_eq!(query.outcome, CharmProgressionOutcome::Query);
        assert_eq!(query.charms, unlocked.charms);
        if let Some(dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::write(dir.join("p01-expanded-paid-reset.bin"), reset_bytes)?;
            std::fs::write(dir.join("p01-expanded-next-unlock.bin"), unlock_bytes)?;
            std::fs::write(dir.join("p01-expanded-reconnect-query.bin"), query_bytes)?;
        }
        Ok(())
    })
}
