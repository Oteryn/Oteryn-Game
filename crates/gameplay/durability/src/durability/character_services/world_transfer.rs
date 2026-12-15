use super::{Change, DurabilityError, Tx, uuid_text};
use crate::durability::DurabilityRoot;
use crate::durability::admission_authority_guards::{AdmissionGuardStore, Reader, read_scope};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
};

pub(super) const HOUSING_OBLIGATIONS: &str =
    "EXISTS (SELECT 1 FROM game_house_properties WHERE owner_character_id=subject.character_id)
     OR EXISTS (SELECT 1 FROM game_house_bids WHERE character_id=subject.character_id AND state=1)";

// These purchases need delivery under the Character's original World and lifecycle.
pub(super) const UNFINISHED_PREY_OR_CHARM: &str = "EXISTS (
             SELECT 1 FROM game_prey_expansion_purchases p WHERE p.character_id=subject.character_id
             AND CASE WHEN p.slot_account_id IS NULL THEN NOT EXISTS (
                 SELECT 1 FROM game_character_prey_expansions e WHERE e.character_id=p.character_id
             ) ELSE NOT EXISTS (
                 SELECT 1 FROM store_delivery_receipts r
                 WHERE r.purchase_request_id=p.purchase_id AND r.character_id=p.character_id
                   AND r.entitlement_key='permanent-prey-slot'
             ) END
         )
         OR EXISTS (
             SELECT 1 FROM game_charm_expansion_purchases p WHERE p.character_id=subject.character_id
             AND NOT EXISTS (
                 SELECT 1 FROM store_delivery_receipts r
                 WHERE r.purchase_request_id=p.purchase_id AND r.character_id=p.character_id
                   AND r.entitlement_key='charm-expansion'
             )
         )";

pub(super) async fn refusal(
    root: &DurabilityRoot,
    tx: &mut Tx<'_>,
    character: &str,
    from: &str,
    target: &str,
    now: i64,
) -> Result<Option<&'static str>, DurabilityError> {
    // Admission relations, the account portfolio, and the exact Character root
    // are already locked, matching the gameplay writers' ownership fence.
    let housing: bool = sqlx::query_scalar(
        sqlx::AssertSqlSafe(format!("SELECT game_character_service_has_house(subject.character_id)
                   OR {HOUSING_OBLIGATIONS} FROM (VALUES($1::uuid)) AS subject(character_id)")),
    )
    .bind(character)
    .fetch_one(&mut **tx)
    .await?;
    if housing {
        return Ok(Some("CHAR_CMD_HOUSING_NOT_PREPARED"));
    }
    // Pending character services and expansion purchases need their original World-bound delivery.
    let blocked: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM game_guild_members WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_account_guild_leadership WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_market_offers WHERE world_id=$2::uuid AND character_id=$1::uuid AND (state=1 OR held_credit_gold>0))
         OR EXISTS (SELECT 1 FROM game_coin_market_offers WHERE character_id=$1::uuid AND state IN (0,1,2))
         OR EXISTS (SELECT 1 FROM game_item_container_slots WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_character_equipment_slots WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_item_character_depot_locations WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_item_character_inbox_locations WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_character_stash_balances WHERE character_id=$1::uuid AND quantity>0)
         OR EXISTS (
             SELECT 1 FROM game_store_character_service_reservations
             WHERE character_id=$1::uuid AND state=1
         )
         OR {UNFINISHED_PREY_OR_CHARM}
         OR EXISTS (
             SELECT 1 FROM game_bazaar_escrows WHERE seller_character_id=$1::uuid
               AND world_id=$2::uuid AND state IN ('ESCROWED','INVALID')
         )
         OR EXISTS (
             SELECT 1 FROM game_character_roots r WHERE r.character_id = $1::uuid AND (
                 game_platform_enforcement_jail_active(r.character_id, r.account_id, game_platform_enforcement_now_ms())
                 OR EXISTS (SELECT FROM game_platform_enforcement_jail_releases j
                            WHERE j.character_id = r.character_id AND j.account_id = r.account_id)
             )
         )
         OR EXISTS (SELECT 1 FROM game_character_pending_channel_placements WHERE character_id=$1::uuid)
         OR EXISTS (
             SELECT 1 FROM game_character_roots r WHERE r.character_id = $1::uuid AND (
                 game_platform_enforcement_jail_active(r.character_id, r.account_id, game_platform_enforcement_now_ms())
                 OR EXISTS (SELECT FROM game_platform_enforcement_jail_releases j
                            WHERE j.character_id = r.character_id AND j.account_id = r.account_id)
             )
         )
         OR EXISTS (SELECT 1 FROM game_character_pending_arrivals WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_character_pending_respawns WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_mail_operations m JOIN game_mail_outbox o USING(mail_id)
                    WHERE (m.sender_character_id=$1::uuid OR m.recipient_character_id=$1::uuid) AND o.published_at IS NULL)
         FROM (VALUES($1::uuid)) AS subject(character_id)",
    )))
    .bind(character)
    .bind(from)
    .fetch_one(&mut **tx)
    .await?;
    // The item owner has no cross-World custody transition. Keep items
    // reachable in their source World until that transition exists.
    if blocked {
        return Ok(Some("CHAR_CMD_CHARACTER_NOT_TRANSFERABLE"));
    }

    let cooling_down: bool = sqlx::query_scalar(
        "SELECT coalesce((
            SELECT (to_timestamp($2::bigint) AT TIME ZONE 'UTC') <
                   (to_timestamp(occurred_at) AT TIME ZONE 'UTC') + interval '6 months'
            FROM game_character_world_transfers
            WHERE character_id=$1::uuid
            ORDER BY new_revision DESC LIMIT 1
         ), false)",
    )
    .bind(character)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    if cooling_down {
        return Ok(Some("CHAR_CMD_CHARACTER_NOT_TRANSFERABLE"));
    }

    let guards = AdmissionGuardStore::from_root(root.clone());
    let Some(target_type) = world_type(&guards, tx, target, true).await? else {
        return Ok(Some("CHAR_CMD_WORLD_NOT_ACCEPTED"));
    };
    let source_type = world_type(&guards, tx, from, false)
        .await?
        .ok_or(DurabilityError::Unavailable)?;
    if !world_types_allow(source_type, target_type) {
        return Ok(Some("CHAR_CMD_WORLD_NOT_ACCEPTED"));
    }
    Ok(None)
}

// Optional (1), Open (2), Hardcore (3), Retro Open (4), Retro Hardcore (5).
// The wiki pairs Open with Retro Open and Hardcore with Retro Hardcore.
// The owner permits Optional to enter the Open pair as well.
// https://www.tibiawiki.com.br/wiki/Character_World_Transfer
fn world_types_allow(source: i16, target: i16) -> bool {
    match source {
        1 | 2 | 4 => matches!(target, 1 | 2 | 4),
        3 | 5 => matches!(target, 1..=5),
        _ => false,
    }
}

pub(super) async fn commit(
    tx: &mut Tx<'_>,
    change: &Change<'_>,
    (from, target): (&str, &str),
    admin_placement: bool,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_character_world_transfers
         (character_id,operation_id,old_revision,new_revision,from_world_id,to_world_id,occurred_at,
          purpose,old_name,new_name,old_lifecycle,new_lifecycle,admin_placement)
         VALUES($1::uuid,$2::uuid,$3::numeric,$3::numeric+1,$4::uuid,$5::uuid,$6,'WORLD_TRANSFER',$7,$7,1,1,$8)",
    )
    .bind(change.character)
    .bind(change.operation)
    .bind(change.revision)
    .bind(from)
    .bind(target)
    .bind(change.now)
    .bind(change.old_name)
    .bind(admin_placement)
    .execute(&mut **tx)
    .await?;
    let updated = sqlx::query(
        "UPDATE game_character_roots SET world_id=$4::uuid,character_revision=character_revision+1
         WHERE character_id=$1::uuid AND character_revision=$2::numeric AND world_id=$3::uuid",
    )
    .bind(change.character)
    .bind(change.revision)
    .bind(from)
    .bind(target)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}

async fn world_type(
    guards: &AdmissionGuardStore,
    tx: &mut Tx<'_>,
    world: &str,
    require_open: bool,
) -> Result<Option<i16>, DurabilityError> {
    let mut prefix = vec![1];
    prefix.extend_from_slice(&uuid_text(world)?);
    let mut upper = prefix.clone();
    upper.extend_from_slice(&[u8::MAX; 16]);
    let scopes: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT scope_key FROM game_durability_admission_runtime_guards
         WHERE scope_key >= $1 AND scope_key <= $2
         ORDER BY scope_key LIMIT 129",
    )
    .bind(prefix)
    .bind(upper)
    .fetch_all(&mut **tx)
    .await?;
    if scopes.len() > 128 {
        return Err(DurabilityError::Unavailable);
    }
    let mut kind = None;
    for bytes in scopes {
        let mut reader = Reader::new(&bytes);
        let scope = read_scope(&mut reader)?;
        reader.finish()?;
        let guard = guards
            .load_locked(tx, &AdmissionAuthorityGuardKeyV1::Runtime(scope))
            .await?
            .ok_or(DurabilityError::InvalidStoredState)?;
        let AdmissionAuthorityGuardStateV1::Runtime {
            world_policy_revision,
            ready,
            ownership_generation,
            ..
        } = guard.state
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if require_open {
            let open: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM game_runtime_scope_assignments
                 WHERE scope_key=$1 AND state=1 AND ownership_generation=$2::numeric
                 AND game_runtime_scope_assignment_observation_valid(scope_key)
                 AND game_node_lock_current_registration(holder_node_id,holder_registration_revision)
                 FOR SHARE)
                 AND NOT EXISTS (SELECT 1 FROM game_world_reset_jobs WHERE world_id=$3::uuid AND phase='RETIRING')",
            )
            .bind(bytes)
            .bind(ownership_generation.to_string())
            .bind(world)
            .fetch_one(&mut **tx)
            .await?;
            if !ready || !open {
                continue;
            }
        }
        let policy: Option<i16> = sqlx::query_scalar(
            "SELECT world_type FROM game_spell_field_world_policies
             WHERE world_id=$1::uuid AND world_policy_revision=$2",
        )
        .bind(world)
        .bind(world_policy_revision)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(policy) = policy
            && kind
                .replace(policy)
                .is_some_and(|previous| previous != policy)
        {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    Ok(kind)
}

#[cfg(test)]
mod tests {
    use super::world_types_allow;

    #[test]
    fn standard_world_transfer_pvp_matrix() {
        for (source, targets) in [
            (1, [true, true, false, true, false]),
            (2, [true, true, false, true, false]),
            (3, [true, true, true, true, true]),
            (4, [true, true, false, true, false]),
            (5, [true, true, true, true, true]),
        ] {
            for (target, allowed) in [1, 2, 3, 4, 5].into_iter().zip(targets) {
                assert_eq!(
                    world_types_allow(source, target),
                    allowed,
                    "{source} -> {target}"
                );
            }
        }
    }
}
