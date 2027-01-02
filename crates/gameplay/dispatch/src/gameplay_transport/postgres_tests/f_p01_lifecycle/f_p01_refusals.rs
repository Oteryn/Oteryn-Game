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
fn p01_refused_charm_commands_preserve_points_gold_and_assignments() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "charm refusal scenario panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED p01_refused_charm_commands_preserve_points_gold_and_assignments"
    );
    Ok(())
}

async fn custody(harness: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT balance FROM game_account_bank_balances),
                (SELECT COALESCE(sum(i.quantity), 0)::bigint
                   FROM game_item_container_entries e
                   JOIN game_item_instances i USING (item_instance_id, world_id)
                  WHERE i.definition_production_key = 'oteryn:item.tibia.i3031'
                    AND i.lifecycle = 1),
                (SELECT count(*) FROM game_character_charm_receipts),
                (SELECT count(*) FROM game_item_fee_burns)",
    )
    .fetch_one(&harness.pool)
    .await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "p01_refusals", true, false).await?;
        prepare_current_session(&harness).await?;
        let races = crate::gameplay_transport::charm_progression::canonical_races()
            .ok_or("canonical Bestiary")?;
        let completed: Vec<_> = races
            .iter()
            .filter(|race| race.final_kill_threshold() == 5000)
            .take(8)
            .collect();
        assert_eq!(completed.len(), 8);
        seed(&harness, &completed).await?;
        // Preserve the seed deposit and its ledger chain with a balance of one gold.
        let mut funds = harness.pool.begin().await?;
        sqlx::raw_sql(
            "SET LOCAL session_replication_role=replica;
             UPDATE game_account_bank_operations SET amount = 1;
             UPDATE game_account_bank_entries SET amount = 1, balance_after = 1;
             UPDATE game_account_bank_balances SET balance = 1;",
        )
        .execute(&mut *funds)
        .await?;
        funds.commit().await?;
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

        use CharmAssignDisposition::{
            AlreadyAssigned, Assigned, AssignmentSlotsFull, CharmLocked, RaceCharmLimit,
            RaceStageTooLow,
        };
        use CharmProgressionAction::{Assign, Query, Unlock};
        use CharmProgressionOutcome::{Assign as AssignResult, Unlock as UnlockResult};
        use CharmUnlockDisposition::{NotEnoughCharmPoints, StageMismatch, Unlocked};

        let initial = reply(&owner, &mut admitted, Query).await?;
        assert_eq!(initial.charms.charm_points_available, 800);
        assert_eq!(initial.charms.minor_charm_echoes_available, 0);
        let minor = initial
            .charms
            .charms
            .iter()
            .find(|entry| entry.kind == oteryn_protocol_oteryn::charm::CharmKind::Minor)
            .ok_or("locked minor charm")?
            .charm;
        let charms: Vec<_> = initial
            .charms
            .charms
            .iter()
            .filter(|entry| entry.next_stage_cost == 240)
            .map(|entry| entry.charm)
            .collect();
        let &[first, second, third] = charms.as_slice() else {
            return Err("three 240-point major charms required".into());
        };
        let fourth = initial
            .charms
            .charms
            .iter()
            .find(|entry| entry.next_stage_cost == 320)
            .ok_or("320-point major charm")?
            .charm;
        let mut keys: Vec<_> = races.iter().map(BestiaryRace::key).collect();
        keys.sort_unstable();
        let race_index = |key| -> TestResult<NonZeroU32> {
            let offset = keys.binary_search(&key).map_err(debug)?;
            NonZeroU32::new(u32::try_from(offset + 1)?).ok_or_else(|| "zero race index".into())
        };
        let first_race = race_index(completed[0].key())?;
        let second_race = race_index(completed[1].key())?;
        let third_race = race_index(completed[2].key())?;
        let incomplete = race_index(
            races
                .iter()
                .find(|race| race.final_kill_threshold() != 5000)
                .ok_or("incomplete race")?
                .key(),
        )?;

        let unknown_charm = NonZeroU32::new(oteryn_protocol_oteryn::charm::MAX_CHARM)
            .ok_or("maximum charm index")?;
        let unknown_race = NonZeroU32::new(oteryn_protocol_oteryn::bestiary::MAX_BESTIARY_RACE)
            .ok_or("maximum race index")?;
        assert!(
            initial
                .charms
                .charms
                .iter()
                .all(|entry| entry.charm != unknown_charm)
        );
        assert!(keys.len() < usize::try_from(unknown_race.get())?);
        let before = custody(&harness).await?;
        assert_eq!(before, (1, 5, 0, 0));
        let locked = reply(
            &owner,
            &mut admitted,
            Assign {
                charm: first,
                race: first_race,
            },
        )
        .await?;
        assert_eq!(locked.outcome, AssignResult(CharmLocked));
        assert_eq!(locked.charms, initial.charms);
        assert_eq!(locked.fee_gold, 0);
        assert_eq!(custody(&harness).await?, before);

        for (intent, expected) in [
            (
                Unlock {
                    charm: minor,
                    expected_stage: 0,
                },
                UnlockResult(CharmUnlockDisposition::NotEnoughMinorCharmEchoes),
            ),
            (
                Unlock {
                    charm: unknown_charm,
                    expected_stage: 0,
                },
                UnlockResult(CharmUnlockDisposition::UnknownCharm),
            ),
            (
                Assign {
                    charm: unknown_charm,
                    race: first_race,
                },
                AssignResult(CharmAssignDisposition::UnknownCharm),
            ),
            (
                Assign {
                    charm: first,
                    race: unknown_race,
                },
                AssignResult(CharmAssignDisposition::UnknownRace),
            ),
            (
                CharmProgressionAction::Remove {
                    charm: unknown_charm,
                },
                CharmProgressionOutcome::Remove(CharmRemoveDisposition::UnknownCharm),
            ),
            (
                CharmProgressionAction::Remove { charm: first },
                CharmProgressionOutcome::Remove(CharmRemoveDisposition::NotAssigned),
            ),
        ] {
            let refused = reply(&owner, &mut admitted, intent).await?;
            assert_eq!(refused.outcome, expected);
            assert_eq!(refused.fee_gold, 0);
            assert_eq!(refused.charms, initial.charms);
            assert_eq!(custody(&harness).await?, before);
        }

        // Exercise the one-time waiver before the paid reset scenario.
        let unlocked = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Unlock {
                charm: first,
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
        assert_eq!(free.charms, initial.charms);
        for charm in [first, second, third] {
            let unlocked = reply(
                &owner,
                &mut admitted,
                Unlock {
                    charm,
                    expected_stage: 0,
                },
            )
            .await?;
            assert_eq!(unlocked.outcome, UnlockResult(Unlocked));
        }
        let before = custody(&harness).await?;
        let snapshot = reply(&owner, &mut admitted, Query).await?;
        assert_eq!(snapshot.charms.charm_points_available, 80);
        for (intent, expected) in [
            (
                Unlock {
                    charm: first,
                    expected_stage: 0,
                },
                UnlockResult(StageMismatch),
            ),
            (
                Unlock {
                    charm: fourth,
                    expected_stage: 0,
                },
                UnlockResult(NotEnoughCharmPoints),
            ),
            (
                Assign {
                    charm: first,
                    race: incomplete,
                },
                AssignResult(RaceStageTooLow),
            ),
        ] {
            let refused = reply(&owner, &mut admitted, intent).await?;
            assert_eq!(refused.outcome, expected);
            assert_eq!(refused.fee_gold, 0);
            assert_eq!(refused.charms, snapshot.charms);
            assert_eq!(custody(&harness).await?, before);
        }

        let assigned = reply(
            &owner,
            &mut admitted,
            Assign {
                charm: first,
                race: first_race,
            },
        )
        .await?;
        assert_eq!(assigned.outcome, AssignResult(Assigned));
        let before = custody(&harness).await?;
        for (charm, race, expected) in [
            (first, second_race, AlreadyAssigned),
            (second, first_race, RaceCharmLimit),
        ] {
            let refused = reply(&owner, &mut admitted, Assign { charm, race }).await?;
            assert_eq!(refused.outcome, AssignResult(expected));
            assert_eq!(refused.fee_gold, 0);
            assert_eq!(refused.charms, assigned.charms);
            assert_eq!(custody(&harness).await?, before);
        }
        let assigned = reply(
            &owner,
            &mut admitted,
            Assign {
                charm: second,
                race: second_race,
            },
        )
        .await?;
        assert_eq!(assigned.outcome, AssignResult(Assigned));
        let before = custody(&harness).await?;
        let full = reply(
            &owner,
            &mut admitted,
            Assign {
                charm: third,
                race: third_race,
            },
        )
        .await?;
        assert_eq!(full.outcome, AssignResult(AssignmentSlotsFull));
        assert_eq!(full.fee_gold, 0);
        assert_eq!(full.charms, assigned.charms);
        assert_eq!(custody(&harness).await?, before);

        let insufficient_gold = CharmRemoveDisposition::NotEnoughGold;
        for (intent, expected) in [
            (
                CharmProgressionAction::Remove { charm: first },
                CharmProgressionOutcome::Remove(insufficient_gold),
            ),
            (
                CharmProgressionAction::ResetAll,
                CharmProgressionOutcome::ResetAll(insufficient_gold),
            ),
        ] {
            let refused = reply(&owner, &mut admitted, intent).await?;
            assert_eq!(refused.outcome, expected);
            assert_eq!(refused.fee_gold, 0);
            assert_eq!(refused.charms, assigned.charms);
            assert_eq!(custody(&harness).await?, before);
        }

        // A correctly framed command carrying an unregistered action value.
        let (status, payload) = exchange_payload(&owner, &mut admitted, &[0x08, 0x06]).await?;
        assert_eq!(status, CommandStatus::Rejected);
        assert!(payload.is_empty());
        assert_eq!(custody(&harness).await?, before);
        let after = reply(&owner, &mut admitted, Query).await?;
        assert_eq!(after.charms, assigned.charms);
        assert_eq!(after.bestiary, initial.bestiary);
        Ok(())
    })
}
