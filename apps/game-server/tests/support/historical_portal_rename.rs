//! Seed a pre-activation-gate commit through the real history and projection triggers.

use oteryn_gameplay_native_admission_source::character_services_v2::{
    CharacterCommandIntentV2, PublishCharacterCommandReceiptV2,
};
use serde_json::{Value, json};

pub async fn seed(
    pool: &sqlx::PgPool,
    raw: &[u8],
    now: i64,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let intent = CharacterCommandIntentV2::decode(raw).map_err(|error| format!("{error:?}"))?;
    let field = |name| intent.field(name).and_then(Value::as_str).ok_or(name);
    let character = field("character_id")?;
    let account = field("account_id")?;
    let operation = field("operation_id")?;
    let requested = field("requested_name")?;
    let mut tx = pool.begin().await?;
    let previous: String = sqlx::query_scalar(
        "INSERT INTO game_character_service_changes
            (character_id,operation_id,purpose,old_revision,new_revision,old_name,new_name,
             old_lifecycle,new_lifecycle,occurred_at)
         SELECT character_id,$2::uuid,'RENAME',character_revision,character_revision+1,name,$3,1,1,$4
         FROM game_character_roots WHERE character_id=$1::uuid AND account_id=$5::uuid
           AND character_revision=$6::numeric AND lifecycle=1
         RETURNING old_name",
    )
    .bind(character)
    .bind(operation)
    .bind(requested)
    .bind(now)
    .bind(account)
    .bind(field("expected_character_revision")?)
    .fetch_one(&mut *tx)
    .await?;
    let revision: String = sqlx::query_scalar(
        "UPDATE game_character_roots SET name=$2,character_revision=character_revision+1
         WHERE character_id=$1::uuid RETURNING character_revision::text",
    )
    .bind(character)
    .bind(requested)
    .fetch_one(&mut *tx)
    .await?;
    let (epoch, projection): (String, String) = sqlx::query_as(
        "SELECT projection_epoch::text,projection_revision::text
         FROM game_character_service_outbox WHERE account_id=$1::uuid AND character_id=$2::uuid",
    )
    .bind(account)
    .bind(character)
    .fetch_one(&mut *tx)
    .await?;
    let receipt = PublishCharacterCommandReceiptV2::from_fields(
        [
            ("contract_version", json!(2)),
            ("operation", json!("PublishCharacterCommandReceiptV2")),
            (
                "source_authority",
                json!("oteryn:character-authority:primary"),
            ),
            ("command", json!("RenameCharacter")),
            ("operation_id", json!(operation)),
            ("outcome", json!("COMMITTED")),
            ("result_code", json!("CHAR_CMD_OK")),
            ("character_id", json!(character)),
            ("account_id", json!(account)),
            ("character_revision", json!(revision)),
            ("projection_epoch", json!(epoch)),
            ("projection_revision", json!(projection)),
            ("previous_name", json!(previous)),
            ("name", json!(requested)),
            ("recovery_generation", json!("1")),
            ("decided_at", json!(now.to_string())),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect(),
    )
    .and_then(|value| value.encode())
    .map_err(|error| format!("{error:?}"))?;
    sqlx::query(
        "INSERT INTO game_character_service_receipts
            (operation_id,command,variant,source_revision,intent,receipt,result_code,
             recovery_generation,decided_at)
         VALUES ($1::uuid,'RenameCharacter','PLATFORM_USER_RENAME',$2::numeric,$3,$4,'CHAR_CMD_OK',1,$5)",
    )
    .bind(operation)
    .bind(field("source_revision")?)
    .bind(raw)
    .bind(&receipt)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(receipt)
}
