use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_progression::assert_item_only_fence,
    item_transfer::CurrentCharacterItemFence,
    runtime_scope_assignment::NodeIncarnationProof,
};
use super::*;

pub struct ListingOutcome {
    pub accepted: bool,
    pub changed: bool,
    pub applicants: Vec<Target>,
}

async fn online_applicants(
    tx: &mut Transaction<'_, Postgres>,
    scope: Scope,
    leader: [u8; 16],
) -> Result<Vec<Target>> {
    let rows = sqlx::query(
        "SELECT uuid_send(m.member_character_id) AS character,
                uuid_send(s.game_session_id) AS session, s.current_generation::text AS generation
         FROM game_team_finder_members m
         JOIN game_durability_admission_character_guards g ON g.character_id=m.member_character_id
         JOIN game_durability_reconnect_sessions s ON s.game_session_id=g.holder_game_session_id
         WHERE m.leader_character_id=encode($1,'hex')::uuid
           AND m.world_id=encode($2,'hex')::uuid AND m.channel_id=encode($3,'hex')::uuid
           AND s.character_id=m.member_character_id AND s.world_id=m.world_id
           AND s.runtime_scope_kind=1 AND s.runtime_scope_world_id=m.world_id
           AND s.runtime_scope_channel_id=m.channel_id AND s.session_state=2
           AND s.character_lease_generation=g.lease_generation AND g.eligible
           AND s.scope_ownership_generation=$4::text::numeric(20,0)
         ORDER BY m.member_character_id LIMIT 256",
    )
    .bind(leader.as_slice())
    .bind(scope.0.as_slice())
    .bind(scope.1.as_slice())
    .bind(scope.2.to_string())
    .fetch_all(&mut **tx)
    .await?;
    rows.iter().map(target).collect()
}

/// Retire exactly the live occurrence and let the active-listing foreign key
/// cascade its applications. The S14a template and command receipts are retained.
pub async fn deactivate_lapsed_listing_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    still_lapsed: impl FnOnce() -> bool,
) -> std::result::Result<bool, DurabilityError> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    let record = recovery
        .record_for(root)
        .map_err(|_| DurabilityError::Unavailable)?;
    assert_recovery_fence(tx, &record).await?;
    super::super::db::lock_admission_relations(tx).await?;
    if assert_item_only_fence(tx, fence, node).await?.is_err() || !still_lapsed() {
        return Ok(false);
    }
    sqlx::query(
        "DELETE FROM game_team_finder_active_listings
                 WHERE leader_character_id=encode($1,'hex')::uuid
                   AND leader_game_session_id=encode($2,'hex')::uuid
                   AND connection_generation=$3::text::numeric(20,0)
                   AND character_lease_generation=$4::text::numeric(20,0)
                   AND scope_ownership_generation=$5::text::numeric(20,0)
                   AND world_id=encode($6,'hex')::uuid AND channel_id=encode($7,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(fence.connection_generation.get().to_string())
    .bind(fence.character_lease_generation.to_string())
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(true)
}

fn listing_binding(character: [u8; 16], listing: Option<LeaderListing>) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"oteryn.team-finder.leader.v1");
    hash.update(character);
    match listing {
        Some(value) => {
            hash.update([1]);
            hash.update(encode_upsert(value).map_err(|_| reject("team finder invalid listing"))?);
        }
        None => hash.update([0]),
    }
    Ok(hash.finalize().into())
}

pub async fn read_leader_receipt(
    tx: &mut Transaction<'_, Postgres>,
    character: crate::domain::CharacterId,
    command: crate::foundation::CommandRef,
    listing: Option<LeaderListing>,
) -> Result<Option<ListingOutcome>> {
    leader_receipt(
        tx,
        character,
        command,
        listing_binding(*character.as_bytes(), listing)?,
    )
    .await
}

async fn leader_receipt(
    tx: &mut Transaction<'_, Postgres>,
    character: crate::domain::CharacterId,
    command: crate::foundation::CommandRef,
    binding: [u8; 32],
) -> Result<Option<ListingOutcome>> {
    let row = super::super::db::read_command_receipt(
        tx,
        "SELECT accepted,binding,uuid_send(leader_character_id) AS character
         FROM game_team_finder_leader_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        command,
        character,
    ).await?;
    row.map(|(matches_character, row)| {
        if !matches_character
            || row
                .try_get::<Option<Vec<u8>>, _>("binding")?
                .is_some_and(|old| old != binding)
        {
            return Err(reject("team finder leader command conflict"));
        }
        Ok(ListingOutcome {
            accepted: row.try_get("accepted")?,
            changed: false,
            applicants: Vec::new(),
        })
    })
    .transpose()
}

/// Existing commands 390/391 now change the retained template and its active
/// advertisement together. A historical replay never republishes an old ad.
pub async fn apply_leader_listing_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    listing: Option<LeaderListing>,
    current_premium: impl FnOnce() -> bool,
) -> Result<ListingOutcome> {
    let (scope, party) = owner(tx, authority).await?;
    let character = authority.character_id_bytes();
    let command = authority.command();
    let binding = listing_binding(character, listing)?;
    let identity = crate::domain::CharacterId::from_bytes(character)
        .map_err(|_| reject("team finder Character identity"))?;
    // The caller's SpellItemAuthority already holds this Character root.
    if let Some(replay) = leader_receipt(tx, identity, command, binding).await? {
        return Ok(replay);
    }
    if listing.is_some() && !current_premium() {
        return Ok(ListingOutcome {
            accepted: false,
            changed: false,
            applicants: Vec::new(),
        });
    }
    // The item fence locks the session row but also permits reconnectable
    // sessions for recovery work. Authoring requires an active controller.
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
          WHERE game_session_id=encode($1,'hex')::uuid AND session_state=2)",
    )
    .bind(authority.game_session_id().as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    if !active {
        return Err(reject("team finder active leader session"));
    }
    let (changed, applicants) = if let Some(listing) = listing {
        let (kind, first, area) = match listing.target {
            TeamTarget::Boss(id) => (1_i16, id, None),
            TeamTarget::Hunt { kind, area } => (2, kind, Some(i32::from(area))),
            TeamTarget::Quest(id) => (3, id, None),
        };
        let template = sqlx::query("INSERT INTO game_team_finder_leader_listings AS current(leader_character_id,min_level,max_level,vocation_mask,team_slots,free_slots,party_members_join,client_timestamp,team_type,target_id,hunt_area) VALUES(encode($1,'hex')::uuid,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT(leader_character_id) DO UPDATE SET min_level=EXCLUDED.min_level,max_level=EXCLUDED.max_level,vocation_mask=EXCLUDED.vocation_mask,team_slots=EXCLUDED.team_slots,free_slots=EXCLUDED.free_slots,party_members_join=EXCLUDED.party_members_join,client_timestamp=EXCLUDED.client_timestamp,team_type=EXCLUDED.team_type,target_id=EXCLUDED.target_id,hunt_area=EXCLUDED.hunt_area
             WHERE (current.min_level, current.max_level, current.vocation_mask, current.team_slots, current.free_slots, current.party_members_join, current.client_timestamp, current.team_type, current.target_id, current.hunt_area)
                IS DISTINCT FROM (EXCLUDED.min_level, EXCLUDED.max_level, EXCLUDED.vocation_mask, EXCLUDED.team_slots, EXCLUDED.free_slots, EXCLUDED.party_members_join, EXCLUDED.client_timestamp, EXCLUDED.team_type, EXCLUDED.target_id, EXCLUDED.hunt_area)")
            .bind(character.as_slice())
            .bind(i32::from(listing.min_level))
            .bind(i32::from(listing.max_level))
            .bind(i16::from(listing.vocation_mask))
            .bind(i32::from(listing.slots))
            .bind(i32::from(listing.free_slots))
            .bind(listing.party_members_join)
            .bind(i64::from(listing.timestamp))
            .bind(kind)
            .bind(i32::from(first))
            .bind(area)
            .execute(&mut **tx).await?;
        // Normally the terminal/generation trigger has already retired an old
        // occurrence. Also handle an old row during migration/recovery safely.
        sqlx::query("DELETE FROM game_team_finder_active_listings WHERE leader_character_id=encode($1,'hex')::uuid AND (leader_game_session_id<>encode($2,'hex')::uuid OR connection_generation<>$3::text::numeric(20,0) OR character_lease_generation<>$4::text::numeric(20,0) OR scope_ownership_generation<>$5::text::numeric(20,0) OR world_id<>encode($6,'hex')::uuid OR channel_id<>encode($7,'hex')::uuid)")
            .bind(character.as_slice())
            .bind(authority.game_session_id().as_bytes().as_slice())
            .bind(authority.connection_generation().get().to_string())
            .bind(authority.character_lease_generation().to_string())
            .bind(authority.scope_generation().to_string())
            .bind(scope.0.as_slice()).bind(scope.1.as_slice())
            .execute(&mut **tx).await?;
        let advertisement = sqlx::query("INSERT INTO game_team_finder_active_listings(leader_character_id,world_id,channel_id,leader_game_session_id,connection_generation,character_lease_generation,scope_ownership_generation) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric(20,0),$6::text::numeric(20,0),$7::text::numeric(20,0)) ON CONFLICT(leader_character_id) DO NOTHING")
            .bind(character.as_slice())
            .bind(scope.0.as_slice()).bind(scope.1.as_slice())
            .bind(authority.game_session_id().as_bytes().as_slice())
            .bind(authority.connection_generation().get().to_string())
            .bind(authority.character_lease_generation().to_string())
            .bind(authority.scope_generation().to_string())
            .execute(&mut **tx).await?;
        let mut changed = template.rows_affected() != 0 || advertisement.rows_affected() != 0;
        if listing.party_members_join {
            // Crystal protocolgame.cpp:3019-3029 inserts current party members
            // as accepted without overwriting an existing applicant's status.
            for member in party.members {
                if member.character == character {
                    continue;
                }
                let imported = sqlx::query("INSERT INTO game_team_finder_members(leader_character_id,world_id,channel_id,member_character_id,status) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,3) ON CONFLICT(leader_character_id,member_character_id) DO NOTHING")
                    .bind(character.as_slice()).bind(scope.0.as_slice()).bind(scope.1.as_slice()).bind(member.character.as_slice()).execute(&mut **tx).await?;
                changed |= imported.rows_affected() != 0;
            }
        }
        let applicants = if changed {
            online_applicants(tx, scope, character).await?
        } else {
            Vec::new()
        };
        (changed, applicants)
    } else {
        let applicants = online_applicants(tx, scope, character).await?;
        // Both active membership tables cascade from the existing S14a row.
        let removed = sqlx::query("DELETE FROM game_team_finder_leader_listings WHERE leader_character_id=encode($1,'hex')::uuid")
            .bind(character.as_slice()).execute(&mut **tx).await?;
        (removed.rows_affected() != 0, applicants)
    };
    sqlx::query("INSERT INTO game_team_finder_leader_receipts(game_session_id,command_id,leader_character_id,accepted,binding) VALUES(encode($1,'hex')::uuid,$2::text::numeric(20,0),encode($3,'hex')::uuid,true,$4)")
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .bind(character.as_slice()).bind(binding.as_slice())
        .execute(&mut **tx).await?;
    Ok(ListingOutcome {
        accepted: true,
        changed,
        applicants,
    })
}
