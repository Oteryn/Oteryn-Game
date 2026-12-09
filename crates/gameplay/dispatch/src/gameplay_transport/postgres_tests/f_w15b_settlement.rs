use super::fixture::{Harness, debug, id, join_two};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session, set_receipt_replay_generation};
use crate::combat_pickup::resolve_item_definition_facts;
use crate::content::{CanonicalReferencePlayableContent, PlacementKey, ReferenceDefinitionKind};
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{ItemDefinitionFacts, ItemWeightLookup, ItemWeightRefused};
use crate::durability::starter_grant::{StarterGrantOutcome, StarterTemplate};
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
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
        let deps = Dependencies::new()?;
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
        let (generation, _) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        owner.chest = &content;
        owner.quest_catalogue = Some(super::quest_runtime_fixture::catalogue()?);
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        let session = admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("current quest fence")?
            .item_fence();
        let facts = EntryContent(&content);
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        assert!(
            h.root
                .record_content_activation(
                    &crate::durability::content_activation::ContentActivationRequest {
                        world_id: admitted.world_id,
                        channel_id: admitted.channel_id,
                        activation_sequence: 1,
                        previous_sequence: None,
                        server_artifact_digest: facts.generation_digest(),
                        client_artifact_digest: [7; 32],
                        frame_binding_digest: [6; 32],
                    }
                )
                .await
                .map_err(debug)?
        );
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                facts.generation_digest(),
                request.operation(),
            )
            .await
            .map_err(debug)?;
        let template = StarterTemplate {
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: entry_chest::BACKPACK_ITEM.into(),
                revision_ref: entry_chest::DEFINITION_REVISION.into(),
            },
            ..StarterTemplate::main()
        };
        assert!(matches!(
            h.root
                .grant_starter_items(&authority, &h.node, &fence, &facts, &template)
                .await
                .map_err(debug)?,
            StarterGrantOutcome::Minted(_)
        ));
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
                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        tokio::select! {
                            () = pause.reached.notified() => Ok(()),
                            outcome = &mut claim => Err(format!("chest reply preceded the pause: {outcome:?}")),
                        }
                    }).await??;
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

struct EntryContent<'a>(&'a CanonicalReferencePlayableContent);

impl ItemWeightLookup for EntryContent<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        [8; 32]
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        self.loop_facts(definition)
            .and_then(|facts| facts.weight)
            .ok_or(ItemWeightRefused::Unknown)
    }
}

impl ItemLoopContent for EntryContent<'_> {
    fn loop_content_digest(&self) -> [u8; 32] {
        self.generation_digest()
    }

    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        resolve_item_definition_facts(self.0, definition).ok()
    }
}
