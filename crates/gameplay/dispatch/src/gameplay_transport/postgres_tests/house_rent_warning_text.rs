//! N02: the production rent tick mints Crystal's warning inscription with its Inbox letter.
use crate::bestiary_postgres_harness::{
    Harness, TestResult, WORLD, configured_admin, debug, id, runtime, scope,
};
use sqlx::Executor;

const HOUSE: &str = "oteryn:content.house.rent_warning_text";

fn hex_id(value: [u8; 16]) -> String {
    value
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat()
}

#[test]
fn house_rent_warning_letter_has_crystal_text_postgres() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result: TestResult = runtime().and_then(|runtime| runtime.block_on(async move {
                let h = Harness::create(admin, "house_rent_warning_text", true).await?;
                let world = hex_id(id(WORLD));
                let character = hex_id(id(41));
                let account: String = sqlx::query_scalar(
                    "SELECT account_id::text FROM game_character_roots \
                     WHERE character_id=encode($1,'hex')::uuid",
                )
                .bind(id(41).as_slice())
                .fetch_one(&h.pool)
                .await?;
                let mut tx = h.pool.begin().await?;
                tx.execute("SET LOCAL session_replication_role=replica").await?;
                sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until) VALUES($1::uuid,$2,'private_house',3,100,decode(repeat('01',32),'hex'),$3::uuid,$4::uuid,1,1,1,game_character_uuid_v7(),statement_timestamp()-interval '1 day')")
                    .bind(&world).bind(HOUSE).bind(&character).bind(&account).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) SELECT $1::uuid,$2,$3::uuid,1,acquisition_receipt_ref FROM game_house_properties WHERE world_id=$1::uuid AND house_key=$2")
                    .bind(&world).bind(HOUSE).bind(&character).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_house_bed_revisions(world_id,house_key,revision) VALUES($1::uuid,$2,1)")
                    .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_account_housing_slots(account_id,world_id,house_key) VALUES($1::uuid,$2::uuid,$3)")
                    .bind(&account).bind(&world).bind(HOUSE).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_house_rent_state VALUES($1::uuid,$2,0,statement_timestamp()-interval '1 day')")
                    .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
                tx.commit().await?;

                {
                    let seal = h.recovery.seal_current().map_err(debug)?;
                    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                    assert!(h.root.advance_house_rent(&authority, &h.node, scope()?, 1).await?);
                }
                let text: String = sqlx::query_scalar(
                    "SELECT t.text FROM game_house_rent_inbox_letters r \
                     JOIN game_item_texts t ON t.item_instance_id=r.letter_id \
                     JOIN game_item_character_inbox_locations l \
                       ON l.item_instance_id=r.letter_id AND l.world_id=r.world_id \
                          AND l.character_id=r.owner_character_id \
                     WHERE r.world_id=$1::uuid AND r.house_key=$2 AND r.warning=1",
                )
                .bind(&world)
                .bind(HOUSE)
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    text,
                    format!(
                        "Warning!\nThe rent of 100 gold for your house \"{HOUSE}\" is payable. Have it available within 7 days, or you will lose this house."
                    )
                );
                h.cleanup().await?;
                Ok(())
            }));
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "house rent warning text PG worker panicked")??;
    Ok(())
}
