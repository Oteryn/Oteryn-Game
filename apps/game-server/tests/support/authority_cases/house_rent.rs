//! S05 PostgreSQL cases drive the production rent port and the existing disposition mover.
use crate::item_transfer_postgres_cases::{
    Harness, TestResult, WORLD, configured_admin, debug, id, runtime, scope,
};
use sqlx::Executor;

const HOUSE: &str = "oteryn:content.house.rent_test";

async fn seed_due_rent(h: &Harness, hours_overdue: i32) -> TestResult {
    sqlx::query(include_str!("../owned_house_fixture.sql"))
        .bind(id(WORLD).as_slice())
        .bind(HOUSE)
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query(
        "UPDATE game_house_properties SET rent_gold=100,revision=revision+1,
         paid_until=statement_timestamp()-make_interval(hours => $2) WHERE house_key=$1",
    )
    .bind(HOUSE)
    .bind(hours_overdue)
    .execute(&h.pool)
    .await?;
    Ok(())
}

#[test]
fn house_rent_after_outage_delivers_readable_notice_before_eviction() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_outage").await?;
        seed_due_rent(&h, 192).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        let noticed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_house_rent_inbox_letters l
                JOIN game_item_texts t ON t.item_instance_id=l.letter_id
                JOIN game_item_character_inbox_locations i ON i.item_instance_id=l.letter_id
                JOIN game_house_rent_state s ON (s.world_id,s.house_key)=(l.world_id,l.house_key)
                WHERE l.house_key=$1 AND i.character_id=l.owner_character_id
                 AND s.grace_until=t.written_at+interval '168 hours'
                 AND t.text LIKE '%Have it within 7 days or you will lose this house.')
             AND NOT EXISTS(SELECT 1 FROM game_house_dispositions WHERE house_key=$1)",
        )
        .bind(HOUSE)
        .fetch_one(&h.pool)
        .await?;
        assert!(
            noticed,
            "an outage must lead to readable notice and a future deadline"
        );
        assert!(!h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!("PG_MARKER rent notice after outage");
        Ok(())
    })
}

#[test]
fn house_rent_after_released_eviction_reaches_current_tenure() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_released").await?;
        seed_due_rent(&h, 1).await?;
        // A historical completed operation, including a prior tenure of the same character.
        sqlx::query(
            "INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,
              ownership_revision,state,cause,noticed_at,due_at,frozen_at,drained_at,released_at,census_count,census_digest)
             SELECT world_id,house_key,owner_character_id,ownership_generation,3,'EVICTION',
              1,1,2,3,4,0,sha256(''::bytea) FROM game_house_properties WHERE house_key=$1",
        ).bind(HOUSE).execute(&h.pool).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let advanced = h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_rent_inbox_letters WHERE house_key=$1")
            .bind(HOUSE).fetch_one(&h.pool).await?;
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert_eq!((advanced,count),(true,1),"a released eviction cannot block rent");
        println!("PG_MARKER rent after released eviction");
        Ok(())
    })
}

#[test]
fn house_rent_leaves_a_frozen_departure_uncharged() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_frozen").await?;
        seed_due_rent(&h, 1).await?;
        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query(
            "INSERT INTO game_account_bank_balances
             SELECT owner_account_id,world_id,100,game_character_uuid_v7() FROM game_house_properties WHERE house_key=$1",
        ).bind(HOUSE).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,
              ownership_revision,state,cause,noticed_at,due_at,frozen_at,census_count,census_digest)
             SELECT world_id,house_key,owner_character_id,ownership_generation,2,'MOVE_OUT',
              1,86400001,86400002,0,sha256(''::bytea) FROM game_house_properties WHERE house_key=$1",
        ).bind(HOUSE).execute(&mut *tx).await?;
        tx.commit().await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let advanced = h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?;
        let after: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT sum(balance)::bigint FROM game_account_bank_balances),
                    (SELECT count(*) FROM game_house_rent_payments WHERE house_key=$1)",
        ).bind(HOUSE).fetch_one(&h.pool).await?;
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert_eq!((advanced, after), (false, (100, 0)), "a frozen departure is no longer charged");
        println!("PG_MARKER frozen departure keeps its rent gold");
        Ok(())
    })
}

async fn seed_unanswered_offer(h: &Harness, due_in_hours: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    tx.execute("SET LOCAL session_replication_role=replica").await?;
    sqlx::query(
        "INSERT INTO game_house_sale_offers(offer_id,world_id,house_key,seller,seller_account,recipient,
          recipient_account,ownership_revision,price,rent,due_at,created_at,state,last_event)
         SELECT game_character_uuid_v7(),world_id,house_key,owner_character_id,owner_account_id,
          game_character_uuid_v7(),game_character_uuid_v7(),ownership_generation,200,rent_gold,
          t+$2::bigint*3600000,t+$2::bigint*3600000-172800000,1,game_character_uuid_v7()
         FROM game_house_properties CROSS JOIN LATERAL
          (SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS t) now_ms
         WHERE house_key=$1",
    )
    .bind(HOUSE)
    .bind(due_in_hours)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn offer_and_audits(h: &Harness) -> TestResult<(i16, i64)> {
    Ok(sqlx::query_as(
        "SELECT o.state,(SELECT count(*) FROM game_house_sale_events e
           JOIN game_house_sale_audit_outbox a USING(event_id) WHERE e.offer_id=o.offer_id AND e.action=8)
         FROM game_house_sale_offers o WHERE o.house_key=$1",
    )
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn house_sale_unanswered_offer_ends_at_its_deadline() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_offer_deadline").await?;
        seed_due_rent(&h, -240).await?;
        seed_unanswered_offer(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let early = h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?;
        let open = offer_and_audits(&h).await?;
        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("UPDATE game_house_sale_offers SET due_at=due_at-7200000,created_at=created_at-7200000 WHERE house_key=$1")
            .bind(HOUSE).execute(&mut *tx).await?;
        tx.commit().await?;
        let due = h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?;
        let ended = offer_and_audits(&h).await?;
        let again = h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?;
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert_eq!((early, open), (false, (1, 0)), "an offer before its deadline stays open");
        assert_eq!((due, ended, again), (true, (3, 1), false), "the deadline ends it once with its audit");
        println!("PG_MARKER unanswered house offer deadline");
        Ok(())
    })
}

#[test]
fn house_sale_unanswered_offer_ends_with_the_evicted_ownership() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_offer_eviction").await?;
        seed_due_rent(&h, -240).await?;
        seed_unanswered_offer(&h, 24).await?;
        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query(
            "INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,
              ownership_revision,state,cause,noticed_at,due_at)
             SELECT world_id,house_key,owner_character_id,ownership_generation,1,'EVICTION',1,1
             FROM game_house_properties WHERE house_key=$1",
        ).bind(HOUSE).execute(&mut *tx).await?;
        tx.commit().await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let permit = crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(scope()?)
            .await.map_err(debug)?;
        for _ in 0..2 {
            h.root.drain_house_dispositions(&permit, &authority, &h.node, scope()?, 1).await.map_err(debug)?;
        }
        let vacant: bool = sqlx::query_scalar(
            "SELECT owner_character_id IS NULL AND state=1 FROM game_house_properties WHERE house_key=$1",
        ).bind(HOUSE).fetch_one(&h.pool).await?;
        let ended = offer_and_audits(&h).await?;
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert!(vacant, "the eviction releases the house");
        assert_eq!(ended, (3, 1), "the release ends the open offer with its audit");
        println!("PG_MARKER unanswered house offer after eviction");
        Ok(())
    })
}

#[test]
fn house_rent_expiry_supersedes_later_move_out_with_both_audits() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_supersede").await?;
        seed_due_rent(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        expire_rent_fixture(&h).await?;
        let notice: String = sqlx::query_scalar(
            "INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at)
             SELECT world_id,house_key,owner_character_id,ownership_generation,1,t,t+86400000
             FROM game_house_properties CROSS JOIN LATERAL
              (SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS t) NOW_MS
             WHERE house_key=$1 RETURNING operation_id::text",
        ).bind(HOUSE).fetch_one(&h.pool).await?;
        assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        let proved: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_house_dispositions old
             JOIN game_house_dispositions eviction USING(world_id,house_key)
             JOIN game_house_disposition_audit_outbox cancelled ON cancelled.operation_id=old.operation_id
             JOIN game_house_disposition_audit_outbox started ON started.operation_id=eviction.operation_id
             WHERE old.operation_id=$1::uuid AND old.state=4
              AND eviction.cause='EVICTION' AND eviction.state=1
              AND old.written_xact_id=eviction.written_xact_id
              AND old.written_xact_id=cancelled.written_xact_id AND eviction.written_xact_id=started.written_xact_id)",
        ).bind(&notice).fetch_one(&h.pool).await?;
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert!(proved,"the later move-out must be superseded with both audits");
        println!("PG_MARKER rent supersedes later move-out");
        Ok(())
    })
}

async fn expire_rent_fixture(h: &Harness) -> TestResult {
    sqlx::query(
        "WITH due AS (
           UPDATE game_house_properties SET paid_until=statement_timestamp()-interval '168 hours',
             revision=revision+1 WHERE house_key=$1 RETURNING world_id,house_key,paid_until
         )
         UPDATE game_house_rent_state s SET grace_until=due.paid_until+interval '168 hours',
           next_rent_at=due.paid_until+interval '168 hours'
         FROM due WHERE (s.world_id,s.house_key)=(due.world_id,due.house_key)",
    )
    .bind(HOUSE)
    .execute(&h.pool)
    .await?;
    Ok(())
}

#[test]
fn house_rent_earlier_grace_wins_when_disposition_worker_runs_first() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_disposition_first").await?;
        seed_due_rent(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        let (notice, account, world): (String, String, String) = sqlx::query_as(
            "WITH arrears AS (
                UPDATE game_house_properties SET paid_until=statement_timestamp()-interval '9 days',
                  revision=revision+1 WHERE house_key=$1 RETURNING *
             ), expired AS (
                UPDATE game_house_rent_state s SET grace_until=a.paid_until+interval '7 days',
                  next_rent_at=a.paid_until+interval '7 days'
                FROM arrears a WHERE (s.world_id,s.house_key)=(a.world_id,a.house_key)
                RETURNING s.world_id,s.house_key
             ), departure AS (
                INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,
                  ownership_revision,state,noticed_at,due_at,cause)
                SELECT a.world_id,a.house_key,a.owner_character_id,a.ownership_generation,1,
                  game_house_calendar_milliseconds(statement_timestamp()-interval '3 days'),
                  game_house_calendar_milliseconds(statement_timestamp()-interval '1 day'),'MOVE_OUT'
                FROM arrears a JOIN expired e USING(world_id,house_key)
                RETURNING operation_id,world_id,house_key
             )
             SELECT d.operation_id::text,a.owner_account_id::text,d.world_id::text
             FROM departure d JOIN arrears a USING(world_id,house_key)",
        ).bind(HOUSE).fetch_one(&h.pool).await?;
        let permit = crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(scope()?)
            .await.map_err(debug)?;
        // No rent tick between backdating both deadlines and the first advancement.
        h.root.drain_house_dispositions(&permit, &authority, &h.node, scope()?, 1).await.map_err(debug)?;
        let eviction: String = sqlx::query_scalar(
            "SELECT eviction.operation_id::text FROM game_house_dispositions old
             JOIN game_house_dispositions eviction USING(world_id,house_key)
             JOIN game_house_disposition_audit_outbox cancelled ON cancelled.operation_id=old.operation_id
             JOIN game_house_disposition_audit_outbox started ON started.operation_id=eviction.operation_id
             WHERE old.operation_id=$1::uuid AND old.state=4 AND old.frozen_at IS NULL
              AND eviction.cause='EVICTION' AND eviction.state=1
              AND old.written_xact_id=eviction.written_xact_id
              AND old.written_xact_id=cancelled.written_xact_id
              AND eviction.written_xact_id=started.written_xact_id",
        ).bind(&notice).fetch_one(&h.pool).await?;
        let earliest_expiry: String = sqlx::query_scalar("SELECT (clock_timestamp()+interval '30 days')::text")
            .fetch_one(&h.pool).await?;
        h.root.drain_house_dispositions(&permit, &authority, &h.node, scope()?, 1).await.map_err(debug)?;
        h.root.drain_house_dispositions(&permit, &authority, &h.node, scope()?, 1).await.map_err(debug)?;
        let released: bool = sqlx::query_scalar(
            "SELECT state=3 AND released_at IS NOT NULL FROM game_house_dispositions WHERE operation_id=$1::uuid",
        ).bind(&eviction).fetch_one(&h.pool).await?;
        let bans: (i64, Option<bool>) = sqlx::query_as(
            "SELECT count(*),bool_and(world_id=$2::uuid AND
              banned_until BETWEEN $3::timestamptz AND clock_timestamp()+interval '30 days')
             FROM game_account_house_bans WHERE account_id=$1::uuid",
        ).bind(&account).bind(&world).bind(&earliest_expiry).fetch_one(&h.pool).await?;
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert!(released, "the replacement eviction reaches release");
        assert_eq!(bans, (1, Some(true)), "disposition-first writes the same 30-day World ban");
        println!("PG_MARKER earlier rent grace wins disposition-first");
        Ok(())
    })
}

#[test]
fn rent_payment_warning_and_grace_expiry_moves_items_to_inbox() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent").await?;
        let world = hex::encode(id(WORLD));
        let character = hex::encode(id(41));
        let account: String = sqlx::query_scalar(
            "SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until) VALUES($1::uuid,$2,'private_house',3,100,decode(repeat('01',32),'hex'),$3::uuid,$4::uuid,1,1,1,game_character_uuid_v7(),statement_timestamp())")
            .bind(&world).bind(HOUSE).bind(&character).bind(&account).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) SELECT $1::uuid,$2,$3::uuid,1,acquisition_receipt_ref FROM game_house_properties WHERE world_id=$1::uuid AND house_key=$2")
            .bind(&world).bind(HOUSE).bind(&character).execute(&mut *tx).await?;
        // The production census updates sleepers even when this house has no beds.
        sqlx::query("INSERT INTO game_house_bed_revisions(world_id,house_key,revision) VALUES($1::uuid,$2,1)")
            .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
        // game_house_property_proven (0143/0228) checks every UPDATE of this house at commit:
        // the canonical owner row carries the property's receipt and the account holds its slot.
        sqlx::query("INSERT INTO game_account_housing_slots(account_id,world_id,house_key) VALUES($1::uuid,$2::uuid,$3)")
            .bind(&account).bind(&world).bind(HOUSE).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_rent_state(world_id,house_key,warnings,next_rent_at) VALUES($1::uuid,$2,0,statement_timestamp()-interval '1 day')")
            .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) VALUES ($1::uuid,$2,'guest',$3::uuid),($1::uuid,$2,'subowner',$3::uuid),($1::uuid,$2,'door:1:2:3',$3::uuid)")
            .bind(&world).bind(HOUSE).bind(&character).execute(&mut *tx).await?;
        tx.commit().await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;

        // paid_until is the donor's collection gate: a prepaid house is not charged early.
        sqlx::query("UPDATE game_house_properties SET paid_until=statement_timestamp()+interval '1 day',revision=revision+1 WHERE house_key=$1")
            .bind(HOUSE).execute(&h.pool).await?;
        assert!(!h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        assert_eq!(sqlx::query_scalar::<_,i16>("SELECT warnings FROM game_house_rent_state WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,0);
        sqlx::query("UPDATE game_house_properties SET paid_until=statement_timestamp()-interval '1 day',revision=revision+1 WHERE house_key=$1")
            .bind(HOUSE).execute(&h.pool).await?;

        // A stale execution generation cannot collect rent or issue a warning.
        assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 2).await.is_err());
        assert_eq!(sqlx::query_scalar::<_,i16>("SELECT warnings FROM game_house_rent_state WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,0);

        // No balance: one durable Inbox letter, exactly as payHouses warns its owner.
        assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
        let warning: i16 = sqlx::query_scalar("SELECT warnings FROM game_house_rent_state WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?;
        assert_eq!(warning, 1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_rent_inbox_letters WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_rent_inbox_letters r JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.letter_id AND i.world_id=r.world_id AND i.character_id=r.owner_character_id WHERE r.house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,1,"the warning letter is a real owner Inbox item");

        // Install a valid preceding rent ledger/balance, then prove collection debits it.
        let mut tx=h.pool.begin().await?;tx.execute("SET LOCAL session_replication_role=replica").await?;
        let entry:String=sqlx::query_scalar("WITH ids AS (SELECT game_character_uuid_v7() payment,game_character_uuid_v7() entry) INSERT INTO game_house_rent_payments SELECT payment,$1::uuid,$2,$3::uuid,$4::uuid,1,entry,statement_timestamp() FROM ids RETURNING bank_entry_id::text").bind(&world).bind(HOUSE).bind(&account).bind(&character).fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_bank_entries(entry_id,house_rent_payment_id,house_rent_kind,account_id,world_id,amount,balance_before,balance_after,acting_character_id) SELECT $1::uuid,payment_id,'HOUSE_RENT',$2::uuid,$3::uuid,1,101,100,$4::uuid FROM game_house_rent_payments WHERE bank_entry_id=$1::uuid").bind(&entry).bind(&account).bind(&world).bind(&character).execute(&mut *tx).await?;
        // The fixture balance is installed with triggers disabled; the production debit below runs every guard.
        sqlx::query("INSERT INTO game_account_bank_balances VALUES($1::uuid,$2::uuid,100,$3::uuid)").bind(&account).bind(&world).bind(entry).execute(&mut *tx).await?;
        sqlx::query("UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '1 day' WHERE house_key=$1").bind(HOUSE).execute(&mut *tx).await?;
        tx.commit().await?;
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT balance FROM game_account_bank_balances WHERE account_id=$1::uuid AND world_id=$2::uuid").bind(&account).bind(&world).fetch_one(&h.pool).await?,0);

        // The new arrears cycle sends one letter. Daily collection retries stay within grace.
        let mut tx=h.pool.begin().await?;tx.execute("SET LOCAL session_replication_role=replica").await?;
        let item:String=sqlx::query_scalar("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(game_character_uuid_v7(),$1::uuid,'Item','fixture:rent.item','r1',1,1,game_character_uuid_v7()) RETURNING item_instance_id::text").bind(&world).fetch_one(&mut *tx).await?;
        let placement:String=sqlx::query_scalar("SELECT game_character_uuid_v7()::text").fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_interior_locations VALUES($1::uuid,$2::uuid,$3,'\\x01',1,$4::uuid)").bind(&item).bind(&world).bind(HOUSE).bind(&placement).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES($1::uuid,$2::uuid,$3,$4::uuid,$5::uuid,1)").bind(&item).bind(&world).bind(HOUSE).bind(&character).bind(&placement).execute(&mut *tx).await?;
        tx.commit().await?;
        sqlx::query("UPDATE game_house_properties SET paid_until=statement_timestamp()-interval '1 day',revision=revision+1 WHERE house_key=$1").bind(HOUSE).execute(&h.pool).await?;
        sqlx::query("UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '1 day' WHERE house_key=$1").bind(HOUSE).execute(&h.pool).await?;
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?);
        assert!(sqlx::query_scalar::<_,bool>("SELECT s.grace_until=p.paid_until+interval '168 hours' AND s.next_rent_at< s.grace_until FROM game_house_rent_state s JOIN game_house_properties p USING(world_id,house_key) WHERE s.house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?);
        for _ in 0..7 {
            sqlx::query("UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '1 second' WHERE house_key=$1").bind(HOUSE).execute(&h.pool).await?;
            assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?);
            assert_eq!(sqlx::query_scalar::<_,i16>("SELECT warnings FROM game_house_rent_state WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,1);
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_dispositions WHERE house_key=$1 AND cause='EVICTION'").bind(HOUSE).fetch_one(&h.pool).await?,0);
        }
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_rent_inbox_letters WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,2,"one warning per arrears cycle");
        sqlx::query("UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '2 days', grace_until=statement_timestamp()-interval '1 second' WHERE house_key=$1").bind(HOUSE).execute(&h.pool).await?;
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_rent_inbox_letters WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,2);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_disposition_audit_outbox a JOIN game_house_dispositions d USING(operation_id) WHERE d.house_key=$1 AND d.cause='EVICTION' AND a.written_xact_id=d.written_xact_id").bind(HOUSE).fetch_one(&h.pool).await?,1,"eviction creation carries its own physical audit event");
        sqlx::query("UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '2 days' WHERE house_key=$1").bind(HOUSE).execute(&h.pool).await?;
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_dispositions WHERE house_key=$1 AND cause='EVICTION'").bind(HOUSE).fetch_one(&h.pool).await?,1,"repeated terminal cycles never duplicate eviction");
        let disposition_grants: (bool,bool,bool) = sqlx::query_as("SELECT has_function_privilege('public','game_house_disposition_is_personal_move_out(uuid)','EXECUTE'),has_function_privilege('oteryn_game_runtime','game_house_disposition_is_personal_move_out(uuid)','EXECUTE'),has_function_privilege('oteryn_game_control','game_house_disposition_is_personal_move_out(uuid)','EXECUTE')").fetch_one(&h.pool).await?;
        assert_eq!(disposition_grants,(false,true,true),"the disposition classifier is private to the two game roles");
        let cause:String=sqlx::query_scalar("SELECT cause FROM game_house_dispositions WHERE house_key=$1 AND state=1").bind(HOUSE).fetch_one(&h.pool).await?;
        assert_eq!(cause,"EVICTION");
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_acl_entries WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,3);

        let operation:String=sqlx::query_scalar("SELECT operation_id::text FROM game_house_dispositions WHERE house_key=$1 AND cause='EVICTION'").bind(HOUSE).fetch_one(&h.pool).await?;
        let permit=crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(scope()?).await.map_err(debug)?;
        h.root.drain_house_dispositions(&permit,&authority,&h.node,scope()?,1).await.map_err(debug)?;
        assert_eq!(sqlx::query_scalar::<_,i16>("SELECT state FROM game_house_dispositions WHERE operation_id=$1::uuid").bind(&operation).fetch_one(&h.pool).await?,2,"the first pass freezes the census without delivery");
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_disposition_steps WHERE operation_id=$1::uuid").bind(&operation).fetch_one(&h.pool).await?,0);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_house_bans WHERE account_id=$1::uuid").bind(&account).fetch_one(&h.pool).await?,0,"the freeze does not yet release the house or ban the account");
        let earliest_expiry: String = sqlx::query_scalar("SELECT (clock_timestamp() + interval '30 days')::text").fetch_one(&h.pool).await?;
        h.root.drain_house_dispositions(&permit,&authority,&h.node,scope()?,1).await.map_err(debug)?;
        assert_eq!(sqlx::query_scalar::<_,i16>("SELECT state FROM game_house_dispositions WHERE operation_id=$1::uuid").bind(&operation).fetch_one(&h.pool).await?,3);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_acl_entries WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,0);
        let bans: (i64, Option<bool>) = sqlx::query_as(
            "SELECT count(*), bool_and(world_id=$2::uuid AND banned_until BETWEEN $3::timestamptz AND clock_timestamp() + interval '30 days') \
             FROM game_account_house_bans WHERE account_id=$1::uuid",
        ).bind(&account).bind(&world).bind(&earliest_expiry).fetch_one(&h.pool).await?;
        assert_eq!(bans, (1, Some(true)), "release writes one 30-day ban for the evicted account on that World");
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_disposition_steps WHERE operation_id=$1::uuid AND step_number=1").bind(&operation).fetch_one(&h.pool).await?,1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_character_inbox_locations WHERE item_instance_id=$1::uuid AND character_id=$2::uuid").bind(&item).bind(&character).fetch_one(&h.pool).await?,1);

        // A genuine live-index collision on the terminal house is local: the next house still advances.
        let collision="oteryn:content.house.rent_test_collision";
        let other="oteryn:content.house.rent_test_z";
        let mut tx=h.pool.begin().await?;tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until) VALUES($1::uuid,$2,'private_house',3,100,decode(repeat('03',32),'hex'),$3::uuid,$4::uuid,1,1,1,game_character_uuid_v7(),statement_timestamp()-interval '1 day')")
            .bind(&world).bind(collision).bind(&character).bind(&account).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) VALUES($1::uuid,$2,$3::uuid,1,game_character_uuid_v7())")
            .bind(&world).bind(collision).bind(&character).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_rent_state(world_id,house_key,warnings,next_rent_at,grace_until,grace_ownership_generation) VALUES($1::uuid,$2,1,statement_timestamp()-interval '2 days',statement_timestamp()-interval '2 days',1)")
            .bind(&world).bind(collision).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at,cause) VALUES($1::uuid,$2,$3::uuid,1,1,0,86400000,'MOVE_OUT')")
            .bind(&world).bind(collision).bind(&character).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until) VALUES($1::uuid,$2,'private_house',3,100,decode(repeat('02',32),'hex'),$3::uuid,$4::uuid,1,1,1,game_character_uuid_v7(),statement_timestamp()-interval '1 day')")
            .bind(&world).bind(other).bind(&character).bind(&account).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) VALUES($1::uuid,$2,$3::uuid,1,game_character_uuid_v7())")
            .bind(&world).bind(other).bind(&character).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_rent_state(world_id,house_key,warnings,next_rent_at) VALUES($1::uuid,$2,0,statement_timestamp()-interval '1 day')")
            .bind(&world).bind(other).execute(&mut *tx).await?;
        tx.commit().await?;
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?,"the colliding disposition is isolated per house");
        assert_eq!(sqlx::query_scalar::<_,i16>("SELECT warnings FROM game_house_rent_state WHERE house_key=$1").bind(collision).fetch_one(&h.pool).await?,1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_dispositions WHERE house_key=$1").bind(collision).fetch_one(&h.pool).await?,1,"the live MOVE_OUT really collided with the attempted eviction");
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?, 1).await?,"the world pass continues with the next due house");
        assert_eq!(sqlx::query_scalar::<_,i16>("SELECT warnings FROM game_house_rent_state WHERE house_key=$1").bind(other).fetch_one(&h.pool).await?,1);

        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn house_rent_retries_daily_for_each_paid_rent_period() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_daily_retry").await?;
        sqlx::query(include_str!("../owned_house_fixture.sql"))
            .bind(id(WORLD).as_slice())
            .bind(HOUSE)
            .bind(id(41).as_slice())
            .execute(&h.pool)
            .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        for (period, hours_overdue) in [("weekly", 1_i32), ("monthly", 2), ("yearly", 3)] {
            sqlx::query("UPDATE game_house_rent_config SET rent_period=$1")
                .bind(period)
                .execute(&h.pool)
                .await?;
            sqlx::query(
                "UPDATE game_house_properties SET rent_gold=100,revision=revision+1,
                 paid_until=statement_timestamp()-make_interval(hours => $2) WHERE house_key=$1",
            )
            .bind(HOUSE)
            .bind(hours_overdue)
            .execute(&h.pool)
            .await?;
            sqlx::query("DELETE FROM game_house_rent_state WHERE house_key=$1")
                .bind(HOUSE)
                .execute(&h.pool)
                .await?;
            assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
            let retries_daily: bool = sqlx::query_scalar(
                "SELECT s.next_rent_at = t.written_at + interval '24 hours'
                 FROM game_house_rent_state s JOIN game_house_rent_inbox_letters l USING(world_id,house_key)
                 JOIN game_item_texts t ON t.item_instance_id=l.letter_id
                 WHERE s.house_key=$1 ORDER BY l.delivered_at DESC LIMIT 1",
            )
            .bind(HOUSE)
            .fetch_one(&h.pool)
            .await?;
            assert!(retries_daily, "{period} rent must be retried the next day");
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!("PG_MARKER house rent daily retries elapsed={:?}", started.elapsed());
        Ok(())
    })
}

#[test]
fn house_rent_inactivity_loss_after_30_days() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let h = Harness::create(admin, "house_rent_inactivity").await?;
        let world = hex::encode(id(WORLD));
        let character = hex::encode(id(41));
        let account: String = sqlx::query_scalar(
            "SELECT account_id::text FROM game_character_roots WHERE character_id=$1::uuid",
        )
        .bind(&character)
        .fetch_one(&h.pool)
        .await?;
        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until) VALUES($1::uuid,$2,'private_house',3,100,decode(repeat('04',32),'hex'),$3::uuid,$4::uuid,1,1,1,game_character_uuid_v7(),statement_timestamp()+interval '90 days')")
            .bind(&world).bind(HOUSE).bind(&character).bind(&account).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) SELECT world_id,house_key,owner_character_id,1,acquisition_receipt_ref FROM game_house_properties WHERE world_id=$1::uuid AND house_key=$2")
            .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_housing_slots(account_id,world_id,house_key) VALUES($1::uuid,$2::uuid,$3)")
            .bind(&account).bind(&world).bind(HOUSE).execute(&mut *tx).await?;
        sqlx::query("UPDATE game_durability_reconnect_sessions SET training_created_at_us=floor(extract(epoch FROM statement_timestamp()-interval '29 days')*1000000)::bigint WHERE character_id=$1::uuid")
            .bind(&character).execute(&mut *tx).await?;
        tx.commit().await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;

        assert!(!h.root.advance_house_rent(&authority,&h.node,scope()?,1).await?);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_dispositions WHERE house_key=$1 AND cause='EVICTION'").bind(HOUSE).fetch_one(&h.pool).await?,0);

        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("UPDATE game_house_rent_config SET lose_after_inactivity_days=0").execute(&mut *tx).await?;
        sqlx::query("UPDATE game_durability_reconnect_sessions SET training_created_at_us=floor(extract(epoch FROM statement_timestamp()-interval '400 days')*1000000)::bigint WHERE character_id=$1::uuid")
            .bind(&character).execute(&mut *tx).await?;
        tx.commit().await?;
        assert!(!h.root.advance_house_rent(&authority,&h.node,scope()?,1).await?);

        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("UPDATE game_house_rent_config SET lose_after_inactivity_days=30").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM game_durability_reconnect_sessions WHERE character_id=$1::uuid")
            .bind(&character).execute(&mut *tx).await?;
        tx.commit().await?;
        assert!(!h.root.advance_house_rent(&authority,&h.node,scope()?,1).await?);

        let mut tx = h.pool.begin().await?;
        tx.execute("SET LOCAL session_replication_role=replica").await?;
        sqlx::query("INSERT INTO game_durability_reconnect_sessions(game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state,training_created_at_us) VALUES(game_character_uuid_v7(),$1::uuid,$2::uuid,$3::uuid,1,$3::uuid,game_character_uuid_v7(),1,999999,1,1,1,1,decode(repeat('09',16),'hex'),3,floor(extract(epoch FROM statement_timestamp()-interval '31 days')*1000000)::bigint)")
            .bind(&account).bind(&character).bind(&world).execute(&mut *tx).await?;
        tx.commit().await?;
        seed_reacquired_house_history(&h).await?;
        assert!(h.root.advance_house_rent(&authority,&h.node,scope()?,1).await?);
        assert_reacquired_house_eviction(&h).await?;
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_rent_inbox_letters WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?,0);

        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn house_rent_arrears_after_reacquisition_creates_new_eviction() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = runtime().map_err(debug)?;
            runtime.block_on(async {
                let h = Harness::create(admin, "house_rent_reacquired").await?;
                let mut tx = h.pool.begin().await?;
                tx.execute("SET LOCAL session_replication_role=replica").await?;
                sqlx::query(include_str!("../owned_house_fixture.sql"))
                    .bind(id(WORLD).as_slice()).bind(HOUSE).bind(id(41).as_slice())
                    .execute(&mut *tx).await?;
                sqlx::query("UPDATE game_house_rent_config SET lose_after_inactivity_days=0")
                    .execute(&mut *tx).await?;
                sqlx::query("UPDATE game_house_properties SET rent_gold=100,paid_until=statement_timestamp()-interval '1 day' WHERE house_key=$1")
                    .bind(HOUSE).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_house_rent_state(world_id,house_key,warnings,next_rent_at,grace_until,grace_ownership_generation) SELECT world_id,house_key,1,paid_until,paid_until,ownership_generation FROM game_house_properties WHERE house_key=$1")
                    .bind(HOUSE).execute(&mut *tx).await?;
                tx.commit().await?;
                seed_reacquired_house_history(&h).await?;
                // A new tenure starts its own warning period; this one has already run out.
                sqlx::query("UPDATE game_house_rent_state s SET grace_ownership_generation=p.ownership_generation FROM game_house_properties p WHERE (p.world_id,p.house_key)=(s.world_id,s.house_key) AND p.house_key=$1")
                    .bind(HOUSE).execute(&h.pool).await?;

                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
                assert_reacquired_house_eviction(&h).await?;
                drop(authority);
                drop(seal);
                h.cleanup().await
            }).map_err(debug)
        })?
        .join()
        .map_err(|_| "reacquired house rent worker failed")??;
    Ok(())
}

async fn seed_reacquired_house_history(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    tx.execute("SET LOCAL session_replication_role=replica")
        .await?;
    sqlx::query(
        "INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,
         state,noticed_at,due_at,cause,frozen_at,drained_at,census_count,census_digest,released_at)
         SELECT world_id,house_key,owner_character_id,ownership_revision,3,1,1,'EVICTION',2,3,0,
         decode(repeat('00',32),'hex'),3 FROM game_house_ownership WHERE house_key=$1",
    ).bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_house_properties SET ownership_generation=ownership_generation+2,revision=revision+2 WHERE house_key=$1")
        .bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_house_ownership SET ownership_revision=ownership_revision+2 WHERE house_key=$1")
        .bind(HOUSE).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn assert_reacquired_house_eviction(h: &Harness) -> TestResult {
    let dispositions: Vec<(i16, bool, bool)> = sqlx::query_as(
        "SELECT d.state,d.released_at IS NULL,d.ownership_revision=o.ownership_revision
         FROM game_house_dispositions d JOIN game_house_ownership o USING(world_id,house_key)
         WHERE d.house_key=$1 AND d.cause='EVICTION' ORDER BY d.ownership_revision",
    )
    .bind(HOUSE)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(dispositions, [(3, false, false), (1, true, true)]);
    Ok(())
}

mod hex {
    pub fn encode(bytes: [u8; 16]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
