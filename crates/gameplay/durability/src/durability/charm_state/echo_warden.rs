//! W06: Echo Warden kill settlement for first-species Charm points and forge dust.
//!
//! Crystal `201189f` `src/io/iobestiary.cpp:408-478` grants major Charm Points once per
//! character and base species. The kill caller supplies captured damage participation;
//! this owner proves current character authority and retains the exact occurrence result.

use crate::durability::db::commit_semantic_read;
use super::*;
use crate::domain::echo_warden::{WARDEN_DUST, first_species_charm_points};
use crate::durability::bestiary_progress::BestiaryKillOccurrence;
use crate::durability::character_forge_dust::{
    ForgeDustGainCause, ForgeDustWriteError, ForgeDustWriteIds, gain_forge_dust_in_transaction,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EchoWardenRewardOutcome {
    pub first_species: bool,
    pub points: u32,
    pub replayed: bool,
}

impl DurabilityRoot {
    /// Character-owned first-species completions, read under the current session/lease/scope.
    pub async fn read_current_echo_warden_completions(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> std::result::Result<Vec<String>, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if let Err(error) =
                        crate::durability::character_progression::assert_item_only_fence(
                            &mut tx, &fence, &node,
                        )
                        .await?
                    {
                        return Ok(Err(error));
                    }
                    let keys: Vec<String> = sqlx::query_scalar(
                        "SELECT species_key FROM game_character_echo_warden_rewards \
                     WHERE character_id=encode($1,'hex')::uuid \
                     ORDER BY species_key COLLATE \"C\" LIMIT $2",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(
                        i64::try_from(MAX_VIEW_RACES + 1)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                    )
                    .fetch_all(&mut *tx)
                    .await?;
                    if keys.len() > MAX_VIEW_RACES {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(keys))
                })
            })
            .await?
    }

    /// Credit one captured Warden death while holding the character's revision slot.
    /// As for Bosstiary counters, the root lock serializes the earning with Charm spends;
    /// this monotonic earning does not advance CharacterRevision. Historical replay never
    /// grants live authority and returns its original first-species decision.
    pub async fn credit_echo_warden_kill(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        occurrence: BestiaryKillOccurrence,
        species: &str,
        bestiary_stars: u8,
    ) -> std::result::Result<EchoWardenRewardOutcome, CharacterProgressionError> {
        let species = BestiaryRaceKey::new(species.to_owned())
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        if fence.character_lease_generation == 0 {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    // One occurrence may be retried across reconnects, but never rebound to
                    // a different species or reward table. The advisory key precedes root locks.
                    sqlx::query(
                        "SELECT pg_advisory_xact_lock(hashtextextended(\
                         'oteryn:echo-warden:' || encode($1,'hex') || ':' || encode($2,'hex'),0))",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(occurrence.as_bytes().as_slice())
                    .execute(&mut *tx)
                    .await?;
                    let previous = sqlx::query(
                        "SELECT species_key,bestiary_stars,first_species,charm_points \
                           FROM game_character_echo_warden_kill_receipts \
                          WHERE character_id=encode($1,'hex')::uuid \
                            AND occurrence_id=encode($2,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(occurrence.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    if let Some(row) = previous {
                        if !same_reward_semantics(
                            row.try_get("species_key")?,
                            row.try_get("bestiary_stars")?,
                            species.as_str(),
                            bestiary_stars,
                        ) {
                            return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                        }
                        let outcome = EchoWardenRewardOutcome {
                            first_species: row.try_get("first_species")?,
                            points: u32::try_from(row.try_get::<i16, _>("charm_points")?)
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            replayed: true,
                        };
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(outcome));
                    }
                    if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        return Ok(Err(error));
                    }
                    let already_known: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_character_echo_warden_rewards \
                          WHERE character_id=encode($1,'hex')::uuid AND species_key=$2)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(species.as_str())
                    .fetch_one(&mut *tx)
                    .await?;
                    let first_species = !already_known;
                    let points = if first_species {
                        let count: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM (SELECT 1 \
                               FROM game_character_echo_warden_rewards \
                              WHERE character_id=encode($1,'hex')::uuid LIMIT $2) bounded",
                        )
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(i64::try_from(MAX_VIEW_RACES + 1)
                            .map_err(|_| DurabilityError::InvalidStoredState)?)
                        .fetch_one(&mut *tx)
                        .await?;
                        if usize::try_from(count)
                            .map_err(|_| DurabilityError::InvalidStoredState)?
                            >= MAX_VIEW_RACES
                        {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        }
                        first_species_charm_points(bestiary_stars)
                    } else {
                        0
                    };
                    sqlx::query(
                        "INSERT INTO game_character_echo_warden_kill_receipts \
                         (character_id,occurrence_id,species_key,bestiary_stars,first_species,charm_points) \
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(occurrence.as_bytes().as_slice())
                    .bind(species.as_str())
                    .bind(i16::from(bestiary_stars))
                    .bind(first_species)
                    .bind(i16::try_from(points).map_err(|_| DurabilityError::InvalidStoredState)?)
                    .execute(&mut *tx)
                    .await?;
                    if first_species {
                        sqlx::query(
                            "INSERT INTO game_character_echo_warden_rewards \
                             (character_id,species_key,first_occurrence_id,bestiary_stars,charm_points) \
                             VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,$4,$5)",
                        )
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(species.as_str())
                        .bind(occurrence.as_bytes().as_slice())
                        .bind(i16::from(bestiary_stars))
                        .bind(i16::try_from(points)
                            .map_err(|_| DurabilityError::InvalidStoredState)?)
                        .execute(&mut *tx)
                        .await?;
                    }
                    // The kill receipt and the capped gain commit together. The receipt
                    // replay above bypasses both the Charm and dust writes.
                    gain_forge_dust_in_transaction(
                        &mut tx,
                        &fence,
                        ForgeDustGainCause::CreatureKill {
                            occurrence: *occurrence.as_bytes(),
                        },
                        WARDEN_DUST,
                        ForgeDustWriteIds {
                            entry_id: warden_dust_id(occurrence, fence.character_id, b"entry"),
                            transaction_id: warden_dust_id(occurrence, fence.character_id, b"transaction"),
                        },
                    )
                    .await
                    .map_err(|error| match error {
                        ForgeDustWriteError::Unavailable(inner) => inner,
                        _ => DurabilityError::InvalidStoredState,
                    })?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(EchoWardenRewardOutcome {
                        first_species,
                        points,
                        replayed: false,
                    }))
                })
            })
            .await?
    }
}

fn warden_dust_id(
    occurrence: BestiaryKillOccurrence,
    character: CharacterId,
    purpose: &[u8],
) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(b"echo-warden/dust/v1")
        .chain_update(occurrence.as_bytes())
        .chain_update(character.as_bytes())
        .chain_update(purpose)
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    id[6] = (id[6] & 0x0f) | 0x70;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

fn same_reward_semantics(
    stored_species: &str,
    stored_stars: i16,
    species: &str,
    stars: u8,
) -> bool {
    stored_species == species && stored_stars == i16::from(stars)
}

/// Both the Charm view and unlock decision call this under the same character root lock.
/// The rows are immutable earning evidence; no parallel spendable balance is materialized.
pub(in crate::durability) async fn earned_points(
    connection: &mut PgConnection,
    character: CharacterId,
) -> std::result::Result<Vec<u32>, DurabilityError> {
    let points: Vec<i16> = sqlx::query_scalar(
        "SELECT charm_points FROM game_character_echo_warden_rewards \
          WHERE character_id=encode($1,'hex')::uuid ORDER BY species_key LIMIT $2",
    )
    .bind(character.as_bytes().as_slice())
    .bind(i64::try_from(MAX_VIEW_RACES + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(connection)
    .await?;
    if points.len() > MAX_VIEW_RACES {
        return Err(DurabilityError::InvalidStoredState);
    }
    points
        .into_iter()
        .map(|points| u32::try_from(points).map_err(|_| DurabilityError::InvalidStoredState))
        .collect()
}

/// Batch the immutable earnings for the highscore job's bounded page in its snapshot cut.
pub(in crate::durability) async fn earned_points_page(
    connection: &mut PgConnection,
    characters: &[String],
) -> std::result::Result<Vec<(crate::foundation::CharacterId, u64)>, DurabilityError> {
    let bound = i64::try_from(MAX_VIEW_RACES).map_err(|_| DurabilityError::InvalidStoredState)?;
    let rows: Vec<(Vec<u8>, i64, i64)> = sqlx::query_as(
        "SELECT uuid_send(wanted.character_id), earned.points, earned.entries \
           FROM unnest($1::text[]::uuid[]) AS wanted(character_id) \
           CROSS JOIN LATERAL ( \
             SELECT sum(charm_points) AS points, count(*) AS entries FROM ( \
               SELECT charm_points FROM game_character_echo_warden_rewards \
                WHERE character_id=wanted.character_id ORDER BY species_key LIMIT $2 \
             ) AS rewards \
           ) AS earned WHERE earned.entries > 0",
    )
    .bind(characters)
    .bind(bound + 1)
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(|(character, points, entries)| {
            if entries > bound {
                return Err(DurabilityError::InvalidStoredState);
            }
            Ok((
                crate::foundation::CharacterId::decode(&character)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                u64::try_from(points).map_err(|_| DurabilityError::InvalidStoredState)?,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_reward_replay_binds_species_and_difficulty() {
        assert!(same_reward_semantics(
            "oteryn:creature.rat",
            1,
            "oteryn:creature.rat",
            1
        ));
        assert!(!same_reward_semantics(
            "oteryn:creature.rat",
            1,
            "oteryn:creature.wolf",
            1
        ));
        assert!(!same_reward_semantics(
            "oteryn:creature.rat",
            1,
            "oteryn:creature.rat",
            2
        ));
        assert!(!same_reward_semantics(
            "oteryn:creature.rat",
            -1,
            "oteryn:creature.rat",
            255
        ));
    }
}
