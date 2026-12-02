use super::{DurabilityError, Tx, uuid_text};
use crate::durability::DurabilityRoot;
use crate::durability::admission_authority_guards::{AdmissionGuardStore, Reader, read_scope};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
};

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
        "SELECT game_character_service_has_house($1::uuid)
         OR EXISTS (SELECT 1 FROM game_house_properties WHERE owner_character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_house_bids WHERE character_id=$1::uuid AND state=1)",
    )
    .bind(character)
    .fetch_one(&mut **tx)
    .await?;
    if housing {
        return Ok(Some("CHAR_CMD_HOUSING_NOT_PREPARED"));
    }
    let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_guild_members WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_account_guild_leadership WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_market_offers WHERE world_id=$2::uuid AND character_id=$1::uuid AND (state=1 OR held_credit_gold>0))
         OR EXISTS (SELECT 1 FROM game_coin_market_offers WHERE character_id=$1::uuid AND state IN (0,1,2))
         OR EXISTS (SELECT 1 FROM game_item_container_slots WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_character_equipment_slots WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_item_character_depot_locations WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_item_character_inbox_locations WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_character_stash_balances WHERE character_id=$1::uuid AND quantity>0)
         OR EXISTS (SELECT 1 FROM game_character_pending_arrivals WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_character_pending_respawns WHERE character_id=$1::uuid)
         OR EXISTS (SELECT 1 FROM game_mail_operations m JOIN game_mail_outbox o USING(mail_id)
                    WHERE (m.sender_character_id=$1::uuid OR m.recipient_character_id=$1::uuid) AND o.published_at IS NULL)",
    )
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
            FROM game_character_service_changes
            WHERE character_id=$1::uuid AND purpose='WORLD_TRANSFER'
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

// Reference types are Optional (1), Open (2) and Hardcore (3) here. The owner
// permits both Optional/Open directions. Only Hardcore may enter Hardcore.
fn world_types_allow(source: i16, target: i16) -> bool {
    target != 3 || source == 3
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
            (1, [true, true, false]),
            (2, [true, true, false]),
            (3, [true, true, true]),
        ] {
            for (target, allowed) in [1, 2, 3].into_iter().zip(targets) {
                assert_eq!(
                    world_types_allow(source, target),
                    allowed,
                    "{source} -> {target}"
                );
            }
        }
    }
}
