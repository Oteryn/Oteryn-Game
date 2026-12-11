use super::{
    TestResult,
    fixture::{Harness, id},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::guild_chat_fixture::sid;

pub(super) const WARE: &str = "oteryn:item.tibia.i11367";
pub(super) const PRICE: i64 = 100;
pub(super) const START_GOLD: i64 = 1_000;
pub(super) const PLACEMENT_FEE: i64 = 20;

pub(super) async fn record_activation(h: &Harness, pin: &ChannelContentPin) -> TestResult {
    // Fresh admission independently reads the durably published content identity.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    Ok(())
}

pub(super) async fn initialize_reset(
    h: &Harness,
    room: &crate::content::QualifiedNativeEntryRoom,
) -> TestResult {
    let scope = room.movement_cells().scope();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    assert!(room.movement_cells().house_tiles().is_known_empty());
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)",
    )
    .bind(scope.world_id.as_bytes().as_slice())
    .bind(server.as_slice())
    .bind(scope.map_revision.as_str())
    .bind(client.as_slice())
    .bind(frame.as_slice())
    .fetch_one(&h.pool).await?);
    Ok(())
}

pub(super) async fn publish_reset(
    h: &Harness,
    room: &crate::content::QualifiedNativeEntryRoom,
) -> TestResult<crate::durability::world_reset::RetiringWorldReset> {
    let scope = room.movement_cells().scope();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)",
    )
    .bind(scope.world_id.as_bytes().as_slice())
    .bind(server.as_slice())
    .bind(scope.map_revision.as_str())
    .bind(client.as_slice())
    .bind(frame.as_slice())
    .fetch_one(&h.pool).await?);
    h.root
        .retiring_world_reset(scope.world_id)
        .await?
        .ok_or_else(|| "Market retiring reset".into())
}

pub(super) async fn publish_scope_ready(
    h: &Harness,
    node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> TestResult {
    use super::fixture::debug;
    use crate::durability::admission_authority_guards::{
        AdmissionGuardStore, GuardPublicationDisposition,
    };
    use crate::foundation::admission_authority_publication::*;

    let key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    let previous = AdmissionGuardStore::from_root(h.root.clone())
        .load(std::slice::from_ref(&key))
        .await?
        .pop()
        .flatten()
        .ok_or("fenced runtime readiness")?;
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut publisher = super::fresh_fixture::fresh::Source::new(now)?;
    publisher.rows.retain(|row| row.key == key);
    let row = publisher
        .rows
        .first_mut()
        .ok_or("replacement runtime readiness")?;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ownership_generation,
        ..
    } = &mut row.state
    else {
        return Err("expected runtime readiness".into());
    };
    *ownership_generation = generation;
    row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
        expected_publication_revision: previous.publication_revision,
    };
    row.publication_revision = previous.publication_revision + 1;
    row.source.source_revision = previous.source.source_revision + 1;
    row.source.decision_identity = format!("market-runtime-ready-{ownership_generation}");
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    assert_eq!(
        h.root
            .publish_runtime_readiness(node, &publication)
            .await
            .map_err(debug)?,
        GuardPublicationDisposition::Applied
    );
    Ok(())
}

pub(super) async fn seed_stock(h: &Harness, count: i32) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_depot_box_counters VALUES(encode($1,'hex')::uuid,0,1,$2+1,$2)",
    )
    .bind(id(41).as_slice())
    .bind(count)
    .execute(&mut *tx)
    .await?;
    for ordinal in 1..=count {
        let item = id(199 + u8::try_from(ordinal)?);
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($4,'hex')::uuid)")
            .bind(item.as_slice()).bind(id(42).as_slice()).bind(WARE).bind(id(209).as_slice())
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_character_depot_locations(item_instance_id,world_id,character_id,town_id,box_number,ordinal)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,0,1,$4)")
            .bind(item.as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(ordinal)
            .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn seed_gold(
    h: &Harness,
    account: [u8; 16],
    character: [u8; 16],
    tag: u8,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,sha256('fixture'),encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,1,$8,0,1,sha256('fixture'),0,encode($9,'hex')::uuid,encode($10,'hex')::uuid,encode($11,'hex')::uuid)")
        .bind(id(tag).as_slice()).bind(id(tag+1).as_slice()).bind(id(tag+2).as_slice())
        .bind(character.as_slice()).bind(account.as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(START_GOLD).bind(id(tag+3).as_slice()).bind(id(tag+4).as_slice()).bind(id(tag+5).as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,$6,0,$6,encode($5,'hex')::uuid)")
        .bind(id(tag+6).as_slice()).bind(id(tag+1).as_slice()).bind(account.as_slice())
        .bind(id(42).as_slice()).bind(character.as_slice()).bind(START_GOLD).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid)",
    )
    .bind(account.as_slice())
    .bind(id(42).as_slice())
    .bind(START_GOLD)
    .bind(id(tag + 6).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn gold(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
        (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid),
        (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($2,'hex')::uuid),
        (SELECT coalesce(sum(escrow_gold+held_credit_gold),0)::bigint FROM game_market_offers),
        (SELECT coalesce(sum(fee),0)::bigint FROM game_market_settlements)",
    )
    .bind(id(40).as_slice())
    .bind(sid(90, 2).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct DurableEffects {
    pub(super) market_and_gold: String,
    item_instances: String,
    pub(super) item_audit: Vec<String>,
}

pub(super) async fn durable_effects(h: &Harness) -> TestResult<DurableEffects> {
    let (market_and_gold, item_instances) = sqlx::query_as(
        "SELECT jsonb_build_array(
            (SELECT jsonb_agg(to_jsonb(o) ORDER BY occurrence) FROM game_market_operations o),
            (SELECT jsonb_agg(to_jsonb(s) ORDER BY transaction_id) FROM game_market_settlements s),
            (SELECT jsonb_agg(to_jsonb(o) ORDER BY transaction_id) FROM game_market_event_outbox o),
            (SELECT jsonb_agg(to_jsonb(o) ORDER BY offer_id) FROM game_market_offers o),
            (SELECT jsonb_agg(to_jsonb(b) ORDER BY account_id, world_id) FROM game_account_bank_balances b),
            (SELECT jsonb_agg(to_jsonb(e) ORDER BY entry_id) FROM game_account_bank_entries e),
            (SELECT jsonb_agg(to_jsonb(l) ORDER BY item_instance_id) FROM game_item_character_depot_locations l),
            (SELECT jsonb_agg(to_jsonb(l) ORDER BY item_instance_id) FROM game_item_character_inbox_locations l),
            (SELECT jsonb_agg(to_jsonb(l) ORDER BY item_instance_id) FROM game_item_market_escrow_locations l),
            (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id)
             FROM game_item_instances i WHERE definition_production_key=$1)
        )::text,
        (SELECT coalesce(jsonb_agg(to_jsonb(i) ORDER BY item_instance_id), '[]')::text
         FROM game_item_instances i)",
    )
    .bind(WARE)
    .fetch_one(&h.pool)
    .await?;
    Ok(DurableEffects {
        market_and_gold,
        item_instances,
        item_audit: item_audit(&h.pool).await?,
    })
}

// Each scenario owns its database, so the complete outbox also covers both
// characters' rows when an item's custody moves between them.
pub(super) async fn item_audit(pool: &sqlx::PgPool) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT to_jsonb(a)::text FROM game_item_audit_outbox a ORDER BY event_id",
    )
    .fetch_all(pool)
    .await?)
}

pub(super) async fn market_reserved(h: &Harness, character: [u8; 16]) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT market_reserved FROM game_character_inbox_counters
         WHERE character_id=encode($1,'hex')::uuid), 0)",
    )
    .bind(character.as_slice())
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn buy_gold(h: &Harness) -> TestResult<(i64, i64, Vec<(String, i64, i64, i64)>)> {
    let (bank, escrow) = sqlx::query_as(
        "SELECT (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid),
         (SELECT coalesce(sum(escrow_gold+held_credit_gold),0)::bigint FROM game_market_offers)",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let ledger = sqlx::query_as(
        "SELECT e.market_kind,e.amount,e.balance_before,e.balance_after FROM game_account_bank_entries e
         JOIN game_market_settlements s ON s.transaction_id=e.market_transaction_id
         WHERE e.account_id=encode($1,'hex')::uuid ORDER BY s.kind,e.balance_before DESC,e.entry_id",
    )
    .bind(id(40).as_slice())
    .fetch_all(&h.pool)
    .await?;
    Ok((bank, escrow, ledger))
}

pub(super) async fn market_events(h: &Harness) -> TestResult<Vec<i16>> {
    let orphans: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_market_event_outbox e
         LEFT JOIN game_market_settlements s USING(transaction_id)
         LEFT JOIN game_market_offers o ON o.offer_id=s.offer_id
         WHERE o.offer_id IS NULL",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(orphans, 0, "Market outbox rows without an offer");

    Ok(sqlx::query_scalar(
        "SELECT s.kind FROM game_market_event_outbox o
         JOIN game_market_settlements s USING(transaction_id) ORDER BY s.kind",
    )
    .fetch_all(&h.pool)
    .await?)
}

pub(super) async fn custody(h: &Harness, item: u8) -> TestResult<(i64, i64, i64, i64)> {
    super::antidup::totals(&h.pool).await?;
    Ok(sqlx::query_as("WITH target AS (SELECT encode($1,'hex')::uuid AS item)
        SELECT
          (SELECT count(*) FROM game_item_character_depot_locations,target WHERE item_instance_id=item AND character_id=encode($2,'hex')::uuid),
          (SELECT count(*) FROM game_item_market_escrow_locations,target WHERE item_instance_id=item),
          (SELECT count(*) FROM game_item_character_inbox_locations,target WHERE item_instance_id=item AND character_id=encode($2,'hex')::uuid),
          (SELECT count(*) FROM game_item_character_inbox_locations,target WHERE item_instance_id=item AND character_id=encode($3,'hex')::uuid)")
        .bind(id(item).as_slice()).bind(id(41).as_slice()).bind(sid(90,1).as_slice())
        .fetch_one(&h.pool).await?)
}

pub(super) async fn offer_for_item(h: &Harness, item: u8) -> TestResult<[u8; 16]> {
    let offer: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(offer_id) FROM game_item_market_escrow_locations WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(item).as_slice()).fetch_one(&h.pool).await?;
    Ok(offer.as_slice().try_into()?)
}

pub(super) async fn offer_state(h: &Harness, offer: [u8; 16]) -> TestResult<(i16, i32, i32)> {
    Ok(sqlx::query_as("SELECT state,remaining,inbox_reservation FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid")
        .bind(offer.as_slice()).fetch_one(&h.pool).await?)
}

pub(super) async fn live_stock(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*),coalesce(sum(quantity),0)::bigint FROM game_item_instances
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(WARE)
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn assert_sale(
    h: &Harness,
    offer: [u8; 16],
    placed: (i64, i64, i64, i64),
) -> TestResult {
    assert_eq!(custody(h, 200).await?, (0, 0, 0, 1));
    assert_eq!(
        live_stock(h).await?,
        (1, 1),
        "one live instance and one unit"
    );
    assert_eq!(offer_state(h, offer).await?, (2, 0, 0));
    let (seller, buyer, escrow, fees) = gold(h).await?;
    assert_eq!(
        (seller, buyer, escrow, fees),
        (placed.0 + PRICE, placed.1 - PRICE, 0, PLACEMENT_FEE)
    );
    assert_eq!(seller + buyer + escrow, placed.0 + placed.1 + placed.2);
    assert_eq!(seller + buyer + escrow + fees, 2 * START_GOLD);
    let receipts: Vec<i16> =
        sqlx::query_scalar("SELECT kind FROM game_market_operations ORDER BY kind")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(receipts, [1, 2]);
    Ok(())
}

pub(super) async fn assert_return(
    h: &Harness,
    offer: [u8; 16],
    item: u8,
    state: i16,
) -> TestResult {
    assert_eq!(custody(h, item).await?, (0, 0, 1, 0));
    assert_eq!(offer_state(h, offer).await?, (state, 1, 0));
    let terminal: (i64, i64) = sqlx::query_as(
        "SELECT count(*),count(o.transaction_id) FROM game_market_settlements s
         LEFT JOIN game_market_operations o USING(transaction_id)
         WHERE s.offer_id=encode($1,'hex')::uuid AND s.kind=$2",
    )
    .bind(offer.as_slice())
    .bind(state)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(terminal, (1, 1));
    Ok(())
}
