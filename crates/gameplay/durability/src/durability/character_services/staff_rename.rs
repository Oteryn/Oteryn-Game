//! Character Authority's offline staff correction. The caller retains this
//! transaction until the ADM effect ledger and durable reply are written.
use super::{
    DurabilityError, DurabilityRoot, ReconciledCharacterAuthority, RenameRule, Tx, check_rename,
    in_session, trusted_now,
};
use crate::{
    character_recovery_fence::CharacterRecoveryFenceV1,
    durability::db::try_lock_admission_relations,
};
use sqlx::Row;

pub enum StaffRenameRefusal {
    OwnerMismatch,
    CharacterInSession,
    StalePrecondition,
    NameInvalid,
    NameUnavailable,
}

pub struct StaffRenameTarget<'a> {
    pub account: &'a str,
    pub character: &'a str,
    pub world: &'a str,
}

pub struct StaffRenamePlan<'a> {
    target: StaffRenameTarget<'a>,
    pub previous_name: String,
    pub name: &'a str,
    pub revision: u64,
    pub next_revision: u64,
}

pub struct StaffRenameProjection {
    pub epoch: String,
    pub revision: String,
}

/// Recovery evidence comes from the reconciled owner of this node's root.
pub struct StaffRenameRecovery(CharacterRecoveryFenceV1);

impl StaffRenameRecovery {
    pub fn capture(
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> Option<Self> {
        authority.record_for(root).ok().map(Self)
    }

    pub async fn lock_offline_fences(&self, tx: &mut Tx<'_>) -> Result<(), DurabilityError> {
        super::assert_recovery_fence(tx, &self.0).await?;
        try_lock_admission_relations(tx).await
    }
}

pub async fn plan_staff_rename<'a>(
    tx: &mut Tx<'_>,
    target: StaffRenameTarget<'a>,
    expected_revision: &str,
    name: &'a str,
) -> Result<Result<StaffRenamePlan<'a>, StaffRenameRefusal>, DurabilityError> {
    use StaffRenameRefusal as Refusal;
    // The caller holds the complete admission relation fence. Follow the
    // portfolio-before-root order used by admission and Character Services.
    sqlx::query(
        "SELECT 1 FROM game_character_account_guards WHERE account_id=$1::uuid FOR UPDATE NOWAIT",
    )
    .bind(target.account)
    .fetch_optional(&mut **tx)
    .await?;
    let root = sqlx::query(
        "SELECT account_id::text,world_id::text,name,name_key,lifecycle,character_revision::text
         FROM game_character_roots WHERE character_id=$1::uuid FOR UPDATE",
    )
    .bind(target.character)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(root) = root else {
        return Ok(Err(Refusal::OwnerMismatch));
    };
    if root.try_get::<&str, _>("account_id")? != target.account
        || root.try_get::<&str, _>("world_id")? != target.world
    {
        return Ok(Err(Refusal::OwnerMismatch));
    }
    let revision = root.try_get::<&str, _>("character_revision")?;
    if revision != expected_revision || root.try_get::<i16, _>("lifecycle")? != 1 {
        return Ok(Err(Refusal::StalePrecondition));
    }
    if in_session(tx, target.character, target.account).await? {
        return Ok(Err(Refusal::CharacterInSession));
    }
    let blocked: bool = sqlx::query_scalar(
        "SELECT game_account_closure_closed($1::uuid)
          OR EXISTS(SELECT 1 FROM game_store_character_service_reservations
                    WHERE character_id=$2::uuid AND state=1)
          OR NOT EXISTS(SELECT 1 FROM game_character_progression_state
                     WHERE character_id=$2::uuid AND character_revision=$3::numeric)",
    )
    .bind(target.account)
    .bind(target.character)
    .bind(revision)
    .fetch_one(&mut **tx)
    .await?;
    if blocked {
        return Ok(Err(Refusal::StalePrecondition));
    }
    if let Err(code) = check_rename(tx, &root, name, None, RenameRule::NewName).await? {
        return Ok(Err(match code {
            "CHAR_CMD_NAME_INVALID" => Refusal::NameInvalid,
            "CHAR_CMD_NAME_UNAVAILABLE" => Refusal::NameUnavailable,
            _ => return Err(DurabilityError::InvalidStoredState),
        }));
    }
    let revision = revision
        .parse::<u64>()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let Some(next_revision) = revision.checked_add(1) else {
        return Ok(Err(Refusal::StalePrecondition));
    };
    Ok(Ok(StaffRenamePlan {
        target,
        previous_name: root.try_get("name")?,
        name,
        revision,
        next_revision,
    }))
}

impl StaffRenamePlan<'_> {
    pub async fn apply(
        &self,
        tx: &mut Tx<'_>,
        operation_id: &str,
        grant_revision: &str,
    ) -> Result<StaffRenameProjection, DurabilityError> {
        let now = trusted_now(tx, Some(self.target.account)).await?;
        let revision = self.revision.to_string();
        sqlx::query(
            "INSERT INTO game_character_service_changes
               (character_id,staff_operation_id,staff_grant_revision,purpose,old_revision,
                new_revision,old_name,new_name,old_lifecycle,new_lifecycle,occurred_at)
             VALUES ($1::uuid,$2::uuid,$3::uuid,'RENAME',$4::numeric,$4::numeric+1,$5,$6,1,1,$7)",
        )
        .bind(self.target.character)
        .bind(operation_id)
        .bind(grant_revision)
        .bind(&revision)
        .bind(&self.previous_name)
        .bind(self.name)
        .bind(now)
        .execute(&mut **tx)
        .await?;
        let changed = sqlx::query(
            "UPDATE game_character_roots SET name=$2,character_revision=character_revision+1
             WHERE character_id=$1::uuid AND character_revision=$3::numeric",
        )
        .bind(self.target.character)
        .bind(self.name)
        .bind(revision)
        .execute(&mut **tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(DurabilityError::InvalidStoredState);
        }
        let (epoch, revision) = sqlx::query_as(
            "SELECT projection_epoch::text, projection_revision::text
             FROM game_character_service_outbox WHERE account_id=$1::uuid AND character_id=$2::uuid",
        )
        .bind(self.target.account)
        .bind(self.target.character)
        .fetch_one(&mut **tx)
        .await?;
        Ok(StaffRenameProjection { epoch, revision })
    }

    pub async fn current_projection(
        &self,
        tx: &mut Tx<'_>,
    ) -> Result<StaffRenameProjection, DurabilityError> {
        // Zero denotes the services feed's pre-capture state inside the node
        // preview receipt. The public preview carries only Character revisions.
        let (epoch, revision) = sqlx::query_as(
            "SELECT e.projection_epoch::text, COALESCE(r.revision, 0)::text
             FROM game_character_account_projection_epoch e
             LEFT JOIN game_character_service_revisions r ON r.account_id=$1::uuid
             WHERE e.epoch_scope=1",
        )
        .bind(self.target.account)
        .fetch_one(&mut **tx)
        .await?;
        Ok(StaffRenameProjection { epoch, revision })
    }
}
