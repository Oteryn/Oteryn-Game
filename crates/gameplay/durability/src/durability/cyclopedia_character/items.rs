//! Self custody in one fenced, read-only snapshot, including closed nested bags.
use super::*;
use oteryn_protocol_oteryn::cyclopedia_character::items::{Page, Row as ItemRow, filtered};
pub const HOLDINGS_SQL: &str = r#"
WITH RECURSIVE owner AS (
 SELECT character_id,world_id,account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1
), roots AS (
 SELECT s.item_instance_id,s.world_id,0 kind,false store_inbox FROM owner JOIN game_item_container_slots s USING(character_id,world_id)
 UNION ALL SELECT s.item_instance_id,s.world_id,0,false FROM owner JOIN game_character_equipment_slots s USING(character_id,world_id)
 UNION ALL SELECT s.item_instance_id,s.world_id,1,false FROM owner JOIN game_item_character_depot_locations s USING(character_id,world_id)
 UNION ALL SELECT s.item_instance_id,s.world_id,3,EXISTS (
   SELECT 1 FROM store_delivery_receipts r
   WHERE r.account_id=owner.account_id AND r.character_id=s.character_id AND r.world_id=s.world_id
     AND r.item_instance_id=s.item_instance_id AND r.result='COMMITTED'
     AND NOT EXISTS (SELECT 1 FROM game_store_restore_conflicts f
       WHERE f.delivery_operation_id=r.operation_id OR f.operation_id=r.operation_id)
 ) FROM owner JOIN game_item_character_inbox_locations s USING(character_id,world_id)
), edges AS (
 SELECT item_instance_id,world_id,parent_item_instance_id FROM game_item_container_entries
 UNION ALL SELECT item_instance_id,world_id,parent_item_instance_id FROM game_item_nested_entries
), tree AS (
 SELECT * FROM roots
 UNION SELECT e.item_instance_id,e.world_id,t.kind,t.store_inbox FROM tree t JOIN edges e ON e.parent_item_instance_id=t.item_instance_id AND e.world_id=t.world_id
), units AS (
 SELECT i.definition_production_key key,t.kind,i.quantity::bigint quantity,t.store_inbox,COALESCE(g.tier,0) tier
 FROM tree t JOIN game_item_instances i USING(item_instance_id,world_id)
 LEFT JOIN game_item_tiers g ON g.item_instance_id=i.item_instance_id
 WHERE i.lifecycle=1 AND i.definition_family='Item'
 UNION ALL SELECT b.definition_key,2,b.quantity,false,0 FROM owner JOIN game_character_stash_balances b USING(character_id,world_id) WHERE b.quantity>0
), per_tier AS (
 SELECT key COLLATE "C" key,tier,sum(quantity) tier_quantity,
 COALESCE(sum(quantity) FILTER(WHERE kind=3 AND store_inbox),0) store_count,
 COALESCE(sum(quantity) FILTER(WHERE kind=0),0)::bigint inventory,
 COALESCE(sum(quantity) FILTER(WHERE kind=1),0)::bigint depot,
 COALESCE(sum(quantity) FILTER(WHERE kind=2),0)::bigint stash,
 COALESCE(sum(quantity) FILTER(WHERE kind=3),0)::bigint inbox
 FROM units GROUP BY key COLLATE "C",tier
), grouped AS (
 SELECT key,sum(inventory)::bigint inventory,sum(depot)::bigint depot,
 sum(stash)::bigint stash,sum(inbox)::bigint inbox,sum(store_count)::bigint store_count,
 string_agg(format('Tier %s: %s',tier,tier_quantity),', ' ORDER BY tier) FILTER(WHERE tier>0) tiers
 FROM per_tier GROUP BY key
), named AS (
 SELECT grouped.*,COALESCE(names.name,grouped.key) display_name FROM grouped
 LEFT JOIN unnest($3::text[],$4::text[]) names(definition,name) ON names.definition=grouped.key
 WHERE (strpos(lower(COALESCE(names.name,grouped.key)),lower($5))>0 OR strpos(lower(grouped.key),lower($5))>0)
 AND CASE $6 WHEN 1 THEN inventory>0 WHEN 2 THEN depot>0 WHEN 3 THEN stash>0 WHEN 4 THEN inbox>0 WHEN 5 THEN store_count>0 ELSE true END
)
SELECT page.*,totals.total FROM (SELECT count(*)::bigint total FROM named) totals
LEFT JOIN (SELECT * FROM named ORDER BY key COLLATE "C" OFFSET $2 LIMIT 24) page ON true
ORDER BY page.key COLLATE "C"
"#;
impl DurabilityRoot {
    pub async fn read_cyclopedia_item_summary(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        offset: u16,
    ) -> Result<Page, CharacterAuthorityError> {
        Ok(self
            .read_cyclopedia_item_summary_filtered(
                authority,
                node,
                fence,
                filtered::Query {
                    offset,
                    location: None,
                    search: String::new(),
                },
                Vec::new(),
            )
            .await?
            .holdings)
    }
    pub async fn read_cyclopedia_item_summary_filtered(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        query: filtered::Query,
        names: Vec<(String, String)>,
    ) -> Result<filtered::Page, CharacterAuthorityError> {
        query
            .encode()
            .map_err(|_| CharacterAuthorityError::Rejected)?;
        let offset = query.offset;
        let (keys, names): (Vec<_>, Vec<_>) = names.into_iter().unzip();
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_observation_transaction(holder, deadline).await?;
                    super::super::character_authority::observe_recovery_fence(&mut tx, &recovery)
                        .await?;
                    if super::super::character_progression::observe_item_only_fence(
                        &mut tx, &fence, &node,
                    )
                    .await?
                    .is_err()
                    {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    }
                    let records = sqlx::query(HOLDINGS_SQL)
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(i64::from(offset))
                        .bind(keys)
                        .bind(names)
                        .bind(query.search.trim())
                        .bind(query.location.map_or(0i16, |location| location as i16 + 1))
                        .fetch_all(&mut *tx)
                        .await?;
                    let total = records
                        .first()
                        .map(|r| r.try_get::<i64, _>("total"))
                        .transpose()?
                        .unwrap_or(0);
                    let mut rows = Vec::with_capacity(records.len());
                    let mut labels = Vec::with_capacity(records.len());
                    for record in records {
                        let Some(definition) = record.try_get::<Option<String>, _>("key")? else {
                            continue;
                        };
                        labels.push(summary_label(
                            record.try_get("display_name")?,
                            record.try_get("store_count")?,
                            record.try_get::<Option<String>, _>("tiers")?.as_deref(),
                        ));
                        rows.push(ItemRow {
                            definition,
                            quantities: [
                                narrow(record.try_get("inventory")?)?,
                                narrow(record.try_get("depot")?)?,
                                narrow(record.try_get("stash")?)?,
                                narrow(record.try_get("inbox")?)?,
                            ],
                        });
                    }
                    let page = filtered::Page {
                        holdings: Page {
                            offset,
                            total: narrow(total)?,
                            rows,
                        },
                        names: labels,
                    };
                    if page.encode().is_err() {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    }
                    tx.rollback().await?;
                    Ok(Ok(page))
                })
            })
            .await?
    }
}

fn summary_label(mut name: String, store_count: i64, tiers: Option<&str>) -> String {
    let mut details = Vec::new();
    if store_count > 0 {
        details.push(format!("Store Inbox (included): {store_count}"));
    }
    if let Some(tiers) = tiers {
        details.push(tiers.to_owned());
    }
    if !details.is_empty() {
        let suffix = format!(" [{}]", details.join(", "));
        if name.len() + suffix.len() <= 512 {
            name.push_str(&suffix);
        }
    }
    name
}

#[cfg(test)]
mod tests {
    #[test]
    fn breakdown_does_not_replace_the_name_or_exceed_the_label_limit() {
        assert_eq!(super::summary_label("Bag".into(), 0, None), "Bag");
        assert_eq!(
            super::summary_label("Bag".into(), 2, Some("Tier 1: 3")),
            "Bag [Store Inbox (included): 2, Tier 1: 3]"
        );
        assert_eq!(
            super::summary_label("a".repeat(512), 1, None),
            "a".repeat(512)
        );
    }

    use crate::bestiary_postgres_harness as harness;
    use harness::{Harness, TestResult, debug, id};

    #[test]
    fn holdings_boundary_page_preserves_total_postgres() -> TestResult {
        let Some(admin) = harness::configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            harness::runtime().map_err(|error| error.to_string())?.block_on(async move {
                let h = Harness::create(admin, "holdings_boundary", true).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let fence = harness::item_fence()?;
                let empty = h.root.read_cyclopedia_item_summary(&authority, &h.node, fence, 0)
                    .await.map_err(debug)?;
                assert_eq!((empty.total, empty.rows.len()), (0, 0));
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                for index in 0..24_u8 {
                    sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,'definition-r1',1,encode($4,'hex')::uuid)")
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                        .bind(format!("oteryn:item.test.{index:02}"))
                        .bind(id(100 + index).as_slice()).execute(&mut *tx).await?;
                }
                tx.commit().await?;
                let first = h.root.read_cyclopedia_item_summary(&authority, &h.node, fence, 0)
                    .await.map_err(debug)?;
                assert_eq!((first.total, first.rows.len()), (24, 24));
                assert!(first.rows.iter().all(|row| row.quantities == [0, 0, 1, 0]));
                let store = h.root.read_cyclopedia_item_summary_filtered(&authority, &h.node, fence,
                    super::filtered::Query {offset:0,location:Some(oteryn_protocol_oteryn::cyclopedia_character::items::Location::StoreInbox),search:String::new()},Vec::new())
                    .await.map_err(debug)?;
                assert_eq!(store.holdings.total,0);
                let boundary = h.root.read_cyclopedia_item_summary(&authority, &h.node, fence, 24)
                    .await.map_err(debug)?;
                assert_eq!((boundary.offset, boundary.total, boundary.rows.len()), (24, 24, 0));
                assert_eq!(super::Page::decode(&boundary.encode().map_err(debug)?).map_err(debug)?, boundary);
                assert!(h.root.read_cyclopedia_item_summary(&authority, &h.node, fence, 25).await.is_err());
                drop(authority);
                drop(seal);
                h.cleanup().await
            }).map_err(|error: Box<dyn std::error::Error>| error.to_string())
        })?.join().map_err(|_| "holdings regression thread failed")??;
        Ok(())
    }
}
