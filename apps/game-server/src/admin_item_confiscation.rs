//! Inventory and Item Custody owner for GPO-9 confiscation.

use oteryn_admin_contracts::{
    CONFISCATE_OPERATION, CONFISCATE_PERMISSION, CONFISCATE_VERSION, CONTRACT,
    ConfiscationCandidate, ConfiscationParams, ConfiscationPreview, ConfiscationRefusal as C,
    ConfiscationSource, Effect, ErrorCode as E, Kind, MAX_FUTURE_ISSUE_SECONDS, Preview, Request,
    RiskClass, Target, digest,
};
use serde::Serialize;
use sqlx::{Acquire, PgConnection, Postgres, types::Uuid};
use std::time::Duration;

#[path = "admin_item_confiscation_effect.rs"]
mod effect;
pub use effect::{ConfiscationEffect, dispatch_confiscation};

const MAX_DIRECT_ENTRIES: i64 = 256;

#[derive(Default)]
pub struct ConfiscationPreviewPolicy {
    pub enabled_worlds: Vec<Uuid>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PreviewFailure {
    NotIssued(E),
    CustodyRefusal(C),
    ReadFailed,
}

impl From<sqlx::Error> for PreviewFailure {
    fn from(_: sqlx::Error) -> Self {
        Self::ReadFailed
    }
}

#[derive(Serialize, sqlx::FromRow)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct BackpackEntry {
    item: String,
    parent: String,
    ordinal: String,
    placement_transaction: String,
    definition_family: String,
    definition_key: String,
    definition_revision: String,
    provenance: String,
    quantity: i64,
    revision: String,
    lifecycle: i16,
    has_children: bool,
}

#[derive(sqlx::FromRow)]
struct Owner {
    character_revision: String,
    backpack: Option<String>,
    backpack_placement: Option<String>,
    backpack_revision: Option<String>,
    lease_generation: Option<String>,
    in_session: bool,
}

/// Resolves one coherent Game snapshot for a signature-verified, scoped ADM
/// dry run. The GPO-0 dispatcher owns authentication and live staff scope.
/// The node can pass its checked-out runtime connection as the snapshot source.
pub async fn preview_confiscation<'a>(
    source: impl Acquire<'a, Database = Postgres>,
    policy: &ConfiscationPreviewPolicy,
    request: &Request,
) -> Result<ConfiscationPreview, PreviewFailure> {
    if request.contract != CONTRACT
        || request.operation != CONFISCATE_OPERATION
        || request.operation_version != CONFISCATE_VERSION
        || request.kind != Kind::Command
        || !request.dry_run
    {
        return Err(PreviewFailure::NotIssued(E::AdmUnknownOperation));
    }
    let account = required_uuid(request.target.account_ref.as_deref())?;
    let character = required_uuid(request.target.character_id.as_deref())?;
    let world = required_uuid(request.target.world_id.as_deref())?;
    if request.target.node_id.is_some() {
        return Err(PreviewFailure::NotIssued(E::AdmInvalidParams));
    }
    if !policy.enabled_worlds.contains(&world) {
        return Err(PreviewFailure::NotIssued(E::AdmUnknownOperation));
    }
    let params = confiscation_preview_params(request)?;
    let item = required_uuid(Some(&params.item_instance_id))?;
    required_uuid(Some(&params.provenance_ref))?;
    required_uuid(Some(&params.line_id))?;

    tokio::time::timeout(
        Duration::from_secs(3),
        preview_snapshot(source, request, (account, character, world), params, item),
    )
    .await
    .map_err(|_| PreviewFailure::ReadFailed)?
}

fn confiscation_preview_params(request: &Request) -> Result<ConfiscationParams, PreviewFailure> {
    if request.actor.permission != CONFISCATE_PERMISSION {
        return Err(PreviewFailure::NotIssued(E::AdmForbidden));
    }
    if request.risk_class != RiskClass::R4 {
        return Err(PreviewFailure::NotIssued(E::AdmRiskClassMismatch));
    }
    if request.reason.as_ref().is_none_or(|reason| {
        reason.code.trim().is_empty()
            || reason.text.trim().is_empty()
            || reason
                .ticket_ref
                .as_deref()
                .is_none_or(|ticket| ticket.trim().is_empty())
    }) || request.actor.step_up_at.is_none()
        || !request.approvals.is_empty()
        || !request.dry_run
    {
        return Err(PreviewFailure::NotIssued(E::AdmControlMissing));
    }
    let params = ConfiscationParams::decode(&request.params).map_err(PreviewFailure::NotIssued)?;
    if params.preview_digest.is_some() {
        return Err(PreviewFailure::NotIssued(E::AdmControlMissing));
    }
    Ok(params)
}

pub(crate) async fn preview_node_confiscation(
    tx: &mut PgConnection,
    request: &Request,
) -> Result<ConfiscationPreview, PreviewFailure> {
    if request.target.node_id.is_some() {
        return Err(PreviewFailure::NotIssued(E::AdmInvalidParams));
    }
    let params = confiscation_preview_params(request)?;
    let target = (
        required_uuid(request.target.account_ref.as_deref())?,
        required_uuid(request.target.character_id.as_deref())?,
        required_uuid(request.target.world_id.as_deref())?,
    );
    let item = required_uuid(Some(&params.item_instance_id))?;
    required_uuid(Some(&params.provenance_ref))?;
    required_uuid(Some(&params.line_id))?;
    check_window(tx, request).await?;
    authorize_item_effect(tx, request).await?;
    inspect_backpack(tx, request, target, params, item).await
}

/// Returns the current typed input revisions for the dispatcher's scoped
/// Inventory read. The dispatcher owns authentication and permission checks.
pub async fn read_confiscation_candidate<'a>(
    source: impl Acquire<'a, Database = Postgres>,
    policy: &ConfiscationPreviewPolicy,
    target: &Target,
    item_instance_id: &str,
) -> Result<ConfiscationCandidate, PreviewFailure> {
    let account = required_uuid(target.account_ref.as_deref())?;
    let character = required_uuid(target.character_id.as_deref())?;
    let world = required_uuid(target.world_id.as_deref())?;
    if target.node_id.is_some() || !policy.enabled_worlds.contains(&world) {
        return Err(PreviewFailure::NotIssued(E::AdmUnknownOperation));
    }
    let item = required_uuid(Some(item_instance_id))?;
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut tx = source.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let (owner, entries) = load_backpack(&mut tx, (account, character, world), item).await?;
        let entry = entries
            .iter()
            .find(|entry| {
                entry.item == item_instance_id && entry.lifecycle == 1 && !entry.has_children
            })
            .ok_or(PreviewFailure::CustodyRefusal(C::ItemCustodyMismatch))?;
        let quantity = u32::try_from(entry.quantity)
            .ok()
            .filter(|quantity| {
                (1..=oteryn_admin_contracts::CONFISCATE_MAX_QUANTITY).contains(quantity)
            })
            .ok_or(PreviewFailure::NotIssued(E::AdmLimitExceeded))?;
        let candidate = ConfiscationCandidate {
            item_instance_id: entry.item.clone(),
            custody_location: ConfiscationSource::CharacterBackpack,
            item_definition_key: entry.definition_key.clone(),
            definition_revision: entry.definition_revision.clone(),
            quantity,
            provenance_ref: entry.provenance.clone(),
            expected_inventory_revision: inventory_revision(target, &owner, &entries)?,
            expected_custody_revision: entry.revision.clone(),
        };
        tx.rollback().await?;
        Ok(candidate)
    })
    .await
    .map_err(|_| PreviewFailure::ReadFailed)?
}

async fn preview_snapshot<'a>(
    source: impl Acquire<'a, Database = Postgres>,
    request: &Request,
    target: (Uuid, Uuid, Uuid),
    params: ConfiscationParams,
    item: Uuid,
) -> Result<ConfiscationPreview, PreviewFailure> {
    let mut tx = source.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    check_window(&mut tx, request).await?;
    let result = inspect_backpack(&mut tx, request, target, params, item).await;
    check_window(&mut tx, request).await?;
    tx.rollback().await?;
    result
}

/// Check current grants on the signed target and hold the revocation fence
/// through the operator's outer transaction.
pub(super) async fn authorize_item_effect(
    tx: &mut PgConnection,
    request: &Request,
) -> Result<(), PreviewFailure> {
    use oteryn_gameplay_durability::admin_effects::{AuthorityError, authorize_effect};

    let command = serde_json::to_value(request).map_err(|_| PreviewFailure::ReadFailed)?;
    let target = serde_json::to_value(&request.target).map_err(|_| PreviewFailure::ReadFailed)?;
    authorize_effect(tx, &command, &[target])
        .await
        .map_err(|error| match error {
            AuthorityError::Forbidden => PreviewFailure::NotIssued(E::AdmForbidden),
            AuthorityError::Expired => PreviewFailure::NotIssued(E::AdmExpired),
            AuthorityError::Database(error) => error.into(),
        })
}

pub(super) async fn authorize_item_delivery(
    tx: &mut PgConnection,
    request: &Request,
    agent: &str,
    operation: &str,
    permission: &str,
) -> Result<(String, String), PreviewFailure> {
    let (status, issuer, binding): (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT status,issuer,intent_digest FROM game_admin_item_delivery_context($1,$2,$3,$4)",
    )
    .bind(sqlx::types::Json(request))
    .bind(agent)
    .bind(operation)
    .bind(permission)
    .fetch_one(tx)
    .await?;
    if status == "authorized" {
        return issuer.zip(binding).ok_or(PreviewFailure::ReadFailed);
    }
    let code = serde_json::from_value(serde_json::Value::String(status))
        .map_err(|_| PreviewFailure::ReadFailed)?;
    Err(PreviewFailure::NotIssued(code))
}

pub(super) fn required_uuid(value: Option<&str>) -> Result<Uuid, PreviewFailure> {
    value
        .and_then(|value| {
            let id = Uuid::parse_str(value).ok()?;
            (id.get_version_num() == 7
                && (id.as_bytes()[8] & 0xc0) == 0x80
                && id.hyphenated().to_string() == value)
                .then_some(id)
        })
        .ok_or(PreviewFailure::NotIssued(E::AdmInvalidParams))
}

pub(super) async fn check_window(
    tx: &mut PgConnection,
    request: &Request,
) -> Result<(), PreviewFailure> {
    let (in_window, fresh_step_up): (bool, bool) = sqlx::query_as(
        "SELECT now + $4::int * interval '1 second' >= $1::text::timestamptz AND now < $2::text::timestamptz,
                $3::text::timestamptz <= $1::text::timestamptz
                AND $3::text::timestamptz > now - interval '5 minutes'
           FROM (SELECT clock_timestamp() AS now) time_check",
    )
    .bind(&request.issued_at)
    .bind(&request.expires_at)
    .bind(&request.actor.step_up_at)
    .bind(MAX_FUTURE_ISSUE_SECONDS)
    .fetch_one(tx)
    .await?;
    if !in_window {
        return Err(PreviewFailure::NotIssued(E::AdmExpired));
    }
    if !fresh_step_up {
        return Err(PreviewFailure::NotIssued(E::AdmControlMissing));
    }
    Ok(())
}

async fn inspect_backpack(
    tx: &mut PgConnection,
    request: &Request,
    (account, character, world): (Uuid, Uuid, Uuid),
    params: ConfiscationParams,
    item: Uuid,
) -> Result<ConfiscationPreview, PreviewFailure> {
    let (owner, entries) = load_backpack(tx, (account, character, world), item).await?;
    plan_confiscation(request, character, params, &owner, &entries)
}

async fn load_backpack(
    tx: &mut PgConnection,
    (account, character, world): (Uuid, Uuid, Uuid),
    item: Uuid,
) -> Result<(Owner, Vec<BackpackEntry>), PreviewFailure> {
    let owner: Owner = sqlx::query_as(
        "SELECT r.character_revision::text AS character_revision,
                b.item_instance_id::text AS backpack,
                b.placed_transaction_id::text AS backpack_placement,
                bi.state_revision::text AS backpack_revision,
                g.lease_generation::text AS lease_generation,
                (g.holder_game_session_id IS NOT NULL OR EXISTS (
                    SELECT 1 FROM game_durability_reconnect_sessions s
                     WHERE s.character_id=r.character_id AND s.session_state IN (1,2)
                )) AS in_session
           FROM game_character_roots r
           LEFT JOIN game_durability_admission_character_guards g USING(character_id,account_id,world_id)
           LEFT JOIN game_item_container_slots b USING(character_id,world_id)
           LEFT JOIN game_item_instances bi ON bi.item_instance_id=b.item_instance_id
                                            AND bi.world_id=b.world_id AND bi.lifecycle=1
          WHERE r.character_id=$1 AND r.account_id=$2 AND r.world_id=$3 AND r.lifecycle=1",
    )
    .bind(character)
    .bind(account)
    .bind(world)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PreviewFailure::NotIssued(E::AdmTargetNotFound))?;
    let escrowed: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_bazaar_item_locations l
              JOIN game_bazaar_escrows e USING (escrow_id)
             WHERE l.item_instance_id=$1 AND e.seller_character_id=$2
               AND e.seller_account_id=$3 AND e.world_id=$4
        )",
    )
    .bind(item)
    .bind(character)
    .bind(account)
    .bind(world)
    .fetch_one(&mut *tx)
    .await?;
    if escrowed {
        return Err(PreviewFailure::CustodyRefusal(C::ItemHeldInEscrow));
    }
    if owner.in_session || owner.lease_generation.is_none() {
        return Err(PreviewFailure::NotIssued(E::AdmPreconditionFailed));
    }
    if owner.backpack_revision.is_none() {
        return Err(PreviewFailure::CustodyRefusal(C::ItemCustodyMismatch));
    }
    let entries: Vec<BackpackEntry> = sqlx::query_as(
        "SELECT i.item_instance_id::text AS item, e.parent_item_instance_id::text AS parent,
                e.placement_ordinal::text AS ordinal,
                e.placed_transaction_id::text AS placement_transaction,
                i.definition_family, i.definition_production_key AS definition_key,
                i.definition_revision_ref AS definition_revision,
                i.minted_transaction_id::text AS provenance, i.quantity,
                i.state_revision::text AS revision, i.lifecycle,
                (EXISTS (SELECT 1 FROM game_item_nested_entries n
                          WHERE n.parent_item_instance_id=i.item_instance_id)
                 OR EXISTS (SELECT 1 FROM game_item_container_entries child
                             WHERE child.parent_item_instance_id=i.item_instance_id)
                 OR EXISTS (SELECT 1 FROM game_item_corpse_container_entries child
                             WHERE child.parent_item_instance_id=i.item_instance_id)) AS has_children
           FROM game_item_container_entries e
           JOIN game_item_container_slots b
             ON b.character_id=e.character_id AND b.item_instance_id=e.parent_item_instance_id
            AND b.world_id=e.world_id
           JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id AND i.world_id=e.world_id
          WHERE e.character_id=$1 AND e.world_id=$2
          ORDER BY e.placement_ordinal LIMIT $3",
    )
    .bind(character)
    .bind(world)
    .bind(MAX_DIRECT_ENTRIES + 1)
    .fetch_all(&mut *tx)
    .await?;
    if entries.len() > MAX_DIRECT_ENTRIES as usize {
        return Err(PreviewFailure::NotIssued(E::AdmLimitExceeded));
    }
    Ok((owner, entries))
}

fn inventory_revision(
    target: &Target,
    owner: &Owner,
    entries: &[BackpackEntry],
) -> Result<String, PreviewFailure> {
    digest(&(
        "character.item.backpack.revision.v1",
        target,
        &owner.character_revision,
        &owner.backpack,
        &owner.backpack_placement,
        &owner.backpack_revision,
        entries,
    ))
    .map_err(|_| PreviewFailure::ReadFailed)
}

fn plan_confiscation(
    request: &Request,
    character: Uuid,
    params: ConfiscationParams,
    owner: &Owner,
    entries: &[BackpackEntry],
) -> Result<ConfiscationPreview, PreviewFailure> {
    let entry = entries
        .iter()
        .find(|entry| entry.item == params.item_instance_id && entry.lifecycle == 1)
        .ok_or(PreviewFailure::CustodyRefusal(C::ItemCustodyMismatch))?;
    let revision = inventory_revision(&request.target, owner, entries)?;
    if revision != params.expected_inventory_revision
        || entry.revision != params.expected_custody_revision
    {
        return Err(PreviewFailure::NotIssued(E::AdmPreviewStale));
    }
    if entry.definition_key != params.item_definition_key
        || entry.definition_revision != params.definition_revision
        || !matches!(entry.definition_family.as_str(), "Item" | "item")
    {
        return Err(PreviewFailure::CustodyRefusal(C::InvalidItemDefinition));
    }
    if entry.provenance != params.provenance_ref {
        return Err(PreviewFailure::CustodyRefusal(C::ProvenanceUnverified));
    }
    if entry.has_children || entry.quantity != i64::from(params.quantity) {
        return Err(PreviewFailure::CustodyRefusal(C::ItemCustodyMismatch));
    }
    let effects = vec![
        Effect {
            aggregate: "character_backpack".into(),
            id: character.to_string(),
            before_revision: Some(revision.clone()),
            after_revision: None,
        },
        Effect {
            aggregate: "item_custody".into(),
            id: entry.item.clone(),
            before_revision: Some(entry.revision.clone()),
            after_revision: None,
        },
    ];
    let preview_digest = digest(&(
        CONFISCATE_OPERATION,
        CONFISCATE_VERSION,
        &request.actor.admin_id,
        &request.target,
        &request.reason,
        &params,
        &owner.lease_generation,
        entry,
        &effects,
    ))
    .map_err(|_| PreviewFailure::ReadFailed)?;
    Ok(ConfiscationPreview {
        item_instance_id: params.item_instance_id,
        item_definition_key: params.item_definition_key,
        definition_revision: params.definition_revision,
        quantity: params.quantity,
        provenance_ref: params.provenance_ref,
        line_id: params.line_id,
        custody_location: params.custody_location,
        parent_item_instance_id: entry.parent.clone(),
        placement_ordinal: entry.ordinal.clone(),
        inventory_revision: revision,
        custody_revision: entry.revision.clone(),
        preview: Preview {
            effects,
            digest: preview_digest,
        },
    })
}

#[cfg(test)]
#[path = "admin_item_confiscation_fixture_tests.rs"]
mod tests;
