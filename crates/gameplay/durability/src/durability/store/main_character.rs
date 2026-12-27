//! The Store's Main Character Change: the buyer becomes the main Character of its
//! account. Every caller holds the account guard.
use sqlx::{Postgres, Transaction};

/// The main Character that the account still shows. A deleted, detached or moved one
/// no longer counts, so the free first choice is open again.
const CURRENT_MAIN: &str = "EXISTS (SELECT 1 FROM game_character_roots main
     WHERE main.character_id=p.main_character AND main.account_id=p.account_id
       AND main.lifecycle=1 AND NOT game_account_closure_detached(main.character_id))";

pub(super) async fn is_main(
    tx: &mut Transaction<'_, Postgres>,
    account: &[u8; 16],
    character: &[u8; 16],
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_account_social_profiles
         WHERE account_id=encode($1,'hex')::uuid AND main_character=encode($2,'hex')::uuid)",
    )
    .bind(account.as_slice())
    .bind(character.as_slice())
    .fetch_one(&mut **tx)
    .await
}

pub(super) async fn set(
    tx: &mut Transaction<'_, Postgres>,
    account: &[u8; 16],
    character: &[u8; 16],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO game_account_social_profiles(account_id,main_character)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)
         ON CONFLICT(account_id) DO UPDATE SET main_character=EXCLUDED.main_character",
    )
    .bind(account.as_slice())
    .bind(character.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The free choice. `false` when another Character is the main one: only the Store
/// service changes it then. The profile row already exists.
pub(in crate::durability) async fn choose_first(
    tx: &mut Transaction<'_, Postgres>,
    account: &[u8],
    character: &[u8],
) -> Result<bool, sqlx::Error> {
    let chosen = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE game_account_social_profiles p SET main_character=encode($2,'hex')::uuid
         WHERE p.account_id=encode($1,'hex')::uuid
           AND (p.main_character=encode($2,'hex')::uuid OR NOT {CURRENT_MAIN})"
    )))
    .bind(account)
    .bind(character)
    .execute(&mut **tx)
    .await?;
    Ok(chosen.rows_affected() == 1)
}
