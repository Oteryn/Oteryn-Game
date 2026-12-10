#[path = "client_e2e/w15a.rs"]
mod client_e2e_log;
#[path = "client_e2e/w15b.rs"]
mod client_e2e_chest;

use super::fixture::{Harness, debug, join_two};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session, set_receipt_replay_generation};
use crate::content::{PlacementKey, ReferenceDefinitionKind};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand};
use crate::interaction_chest_use::{entry_chest, with_entry_chest};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[test]
fn mint_participant_failure_rolls_back_every_reward_write() -> TestResult {
    settle(
        "mint_participant_failure_rolls_back_every_reward_write",
        Case::Fault("game_reward_claim_mint_receipts"),
    )
}

#[test]
fn quest_participant_failure_rolls_back_reward_and_claim() -> TestResult {
    settle(
        "quest_participant_failure_rolls_back_reward_and_claim",
        Case::Fault("game_character_quest_obligations"),
    )
}

#[test]
fn simultaneous_choices_under_one_claim_mint_once() -> TestResult {
    settle(
        "simultaneous_choices_under_one_claim_mint_once",
        Case::Choices,
    )
}

#[test]
fn predecessor_generation_cannot_claim_an_unopened_chest() -> TestResult {
    settle(
        "predecessor_generation_cannot_claim_an_unopened_chest",
        Case::OldGeneration,
    )
}

#[test]
fn lost_chest_reply_recovers_same_mint_and_one_quest_credit() -> TestResult {
    settle(
        "lost_chest_reply_recovers_same_mint_and_one_quest_credit",
        Case::LostReply,
    )
}

enum Case {
    LostReply,
    Fault(&'static str),
    Choices,
    OldGeneration,
    ClientChest,
    ClientLog,
}

const SECOND_CHEST: &str = "oteryn:placement/w15b-second-chest";

fn target(placement: &str) -> WorldObjectTarget {
    WorldObjectTarget {
        placement: placement.as_bytes().to_vec(),
        expected_revision: 0,
    }
}

fn settle(name: &'static str, case: Case) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "w15b_settle", false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let mut content = with_entry_chest(deps.room.door()).map_err(debug)?;
        if matches!(case, Case::Choices) {
            let mut second = content.placements.first().ok_or("first chest")?.clone();
            second.key = PlacementKey::new(SECOND_CHEST).map_err(debug)?;
            second.address.cell.x += 1;
            content.placements.push(second);
        }
        for definition in &mut content.definitions {
            if let ReferenceDefinitionKind::RewardClaim(claim) = &mut definition.kind {
                for placement in &mut claim.placements {
                    placement.quest_transition =
                        Some(super::quest_runtime_fixture::TRANSITION.into());
                }
                if matches!(case, Case::Choices) {
                    let mut second = claim.placements.first().ok_or("first reward")?.clone();
                    second.placement = PlacementKey::new(SECOND_CHEST).map_err(debug)?;
                    second.items.first_mut().ok_or("second chest reward")?.count = 1;
                    claim.placements.push(second);
                }
            }
        }
        let (generation, pin) = if matches!(case, Case::ClientChest) {
            client_e2e_chest::indexed_generation(deps.admitted.world_id)?
        } else {
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        };
        if matches!(case, Case::ClientChest) {
            // Keep the entry chest's geometry and pin the index used to publish its items.
            let content_pin = crate::foundation::ChannelContentPin::from_activation(
                deps.admitted.world_id,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                deps.room.frame_binding().digest(),
                deps.room.map_revision_digest(),
                (0, 0, 0),
            );
            deps = Dependencies::with_content(content_pin, deps.room.clone(), deps.spells.clone())?;
        }
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        owner.chest = &content;
        owner.quest_catalogue = Some(super::quest_runtime_fixture::catalogue()?);
        let mut admitted = deps.admitted;
        let log_index = if matches!(case, Case::ClientLog) {
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(), &[16],
                ).ok_or("journal capabilities")?;
            Some(client_e2e_log::configure(&mut owner)?)
        } else {
            if matches!(case, Case::ClientChest) {
                admitted.continuity.selected_capabilities =
                    crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                        owner.offered_capabilities(), &[4, 6],
                    ).ok_or("chest capabilities")?;
            }
            None
        };
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        let session = admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("current quest fence")?
            .item_fence();
        super::w15b_entry_chest_fixtures::grant_entry_backpack(
            &h, &authority, admitted, &fence, &request, &content,
        )
        .await?;
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);

        let use_chest = |command_id, placement| {
            owner.use_world_object(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                target(placement),
            )
        };
        match case {
            Case::ClientChest => client_e2e_chest::exercise(&h, &owner, admitted).await?,
            Case::ClientLog => {
                assert_eq!(
                    use_chest(1, entry_chest::PLACEMENT).await.disposition,
                    UseDisposition::Committed
                );
                client_e2e_log::exercise(&h, &owner, admitted, log_index.ok_or("journal index")?)
                    .await?;
            }
            Case::Fault(table) => {
                // A sequence increment survives the abort and proves the handler reached the
                // injected failure instead of refusing early for a fixture setup problem.
                sqlx::raw_sql("CREATE SEQUENCE w15b_fault_hits;
                    CREATE FUNCTION w15b_fail_write() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
                    BEGIN
                        PERFORM nextval('public.w15b_fault_hits'::regclass);
                        RAISE EXCEPTION 'w15b injected participant failure' USING ERRCODE='23514';
                    END $$;").execute(&h.pool).await?;
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "CREATE TRIGGER w15b_fail_write BEFORE INSERT ON {table}
                        FOR EACH ROW EXECUTE FUNCTION w15b_fail_write()"
                )))
                .execute(&h.pool)
                .await?;
                assert_eq!(
                    use_chest(1, entry_chest::PLACEMENT).await.disposition,
                    UseDisposition::Rejected
                );
                assert!(
                    sqlx::query_scalar::<_, bool>("SELECT is_called FROM w15b_fault_hits")
                        .fetch_one(&h.pool)
                        .await?
                );
                assert_eq!(writes(&h).await?, (0, 0, 0, 0, 0));
            }
            Case::Choices => {
                let (first, second) = join_two(
                    use_chest(1, entry_chest::PLACEMENT),
                    use_chest(2, SECOND_CHEST),
                )
                .await;
                let expected_count = match (first.disposition, second.disposition) {
                    (UseDisposition::Committed, UseDisposition::NothingToUse) => {
                        entry_chest::REWARD_COUNT
                    }
                    (UseDisposition::NothingToUse, UseDisposition::Committed) => 1,
                    outcomes => {
                        return Err(
                            format!("expected one shared claim winner, got {outcomes:?}").into(),
                        );
                    }
                };
                assert_eq!(writes(&h).await?, (1, 1, 1, 1, 1));
                let bag = h
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .ok_or("reward backpack")?;
                assert_eq!(bag.entries.len(), 1);
                assert_eq!(bag.entries[0].item.quantity, expected_count);
            }
            Case::LostReply => {
                let pause = crate::gameplay_transport::quest_admission::test_pause::install();
                {
                    let claim = use_chest(1, entry_chest::PLACEMENT);
                    tokio::pin!(claim);
                    tokio::select! {
                        () = pause.reached.notified() => Ok(()),
                        outcome = &mut claim => Err(format!("chest reply preceded the pause: {outcome:?}")),
                    }?;
                    assert_eq!(writes(&h).await?, (1, 1, 1, 0, 1));
                    let obligation: String =
                        sqlx::query_scalar("SELECT state FROM game_character_quest_obligations")
                            .fetch_one(&h.pool)
                            .await?;
                    assert_eq!(obligation, "PENDING");
                }
                let original = mint_identity(&h).await?;
                // Model the accepted replacement generation, then rebuild the session's
                // projection from PostgreSQL before retrying the original CommandRef.
                let replacement = fence.connection_generation.get() + 1;
                set_receipt_replay_generation(&h.pool, fence, replacement).await?;
                let mut resumed = deps.owner(&h, &authority);
                resumed.active_generation = owner.active_generation;
                resumed.chest = &content;
                resumed.quest_catalogue = owner.quest_catalogue.clone();
                let resumed_fence = resumed
                    .current_quest_fence(session)
                    .await
                    .map_err(debug)?
                    .ok_or("replacement quest fence")?
                    .item_fence();
                assert_eq!(resumed_fence.connection_generation.get(), replacement);
                admitted.continuity.connection_generation = replacement;
                admitted.item_fence = Some(resumed_fence);
                resumed.admit_progression_session(&mut admitted).await;
                resumed.admit_quest_session(&admitted).await;
                let replay = resumed
                    .use_world_object(
                        deps.actor,
                        UseCommand {
                            game_session_id: session,
                            command_id: 1,
                            item_fence: Some(resumed_fence),
                        },
                        target(entry_chest::PLACEMENT),
                    )
                    .await;
                assert_eq!(replay.disposition, UseDisposition::Committed);
                assert_eq!(mint_identity(&h).await?, original);
                assert_eq!(writes(&h).await?, (1, 1, 1, 1, 1));
                let consumed: bool = sqlx::query_scalar(
                    "SELECT state = 'CONSUMED' FROM game_character_quest_obligations",
                )
                .fetch_one(&h.pool)
                .await?;
                assert!(consumed);
            }
            Case::OldGeneration => {
                set_receipt_replay_generation(
                    &h.pool,
                    fence,
                    fence.connection_generation.get() + 1,
                )
                .await?;
                assert_eq!(
                    use_chest(1, entry_chest::PLACEMENT).await.disposition,
                    UseDisposition::Rejected
                );
                assert_eq!(writes(&h).await?, (0, 0, 0, 0, 0));
                let reservations: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_reservations")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(reservations, 0);
                set_receipt_replay_generation(&h.pool, fence, fence.connection_generation.get())
                    .await?;
                assert_eq!(
                    use_chest(1, entry_chest::PLACEMENT).await.disposition,
                    UseDisposition::Committed
                );
                assert_eq!(writes(&h).await?, (1, 1, 1, 1, 1));
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn writes(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_reward_claims),
                (SELECT count(*) FROM game_reward_claim_mint_receipts),
                (SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1),
                (SELECT count(*) FROM game_character_quest_receipts),
                (SELECT count(*) FROM game_character_quest_obligations)",
    )
    .bind(entry_chest::REWARD_ITEM)
    .fetch_one(&h.pool)
    .await?)
}

async fn mint_identity(h: &Harness) -> TestResult<(String, String, String)> {
    Ok(sqlx::query_as(
        "SELECT transaction_id::text, event_id::text, item_instance_id::text
         FROM game_reward_claim_mint_receipts",
    )
    .fetch_one(&h.pool)
    .await?)
}
