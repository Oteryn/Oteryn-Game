use super::super::TestResult;
use super::super::fixture::{Harness, debug, fence, id, run};
use super::super::guild_bank_fixtures::bank_seed;

const HOUSE: &str = "oteryn:content.house.rent_boundary";

async fn age_owner(h: &Harness, age: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    // Install historical admission time using the same fixture convention as house_rent.rs.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_durability_reconnect_sessions
         SET training_created_at_us=floor(extract(epoch FROM statement_timestamp()-$2::interval)*1000000)::bigint
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(age)
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn rent_state(h: &Harness) -> TestResult<(i16, Option<Vec<u8>>, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT state,uuid_send(owner_character_id),
         (SELECT count(*) FROM game_house_rent_payments WHERE house_key=$1),
         (SELECT count(*) FROM game_house_rent_inbox_letters WHERE house_key=$1),
         (SELECT count(*) FROM game_house_dispositions WHERE house_key=$1 AND cause='EVICTION')
         FROM game_house_properties WHERE house_key=$1",
    )
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn f_s05_thirty_days_inactive_evicts_before_collecting_due_rent() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::item_look_fixtures::large_stack(|| scenario(false))
}

#[test]
fn f_s05_monthly_rent_warning_grace_expires_in_seven_days() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::item_look_fixtures::large_stack(|| scenario(true))
}

fn scenario(grace: bool) -> TestResult {
    run(async move |admin| {
        let h = Harness::create(admin, "f_s05_rent_boundary", true).await?;
        if !grace {
            bank_seed::balance(&h, id(40), id(41), 100, 100).await?;
        }
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until)
            VALUES(encode($1,'hex')::uuid,$2,'private_house',3,40,decode(repeat('01',32),'hex'),encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,1,1,encode($5,'hex')::uuid,statement_timestamp()+interval '1 day')")
            .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(id(40).as_slice()).bind(id(75).as_slice())
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
            SELECT world_id,house_key,owner_character_id,1,acquisition_receipt_ref FROM game_house_properties WHERE house_key=$1")
            .bind(HOUSE).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_housing_slots(account_id,world_id,house_key) SELECT owner_account_id,world_id,house_key FROM game_house_properties WHERE house_key=$1")
            .bind(HOUSE).execute(&mut *tx).await?;
        tx.commit().await?;

        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let scope = fence(1)?.runtime_scope;
        let owned = Some(id(41).to_vec());
        // Crystal 201189f8 config.lua.dist:447 sets the default to 30 days.
        let name = if grace {
            // Crystal 201189f8 src/map/house/house.cpp:1000-1035 warns for
            // seven days before taking title. https://tibia.fandom.com/wiki/House#Losing_a_House
            age_owner(&h, "1 day").await?;
            sqlx::query("UPDATE game_house_properties SET paid_until=statement_timestamp()-interval '7 days',revision=revision+1 WHERE house_key=$1")
                .bind(HOUSE).execute(&h.pool).await?;
            sqlx::query(
                "INSERT INTO game_house_rent_state(world_id,house_key,next_rent_at)
                SELECT world_id,house_key,paid_until FROM game_house_properties WHERE house_key=$1",
            )
            .bind(HOUSE)
            .execute(&h.pool)
            .await?;
            for warning in 1..=7_i64 {
                assert!(
                    h.root
                        .advance_house_rent(&authority, &h.node, scope, 1)
                        .await?,
                    "the rent worker should still have overdue warning {warning} after seven days"
                );
                assert_eq!(rent_state(&h).await?, (3, owned.clone(), 0, warning, 0));
            }
            assert!(
                h.root
                    .advance_house_rent(&authority, &h.node, scope, 1)
                    .await?
            );
            assert_eq!(rent_state(&h).await?, (3, owned, 0, 7, 1));
            "f_s05_monthly_rent_warning_grace_expires_in_seven_days"
        } else {
            // Crystal 201189f8 src/map/house/house.cpp:954-978 checks inactivity
            // before the paid-until gate and any withdrawal. One minute keeps the
            // pre-boundary case on the previous whole day across SQL round trips.
            age_owner(&h, "29 days 23 hours 59 minutes").await?;
            assert!(
                !h.root
                    .advance_house_rent(&authority, &h.node, scope, 1)
                    .await?
            );
            assert_eq!(rent_state(&h).await?, (3, owned.clone(), 0, 0, 0));

            // At exactly 30 days, keep sufficient funds and make the rent due.
            sqlx::query("UPDATE game_house_properties SET paid_until=statement_timestamp()-interval '1 day',revision=revision+1 WHERE house_key=$1")
            .bind(HOUSE).execute(&h.pool).await?;
            sqlx::query("UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '1 day' WHERE house_key=$1")
            .bind(HOUSE).execute(&h.pool).await?;
            age_owner(&h, "30 days").await?;
            assert!(
                h.root
                    .advance_house_rent(&authority, &h.node, scope, 1)
                    .await?
            );
            // The rent worker queues disposition; the separate mover publishes vacant title.
            assert_eq!(rent_state(&h).await?, (3, owned, 0, 0, 1));
            let balance: i64 = sqlx::query_scalar(
            "SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid",
        ).bind(id(40).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(balance, 100);
            "f_s05_thirty_days_inactive_evicts_before_collecting_due_rent"
        };
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
