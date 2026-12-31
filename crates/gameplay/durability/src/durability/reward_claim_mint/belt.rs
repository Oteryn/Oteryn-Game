//! A single plain reward can use the extra equipment slot after ordinary
//! backpack admission has checked the claim, fence and stack limits.
use super::{CharacterId, ContainerEntryPosition, DurabilityError, FrozenClaim, Reservation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimDestination {
    Backpack(ContainerEntryPosition),
    Belt { revision_before: u64 },
}

impl From<ContainerEntryPosition> for ClaimDestination {
    fn from(entry: ContainerEntryPosition) -> Self {
        Self::Backpack(entry)
    }
}

impl ClaimDestination {
    pub(super) fn entry(self) -> Option<ContainerEntryPosition> {
        match self {
            Self::Backpack(entry) => Some(entry),
            Self::Belt { .. } => None,
        }
    }

    pub(super) fn revision(self) -> Option<u64> {
        match self {
            Self::Backpack(_) => None,
            Self::Belt { revision_before } => Some(revision_before),
        }
    }
}

pub(super) async fn available(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
) -> Result<Option<ClaimDestination>, DurabilityError> {
    let id = character.as_bytes().as_slice();
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id, revision)
        VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING",
    )
    .bind(id)
    .execute(&mut **tx)
    .await?;
    let prior: Option<String> = sqlx::query_scalar(
        "SELECT revision::text FROM game_character_equipment_state s
          WHERE s.character_id=encode($1,'hex')::uuid AND revision<18446744073709551615
            AND NOT EXISTS (SELECT 1 FROM game_character_equipment_slots e
                             WHERE e.character_id=s.character_id AND e.slot=10)
          FOR UPDATE OF s",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    prior
        .map(|s| {
            Ok(ClaimDestination::Belt {
                revision_before: s.parse().map_err(|_| DurabilityError::InvalidStoredState)?,
            })
        })
        .transpose()
}

pub(super) async fn place(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    frozen: &FrozenClaim,
    reservation: &Reservation,
    prior: u64,
) -> Result<(), DurabilityError> {
    let id = frozen.character_id.as_bytes().as_slice();
    let transaction = frozen.transaction_id.as_slice();
    let updated = sqlx::query(
        "UPDATE game_character_equipment_state
        SET revision=revision+1,last_transaction_id=encode($2,'hex')::uuid
        WHERE character_id=encode($1,'hex')::uuid AND revision=$3::text::numeric",
    )
    .bind(id)
    .bind(transaction)
    .bind(prior.to_string())
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    sqlx::query("INSERT INTO game_character_equipment_slots
        (character_id,slot,item_instance_id,world_id,placed_transaction_id)
        VALUES(encode($1,'hex')::uuid,10,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id).bind(frozen.item_instance_id.as_slice()).bind(reservation.world_id.as_slice())
        .bind(transaction).execute(&mut **tx).await?;
    Ok(())
}
