use super::DeliveryIdentity;
use super::codec::uuid_string;
use sqlx::{Postgres, Transaction};

// Crystal blessing IDs, bound to the existing Game death/NPC catalogue keys.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "'de: 'static"))]
struct BlessingOrder {
    keys: [&'static str; 8],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static BLESSINGS: std::sync::LazyLock<BlessingOrder> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/services/blessings/store-order.json"
    ))
    .expect("invalid services/blessings/store-order.json")
});

#[test]
fn loads_blessings() {
    assert!(
        BLESSINGS
            .keys
            .iter()
            .all(|key| key.starts_with("oteryn:blessing."))
    );
}

pub(super) fn keys(id: Option<u8>) -> Option<&'static [&'static str]> {
    match id {
        None => Some(&BLESSINGS.keys),
        Some(id) => {
            let index = usize::from(id.checked_sub(1)?);
            BLESSINGS.keys.get(index..=index)
        }
    }
}

pub(super) async fn can_reserve(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    keys: &[&str],
    count: i16,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS(
             SELECT 1 FROM game_character_blessings b
             LEFT JOIN game_character_blessing_extra_charges e USING(character_id,blessing_key)
             WHERE b.character_id=encode($1,'hex')::uuid AND b.blessing_key=ANY($2)
               AND 1+coalesce(e.remaining,0)+$3>5)",
    )
    .bind(character.as_slice())
    .bind(keys)
    .bind(count)
    .fetch_one(&mut **tx)
    .await
}

pub(super) async fn grant(
    tx: &mut Transaction<'_, Postgres>,
    identity: &DeliveryIdentity,
    operation: [u8; 16],
    keys: &[&str],
    count: i16,
) -> Result<(), sqlx::Error> {
    // Capture which keys were already held before inserting any missing base charges.
    let added: Vec<String> = sqlx::query_scalar(
        "INSERT INTO game_character_blessings(character_id,blessing_key,provenance)
         SELECT encode($1,'hex')::uuid,requested,$3 FROM unnest($2::text[]) requested
         ON CONFLICT(character_id,blessing_key) DO NOTHING RETURNING blessing_key",
    )
    .bind(identity.character_id.as_slice())
    .bind(keys)
    .bind(uuid_string(&operation))
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_blessing_extra_charges(character_id,blessing_key,remaining,grant_operation_id)
         SELECT encode($1,'hex')::uuid,requested,$4-(requested=ANY($3))::integer,encode($5,'hex')::uuid
         FROM unnest($2::text[]) requested WHERE $4>(requested=ANY($3))::integer
         ON CONFLICT(character_id,blessing_key) DO UPDATE
           SET remaining=game_character_blessing_extra_charges.remaining+EXCLUDED.remaining,
               grant_operation_id=EXCLUDED.grant_operation_id",
    )
    .bind(identity.character_id.as_slice())
    .bind(keys)
    .bind(&added)
    .bind(count)
    .bind(operation.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(in crate::durability) async fn consume_extra_charges(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
    keys: &[String],
) -> Result<(), sqlx::Error> {
    // One row carries only the charges above the base blessing.
    sqlx::query(
        "DELETE FROM game_character_blessing_extra_charges
         WHERE character_id=encode($1,'hex')::uuid AND blessing_key=ANY($2) AND remaining=1",
    )
    .bind(character.as_slice())
    .bind(keys)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE game_character_blessing_extra_charges SET remaining=remaining-1
         WHERE character_id=encode($1,'hex')::uuid AND blessing_key=ANY($2)",
    )
    .bind(character.as_slice())
    .bind(keys)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
