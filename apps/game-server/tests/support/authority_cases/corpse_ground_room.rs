//! The Ground of a Channel has room for thousands of stored corpses, and the last place is still
//! given once (migration 5273).
use crate::corpse_transfer_postgres_cases::{GENERATION, set_materialized_ago, typed};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_decay_retire::{CORPSE_DECAY_AFTER_MS, CorpseDecayFence};
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintError,
    ItemMintOutcome, ItemMintRequest, limit_ground_corpses_for_test,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelId, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId};
use crate::item_transfer_postgres_cases::{
    CHANNEL, CHARACTER, Harness, TestResult, WORLD, configured_admin, debug, id, runtime, uuid_text,
};

/// One more than a Channel could store before.
const BODIES: u32 = 65;

/// The corpse of `actor`. One cell has room for 64 items, so they lie on four cells.
async fn die(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    actor: u32,
) -> TestResult<Result<[u8; 16], ItemMintError>> {
    let column = 9 + u8::try_from(actor % 4)?;
    let request = ItemMintRequest {
        cause: ItemMintCause::for_test(
            WorldId::decode(&id(WORLD)).map_err(debug)?,
            ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
            ScopeOwnershipGeneration::new(GENERATION).map_err(debug)?,
            actor,
            1,
            typed("LootTable", "fixture:loot.alpha", "loot-r1"),
            CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
            0,
        ),
        item: typed("ItemType", "fixture:corpse.rat", "corpse-r1"),
        quantity: 1,
        ground: GroundPlacement {
            spatial_position: vec![0, 0, 0, column, 0, 0, 0, 9, 0, 0],
            corpse_ref: id(3).to_vec(),
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            native_room_placement_context: id(6).to_vec(),
        },
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    };
    let (root, node) = (&harness.root, &harness.node);
    let mut candidate = root
        .freeze_item_mint(authority, node, request)
        .await
        .map_err(debug)?;
    let permit = candidate.fresh_death_lane_permit().await;
    match root
        .commit_corpse_mint(&permit, authority, node, &mut candidate, id(CHARACTER))
        .await
    {
        Ok(ItemMintOutcome::Committed(corpse)) => Ok(Ok(corpse.item_instance_id)),
        Ok(other) => Err(format!("unexpected corpse MINT outcome {other:?}").into()),
        Err(error) => Ok(Err(error)),
    }
}

#[test]
fn the_65th_body_is_stored_and_the_last_place_is_given_once() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "corpseroom").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let scope = RuntimeScopeRefV1::channel(
            WorldId::decode(&id(WORLD)).map_err(debug)?,
            ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        );

        // With the limit of the product.
        let mut bodies = Vec::new();
        for actor in 1..=BODIES {
            bodies.push(
                die(&harness, &authority, 1000 + actor)
                    .await?
                    .map_err(debug)?,
            );
        }
        let schedule = harness
            .root
            .read_scoped_corpse_decay_schedule(&authority, scope)
            .await
            .map_err(debug)?;
        assert!(schedule.complete);
        assert_eq!(schedule.counted, bodies.len());
        assert_eq!(schedule.corpses.len(), bodies.len());
        // The page asks once for each kind. The answer is the one that every retirement asks for.
        for corpse in &schedule.corpses {
            let deadline: Option<i64> = sqlx::query_scalar(
                "SELECT game_corpse_retirement_deadline(encode($1,'hex')::uuid)",
            )
            .bind(corpse.corpse_item_instance_id.as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert!(deadline.is_some());
            assert_eq!(corpse.decay_at_unix_ms, deadline);
        }

        // One more place, and nobody gets it twice.
        limit_ground_corpses_for_test(&harness.pool, BODIES + 1).await?;
        die(&harness, &authority, 2000).await?.map_err(debug)?;
        let refused = die(&harness, &authority, 2001).await?;
        assert!(
            matches!(refused, Err(ItemMintError::CapacityExceeded)),
            "{refused:?}"
        );

        // A body that is gone leaves its place, and the next count finds it.
        set_materialized_ago(&harness, bodies[0], CORPSE_DECAY_AFTER_MS).await?;
        let permit = SpellLanePermit::of_fresh_scope(scope).await?;
        let fence = CorpseDecayFence {
            runtime_scope: scope,
            scope_ownership_generation: ScopeOwnershipGeneration::new(GENERATION).map_err(debug)?,
        };
        harness
            .root
            .retire_decayed_corpse(&permit, &authority, &harness.node, fence, bodies[0])
            .await
            .map_err(debug)?;
        drop(permit);
        let next = die(&harness, &authority, 2002).await?.map_err(debug)?;
        assert_eq!(
            harness
                .count(&format!(
                    "game_item_ground_locations WHERE item_instance_id = '{}'",
                    uuid_text(next)
                ))
                .await?,
            1
        );
        let refused = die(&harness, &authority, 2003).await?;
        assert!(
            matches!(refused, Err(ItemMintError::CapacityExceeded)),
            "{refused:?}"
        );

        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
