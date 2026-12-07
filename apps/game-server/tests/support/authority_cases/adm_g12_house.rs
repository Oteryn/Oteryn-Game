//! House moderation reads the native disposition census and explicit item bindings.
use crate::bestiary_postgres_harness::{
    self as fixture, CHARACTER, Harness, TestResult, WORLD, id,
};
use crate::domain::CharacterId;
use crate::durability::guild_chat_fixture::historical_character;
use serde_json::Value;
use sqlx::PgConnection;

const HOUSE: &str = "oteryn:content.house.rent_test";
const RECIPIENT: u8 = 81;
const ITEM: u8 = 83;

#[test]
fn adm_g12_house_impact_uses_the_current_owner_and_bound_item_recipient() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = Harness::create(admin, "adm_g12_house", true).await?;
                    let result = exercise(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "House moderation PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    historical_character(
        &harness.pool,
        81,
        CharacterId::from_bytes(id(RECIPIENT)).map_err(fixture::debug)?,
        id(82),
        id(WORLD),
        "Bound Recipient",
    )
    .await?;
    let mut seed = harness.pool.begin().await?;
    // Load a historical House and asset. The impact reader uses the installed owner.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "WITH property AS (
           INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,
                    owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until)
           SELECT world_id,$1,'private_house',3,100,sha256('house moderation fixture'::bytea),
                  character_id,account_id,uuidv7(),statement_timestamp()
           FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid
           RETURNING *
         )
         INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,
                    ownership_revision,acquisition_receipt_ref)
         SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref
         FROM property",
    )
    .bind(HOUSE)
    .bind(id(CHARACTER).as_slice())
    .execute(&mut *seed)
    .await?;
    sqlx::query(
        "WITH item AS (
             INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                        definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
             SELECT encode($3,'hex')::uuid,world_id,'Item','fixture:rent.item','r1',1,1,uuidv7()
             FROM game_house_properties WHERE world_id=encode($1,'hex')::uuid AND house_key=$2
             RETURNING item_instance_id,world_id
         ), placement AS (
             INSERT INTO game_item_house_interior_locations
             SELECT item_instance_id,world_id,$2,decode('01','hex'),1,uuidv7() FROM item
             RETURNING *
         )
         INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,
                    reclaim_subject_character_id,placement_transaction_id,provenance_revision)
         SELECT item_instance_id,world_id,house_key,encode($4,'hex')::uuid,placed_transaction_id,1
         FROM placement",
    )
    .bind(id(WORLD).as_slice())
    .bind(HOUSE)
    .bind(id(ITEM).as_slice())
    .bind(id(CHARACTER).as_slice())
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;

    let mut db = harness.pool.acquire().await?;
    let initial = snapshot(&mut db, WORLD, 1).await?;
    assert_eq!(initial["revision"], "1");
    assert_eq!(initial["ownership_generation"], "1");
    assert_eq!(initial["item_count"], 1);
    assert_eq!(initial["bound_to_other"], 0);
    assert_eq!(snapshot(&mut db, WORLD, 1).await?, initial);

    let mut seed = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,'DAILY_REWARD')",
    )
    .bind(id(ITEM).as_slice())
    .bind(id(WORLD).as_slice())
    .bind(id(RECIPIENT).as_slice())
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;
    let bound = snapshot(&mut db, WORLD, 1).await?;
    assert_eq!(bound["item_count"], 1);
    assert_eq!(bound["bound_to_other"], 1);
    assert_ne!(bound["contents_digest"], initial["contents_digest"]);
    for (world, revision, expected) in [(WORLD, 2, "OH905"), (WORLD + 1, 1, "OH901")] {
        match snapshot(&mut db, world, revision).await {
            Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some(expected) => {}
            other => return Err(format!("expected {expected}, received {other:?}").into()),
        }
    }
    let jobs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_house_dispositions WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
    )
    .bind(id(WORLD).as_slice())
    .bind(HOUSE)
    .fetch_one(&mut *db)
    .await?;
    assert_eq!(jobs, 0);
    eprintln!("ADM_G12_HOUSE_IMPACT_PG_EXECUTED");
    Ok(())
}

async fn snapshot(db: &mut PgConnection, world: u8, revision: u8) -> Result<Value, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_house_staff_disposition_snapshot(encode($1,'hex')::uuid,$2,$3::text::numeric)",
    )
    .bind(id(world).as_slice())
    .bind(HOUSE)
    .bind(revision.to_string())
    .fetch_one(db)
    .await
}
