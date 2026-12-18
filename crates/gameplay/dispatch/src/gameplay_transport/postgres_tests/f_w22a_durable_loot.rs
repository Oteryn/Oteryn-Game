use super::TestResult;
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::bestiary_postgres_harness::{self as pg, Harness, debug, id};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, CorpseContainerPlacement, CorpseLootMintRequest,
    GroundPlacement, ItemMintCandidate, ItemMintCause, ItemMintError, ItemMintOutcome,
    ItemMintRequest, TypedDefinitionRef,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
};
use crate::durability::{DurabilityError, SqlxFailureClass};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration, WorldId};

#[test]
fn f_w22a_lost_mint_reply_replays_the_same_corpse_and_nested_item_ids() -> TestResult {
    postgres("w22a_replay", async |h, authority| {
        let (mut corpse, mut children) = freeze_tree(h, authority, false).await?;
        let expected_ids: Vec<_> = std::iter::once(&corpse)
            .chain(&children)
            .map(|item| *item.item_instance_id())
            .collect();
        {
            let permit = corpse.fresh_death_lane_permit().await;
            let committed = h
                .root
                .commit_kill_loot_mints(
                    &permit,
                    authority,
                    &h.node,
                    &mut corpse,
                    &mut children,
                    id(pg::CHARACTER),
                    None,
                    None,
                    None,
                    None,
                )
                .await?;
            assert_eq!(committed.len(), expected_ids.len());
            assert!(
                committed
                    .iter()
                    .all(|item| matches!(item, ItemMintOutcome::Committed(_)))
            );
        }
        let seal = h.recovery.seal_current().map_err(debug)?;
        let reopened = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (mut corpse, mut children) = freeze_tree(h, &reopened, false).await?;
        let permit = corpse.fresh_death_lane_permit().await;
        let replay = h
            .root
            .commit_kill_loot_mints(
                &permit,
                &reopened,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await?;
        let mut replay_ids = Vec::new();
        for outcome in replay {
            let ItemMintOutcome::AlreadyCommitted(item) = outcome else {
                return Err(format!("expected an original mint receipt, got {outcome:?}").into());
            };
            replay_ids.push(item.item_instance_id);
        }
        assert_eq!(replay_ids, expected_ids);
        assert_eq!(h.count("game_item_mint_receipts").await?, 4);
        assert_eq!(h.count("game_item_corpse_container_entries").await?, 1);
        assert_eq!(h.count("game_item_nested_entries").await?, 2);
        Ok(())
    })
}

#[test]
fn f_w22a_external_parent_refuses_the_whole_kill_loot_tree() -> TestResult {
    postgres("w22a_bad_parent", async |h, authority| {
        let (mut corpse, mut children) = freeze_tree(h, authority, true).await?;
        let permit = corpse.fresh_death_lane_permit().await;
        let result = h
            .root
            .commit_kill_loot_mints(
                &permit,
                authority,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await;
        assert!(
            matches!(result, Err(ItemMintError::InvalidInput)),
            "{result:?}"
        );
        assert_empty(h).await
    })
}

#[test]
fn f_w22a_unavailable_nested_placement_rolls_back_the_corpse_and_all_siblings() -> TestResult {
    postgres("w22a_unavailable", async |h, authority| {
        let (mut corpse, mut children) = freeze_tree(h, authority, false).await?;
        sqlx::query("CREATE FUNCTION w22a_nested_unavailable() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE lock_not_available; END $$")
                .execute(&h.pool).await?;
        sqlx::query("CREATE TRIGGER w22a_nested_unavailable BEFORE INSERT ON game_item_fluid_states FOR EACH ROW EXECUTE FUNCTION w22a_nested_unavailable()")
                .execute(&h.pool).await?;
        let permit = corpse.fresh_death_lane_permit().await;
        let result = h
            .root
            .commit_kill_loot_mints(
                &permit,
                authority,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await;
        assert!(
            matches!(
                result,
                Err(ItemMintError::Unavailable(DurabilityError::Database(
                    SqlxFailureClass::RetryableStatement
                )))
            ),
            "{result:?}"
        );
        assert_empty(h).await?;
        sqlx::query("DROP TRIGGER w22a_nested_unavailable ON game_item_fluid_states")
            .execute(&h.pool)
            .await?;
        let retry = h
            .root
            .commit_kill_loot_mints(
                &permit,
                authority,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await?;
        assert_eq!(retry.len(), 4);
        assert!(
            retry
                .iter()
                .all(|item| matches!(item, ItemMintOutcome::Committed(_)))
        );
        assert_eq!(h.count("game_item_mint_receipts").await?, 4);
        assert_eq!(h.count("game_item_corpse_container_entries").await?, 1);
        assert_eq!(h.count("game_item_nested_entries").await?, 2);
        Ok(())
    })
}

#[test]
fn f_w22a_handoff_fences_loot_frozen_by_the_previous_runtime_generation() -> TestResult {
    postgres("w22a_stale_owner", async |h, authority| {
        let (mut corpse, mut children) = freeze_tree(h, authority, false).await?;
        let scope = pg::scope()?;
        let predecessor = h
            .root
            .read_runtime_scope_predecessor(scope)
            .await
            .map_err(debug)?
            .ok_or("first runtime assignment")?;
        assert_eq!(predecessor.ownership_generation, 1);
        let outcome = h
            .writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([149; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Replace {
                    scope,
                    predecessor,
                    target: h.node.fact(),
                },
            })
            .await
            .map_err(debug)?;
        let AssignmentOutcome::Committed(replacement) = outcome else {
            return Err(format!("runtime handoff refused: {outcome:?}").into());
        };
        assert_eq!(replacement.assignment.ownership_generation, 2);
        let permit = corpse.fresh_death_lane_permit().await;
        let result = h
            .root
            .commit_kill_loot_mints(
                &permit,
                authority,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await;
        assert!(
            matches!(result, Err(ItemMintError::AuthorityRejected)),
            "{result:?}"
        );
        assert_eq!(corpse.work_units_used(), 0);
        assert!(children.iter().all(|item| item.work_units_used() == 0));
        let work_units: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(work_units_used), 0) FROM game_item_mint_reservations",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(work_units, 0);
        // The fenced batch creates no item and no audit work either.
        assert_eq!(h.count("game_item_instances").await?, 0);
        assert_eq!(h.count("game_item_audit_outbox").await?, 0);
        assert_empty(h).await
    })
}

#[test]
fn f_w22a_atomic_loot_receipts_replay_at_the_work_limit() -> TestResult {
    postgres("w22a_work_limit", async |h, authority| {
        use crate::durability::item_mint_audit::RL08_RETRY_WORK_UNITS_MAX;
        let (mut corpse, mut children) = freeze_tree(h, authority, false).await?;
        let permit = corpse.fresh_death_lane_permit().await;
        sqlx::raw_sql(
            "CREATE FUNCTION w22a_fail_final_child() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN RAISE lock_not_available; END $$;
             CREATE TRIGGER w22a_fail_final_child BEFORE INSERT ON game_item_fluid_states
             FOR EACH ROW EXECUTE FUNCTION w22a_fail_final_child();",
        )
        .execute(&h.pool)
        .await?;
        let limit = RL08_RETRY_WORK_UNITS_MAX;
        for used in 1..limit {
            let result = h
                .root
                .commit_kill_loot_mints(
                    &permit,
                    authority,
                    &h.node,
                    &mut corpse,
                    &mut children,
                    id(pg::CHARACTER),
                    None,
                    None,
                    None,
                    None,
                )
                .await;
            assert!(
                matches!(
                    result,
                    Err(ItemMintError::Unavailable(DurabilityError::Database(
                        SqlxFailureClass::RetryableStatement
                    )))
                ),
                "{result:?}"
            );
            assert_eq!(corpse.work_units_used(), used);
            assert!(children.iter().all(|item| item.work_units_used() == used));
            assert_empty(h).await?;
            h.root.maintain_ready_once().await.map_err(debug)?;
        }
        sqlx::query("DROP TRIGGER w22a_fail_final_child ON game_item_fluid_states")
            .execute(&h.pool)
            .await?;
        let committed = h
            .root
            .commit_kill_loot_mints(
                &permit,
                authority,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await?;
        assert_eq!(committed.len(), children.len() + 1);
        assert_eq!(corpse.work_units_used(), limit);
        assert!(children.iter().all(|item| item.work_units_used() == limit));
        let replay = h
            .root
            .commit_kill_loot_mints(
                &permit,
                authority,
                &h.node,
                &mut corpse,
                &mut children,
                id(pg::CHARACTER),
                None,
                None,
                None,
                None,
            )
            .await?;
        let expected: Vec<_> = committed
            .into_iter()
            .map(|item| match item {
                ItemMintOutcome::Committed(receipt)
                | ItemMintOutcome::AlreadyCommitted(receipt) => {
                    ItemMintOutcome::AlreadyCommitted(receipt)
                }
            })
            .collect();
        assert_eq!(replay, expected);
        assert_eq!(
            h.count("game_item_mint_receipts").await?,
            i64::try_from(expected.len())?
        );
        assert_eq!(corpse.work_units_used(), limit);
        assert!(children.iter().all(|item| item.work_units_used() == limit));
        eprintln!("POSTGRES_CASE_COMPLETED f_w22a_atomic_loot_receipts_replay_at_the_work_limit");
        Ok(())
    })
}

fn postgres<F>(name: &'static str, exercise: F) -> TestResult
where
    F: AsyncFnOnce(&Harness, &ReconciledCharacterAuthority<'_, '_>) -> TestResult + Send + 'static,
{
    let Some(admin) = pg::configured_admin() else {
        return Ok(());
    };
    scenario_thread::run(name, move || {
        pg::runtime()?.block_on(async {
            let h = Harness::create(admin, name, true).await?;
            let result = async {
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                exercise(&h, &authority).await
            }
            .await;
            h.cleanup().await?;
            result?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn assert_empty(h: &Harness) -> TestResult {
    assert_eq!(h.count("game_item_mint_receipts").await?, 0);
    assert_eq!(h.count("game_item_corpse_container_entries").await?, 0);
    assert_eq!(h.count("game_item_nested_entries").await?, 0);
    assert_eq!(h.count("game_item_fluid_states").await?, 0);
    Ok(())
}

async fn freeze_tree(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    external_parent: bool,
) -> TestResult<(ItemMintCandidate, Vec<ItemMintCandidate>)> {
    let world = WorldId::decode(&id(pg::WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(pg::CHANNEL)).map_err(debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let definition = |family: &str, key: &str| TypedDefinitionRef {
        family: family.into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    };
    let cause = |purpose: &str, ordinal| {
        ItemMintCause::for_test(
            world,
            channel,
            generation,
            2,
            1,
            definition("LootTable", "fixture:w22a"),
            purpose.into(),
            ordinal,
        )
    };
    let block_revision = format!("sha256:{}", "01".repeat(32));
    let corpse = h
        .root
        .freeze_item_mint(
            authority,
            &h.node,
            ItemMintRequest {
                cause: cause(CORPSE_MATERIALIZATION_PURPOSE_KEY, 0),
                item: definition("Item", "oteryn:item.tibia.i8139"),
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position: vec![0, 0, 0, 1, 0, 0, 0, 2, 0, 3],
                    corpse_ref: id(3).to_vec(),
                    map_revision: format!("sha256:{}", "07".repeat(32)),
                    content_revision: block_revision.clone(),
                    native_room_placement_context: vec![3; 32],
                },
                content_revision: block_revision,
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await?;
    let mut parent = *corpse.item_instance_id();
    let mut children = Vec::new();
    for (ordinal, placement, key, quantity, fluid) in [
        (1, 1, "oteryn:item.tibia.i2853", 1, None),
        (2, 1, "oteryn:item.tibia.i3031", 60, None),
        (3, 2, "oteryn:item.tibia.i2874", 1, Some(1)),
    ] {
        let child = h
            .root
            .freeze_kill_loot_entry(
                authority,
                &h.node,
                CorpseLootMintRequest {
                    cause: cause("fixture:w22a.nested", ordinal),
                    item: definition("Item", key),
                    quantity,
                    placement: CorpseContainerPlacement {
                        corpse_item_instance_id: if external_parent && ordinal == 3 {
                            id(77)
                        } else {
                            parent
                        },
                        placement_ordinal: placement,
                        fluid_subtype: fluid,
                    },
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await?;
        if ordinal == 1 {
            parent = *child.item_instance_id();
        }
        children.push(child);
    }
    Ok((corpse, children))
}
