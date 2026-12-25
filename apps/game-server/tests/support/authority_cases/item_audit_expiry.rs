//! Expired audit events of finished items are deleted, and nothing else is (migration 5272).
use crate::corpse_transfer_postgres_cases::{
    GENERATION, mint_corpse, put_loot, set_materialized_ago,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_audit_expiry::ItemAuditCursor;
use crate::durability::item_decay_retire::{CORPSE_DECAY_AFTER_MS, CorpseDecayFence};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelId, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId};
use crate::item_transfer_postgres_cases::{
    CHANNEL, CHARACTER, Harness, STONE, TestResult, WORLD, configured_admin, debug, id, runtime,
    uuid_text,
};

const EVENTS: &str = "game_item_audit_outbox";
/// Everything that a replay or a later mint reads.
const KEPT: [&str; 6] = [
    "game_item_instances",
    "game_item_mint_reservations",
    "game_item_mint_receipts",
    "game_item_decay_retire_reservations",
    "game_item_decay_retire_receipts",
    "game_item_ground_locations",
];

/// One pass in batches of `limit`: (events looked at, events deleted).
async fn pass(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    limit: u16,
) -> TestResult<(u64, u64)> {
    let mut last: Option<ItemAuditCursor> = None;
    let (mut looked_at, mut deleted) = (0, 0);
    for _ in 0..32 {
        let batch = harness
            .root
            .expire_item_audit(authority, last.clone(), limit)
            .await
            .map_err(debug)?;
        assert!(batch.looked_at <= u64::from(limit) && batch.deleted <= batch.looked_at);
        looked_at += batch.looked_at;
        deleted += batch.deleted;
        let Some(next) = batch.next else {
            return Ok((looked_at, deleted));
        };
        last = Some(next);
    }
    Err("the pass has no end".into())
}

async fn counts(harness: &Harness) -> TestResult<Vec<i64>> {
    let mut counts = Vec::new();
    for relation in KEPT {
        counts.push(harness.count(relation).await?);
    }
    Ok(counts)
}

async fn events_of(harness: &Harness, item: [u8; 16]) -> TestResult<i64> {
    harness
        .count(&format!(
            "{EVENTS} WHERE item_instance_id = '{}'",
            uuid_text(item)
        ))
        .await
}

#[test]
fn expired_events_of_finished_items_are_deleted_and_no_other_row() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "auditexpiry").await?;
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
        let fence = CorpseDecayFence {
            runtime_scope: scope,
            scope_ownership_generation: ScopeOwnershipGeneration::new(GENERATION)
                .map_err(debug)?,
        };

        let stone = harness.mint(&authority, STONE, 1).await?;
        let corpse = mint_corpse(&harness, &authority, 1000, id(CHARACTER)).await?;
        // The event of this entry is from 1970, but the entry still lies in its corpse.
        let entry = put_loot(&harness, corpse, 1000, 1, 100).await?;
        assert_eq!(pass(&harness, &authority, 256).await?, (1, 0));

        set_materialized_ago(&harness, corpse, CORPSE_DECAY_AFTER_MS).await?;
        let permit = SpellLanePermit::of_fresh_scope(scope).await?;
        let report = harness
            .root
            .retire_decayed_corpse(&permit, &authority, &harness.node, fence, corpse)
            .await
            .map_err(debug)?;
        drop(permit);

        // Both items are finished now. Only the old event of the entry is past its 90 days.
        assert_eq!(pass(&harness, &authority, 256).await?, (1, 1));
        assert_eq!(events_of(&harness, entry).await?, 1);

        // An event that no mint or decay receipt names, of an item that is finished too.
        harness
            .tamper(&format!(
                "INSERT INTO {EVENTS} (event_id, transaction_id, transaction_ordinal, \
                    transaction_count, event_type_id, schema_revision, retention_profile_id, \
                    item_instance_id, occurred_at, expires_at, envelope, envelope_sha256, \
                    publication_state) \
                 SELECT '{}', '{}', transaction_ordinal, transaction_count, event_type_id, \
                    schema_revision, retention_profile_id, item_instance_id, occurred_at, \
                    expires_at, envelope, envelope_sha256, publication_state \
                   FROM {EVENTS} WHERE event_id = '{}'",
                uuid_text(id(200)),
                uuid_text(id(201)),
                uuid_text(report.corpse.event_id),
            ))
            .await?;
        // 91 days later.
        harness
            .tamper(&format!(
                "UPDATE {EVENTS} SET occurred_at = occurred_at - 7862400000, \
                                     expires_at = expires_at - 7862400000"
            ))
            .await?;
        // Expired: the mint of the stone, of the corpse, two decays and the foreign event.
        assert_eq!(harness.count(EVENTS).await?, 5);
        let waiting = harness
            .root
            .item_audit_waiting(&authority, None)
            .await
            .map_err(debug)?;
        assert_eq!(waiting.events, 5);
        assert!(waiting.oldest_ms >= 86_400_000);

        let hold: String = sqlx::query_scalar(
            "SELECT game_item_place_audit_legal_hold(encode($1,'hex')::uuid, 'case 7', 'counsel')::text",
        )
        .bind(report.corpse.event_id.as_slice())
        .fetch_one(&harness.pool)
        .await?;

        let before = counts(&harness).await?;
        // One at a time, so every cursor is used: the corpse's mint and the entry's decay go.
        assert_eq!(pass(&harness, &authority, 1).await?, (5, 2));
        assert_eq!(events_of(&harness, stone).await?, 1, "a live item");
        assert_eq!(events_of(&harness, entry).await?, 0);
        assert_eq!(events_of(&harness, corpse).await?, 2, "held, and of another cause");
        assert_eq!(counts(&harness).await?, before);

        // Nobody deletes the event of a live item or a held one, whatever the role.
        for event in [
            format!("item_instance_id = '{}'", uuid_text(stone)),
            format!("event_id = '{}'", uuid_text(report.corpse.event_id)),
        ] {
            let refused = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {EVENTS} WHERE {event}"
            )))
            .execute(&harness.pool)
            .await;
            let code = refused
                .err()
                .and_then(|error| error.as_database_error()?.code().map(|code| code.into_owned()));
            assert_eq!(code.as_deref(), Some("23514"));
        }
        let rights: (bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege('oteryn_game_runtime', 'game_item_audit_outbox', 'DELETE'), \
                    has_function_privilege('oteryn_game_runtime', \
                        'game_item_place_audit_legal_hold(uuid,text,text)', 'EXECUTE'), \
                    has_function_privilege('oteryn_game_runtime', \
                        'game_item_expire_audit(bigint,uuid,integer)', 'EXECUTE')",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(rights, (false, false, true));

        // The receipts still answer: nothing is retired twice.
        let permit = SpellLanePermit::of_fresh_scope(scope).await?;
        let again = harness
            .root
            .retire_decayed_corpse(&permit, &authority, &harness.node, fence, corpse)
            .await
            .map_err(debug)?;
        drop(permit);
        assert!(again.entries.is_empty());
        assert_eq!(again.corpse, report.corpse);
        assert_eq!(counts(&harness).await?, before);

        sqlx::query("SELECT game_item_release_audit_legal_hold($1::text::uuid, 'counsel')")
            .bind(&hold)
            .execute(&harness.pool)
            .await?;
        assert_eq!(pass(&harness, &authority, 256).await?, (3, 1));
        assert_eq!(events_of(&harness, corpse).await?, 1);
        assert_eq!(counts(&harness).await?, before);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
