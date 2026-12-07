use oteryn_admin_contracts::{
    ErrorCode as E, ItemCorrectionCandidate, ItemCorrectionLookup, Target, digest,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

fn uuid(value: &str) -> Result<Uuid, E> {
    Uuid::parse_str(value)
        .ok()
        .filter(|uuid| {
            uuid.get_version_num() == 7
                && (uuid.as_bytes()[8] & 0xc0) == 0x80
                && uuid.to_string() == value
        })
        .ok_or(E::AdmInvalidParams)
}

pub(super) async fn read(
    tx: &mut PgConnection,
    config: &super::Config,
    policy: &super::Policy,
    target: &Target,
    lookup: ItemCorrectionLookup,
) -> Result<ItemCorrectionCandidate, E> {
    uuid(super::required(&target.account_ref)?)?;
    uuid(super::required(&target.character_id)?)?;
    let world = super::required(&target.world_id)?;
    uuid(world)?;
    let (kind, operation, id) = match lookup {
        ItemCorrectionLookup::Compensation { loss_id } => (
            "compensation",
            oteryn_admin_contracts::COMPENSATE_OPERATION,
            uuid(&loss_id)?,
        ),
        ItemCorrectionLookup::Confiscation { item_instance_id } => (
            "confiscation",
            oteryn_admin_contracts::CONFISCATE_OPERATION,
            uuid(&item_instance_id)?,
        ),
    };
    if config.environment_trust.is_none()
        || !policy
            .operations
            .get(operation)
            .is_some_and(|rule| rule.worlds.iter().any(|allowed| allowed == world))
    {
        return Err(E::AdmForbidden);
    }
    let mut result: Value = sqlx::query_scalar("SELECT game_admin_read_item_candidate($1,$2,$3)")
        .bind(Json(target))
        .bind(kind)
        .bind(id)
        .fetch_one(tx)
        .await
        .map_err(super::db_error)?;
    if let Some(error) = result.get_mut("error") {
        return Err(serde_json::from_value(error.take()).map_err(|_| E::AdmInternal)?);
    }
    if let Some(input) = result
        .as_object_mut()
        .and_then(|row| row.remove("inventory_revision_input"))
    {
        result["candidate"]["expected_inventory_revision"] =
            json!(digest(&input).map_err(|_| E::AdmInternal)?);
    }
    serde_json::from_value(result).map_err(|_| E::AdmInternal)
}
