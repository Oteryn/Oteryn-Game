//! Operator side of a World cutover: a reset whose target content differs from the
//! active epoch. The schema owner publishes it; the node of the new release retires
//! Ground and activates it (`activation.rs`). Boot never publishes one.
use super::*;
use crate::durability::db::{commit_semantic_read, lock_admission_relations};
use sqlx::types::Json;
use std::collections::BTreeMap;

const CALENDAR: &str = "TIBIA_SERVER_SAVE_BERLIN_06";

/// The content identity of one World epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldContentTuple {
    pub target: [u8; 32],
    pub map_revision: String,
    pub server: [u8; 32],
    pub client: [u8; 32],
    pub frame: [u8; 32],
}

impl WorldContentTuple {
    /// The first differing part: its name, the value of `self` and the value of `other`.
    #[must_use]
    pub fn first_difference(&self, other: &Self) -> Option<(&'static str, String, String)> {
        let parts = |tuple: &Self| {
            [
                ("world_bundle", hex(&tuple.target)),
                ("map_revision", tuple.map_revision.clone()),
                ("server_content", hex(&tuple.server)),
                ("client_content", hex(&tuple.client)),
                ("coordinate_frame", hex(&tuple.frame)),
            ]
        };
        parts(self)
            .into_iter()
            .zip(parts(other))
            .find(|(own, other)| own.1 != other.1)
            .map(|((field, own), (_, other))| (field, own, other))
    }

    fn read(row: &sqlx::postgres::PgRow) -> Result<Self> {
        let digest = |column| -> Result<[u8; 32]> {
            row.try_get::<Vec<u8>, _>(column)?
                .try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)
        };
        Ok(Self {
            target: digest("target_digest")?,
            map_revision: row.try_get("map_revision")?,
            server: digest("server_digest")?,
            client: digest("client_digest")?,
            frame: digest("frame_digest")?,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a node of this World must serve: the target of a RETIRING job, or else the
/// active epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEpochRecord {
    pub epoch: u64,
    pub retiring: bool,
    pub content: WorldContentTuple,
}

/// One requested cutover. The maps describe the target release: House key by source
/// House id (retired ones included), kind by non-retired House key, and base entry by
/// the placement keys of `installed_house_decorations`.
#[derive(Clone, Debug)]
pub struct WorldCutover {
    pub epoch: u64,
    pub content: WorldContentTuple,
    pub house_tiles: Vec<(i8, u16, u16, u32)>,
    pub house_keys: BTreeMap<String, String>,
    pub house_kinds: BTreeMap<String, String>,
    pub base_entries: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldCutoverOutcome {
    Published,
    /// The same cutover is already published or already activated; nothing was written.
    AlreadyPublished,
    /// Every House that stops the cutover, with its reason; nothing was written.
    HouseConflicts(Vec<(String, String)>),
    /// Nothing was written.
    Refused(String),
}

/// A refusal raised by the publication or initialization owner in the database.
fn refusal(error: sqlx::Error) -> Result<String> {
    match error.as_database_error() {
        Some(database) if database.code().as_deref() == Some("23514") => {
            Ok(database.message().to_owned())
        }
        _ => Err(error.into()),
    }
}

const RECORD: &str = "SELECT a.reset_epoch::text,j.world_id IS NOT NULL AS retiring, \
     coalesce(j.target_digest,e.target_digest) AS target_digest, \
     coalesce(j.target_map_revision,e.map_revision) AS map_revision, \
     coalesce(j.target_server_digest,e.server_digest) AS server_digest, \
     coalesce(j.target_client_digest,e.client_digest) AS client_digest, \
     coalesce(j.target_frame_digest,e.frame_digest) AS frame_digest \
     FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) \
     LEFT JOIN game_world_reset_jobs j ON j.world_id=a.world_id AND j.reset_epoch=a.reset_epoch \
     AND j.phase='RETIRING' WHERE a.world_id=encode($1,'hex')::uuid";

impl DurabilityRoot {
    /// None for a World without an epoch.
    pub async fn world_epoch_record(&self, world: WorldId) -> Result<Option<WorldEpochRecord>> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let row = sqlx::query(RECORD)
                        .bind(world.as_bytes().as_slice())
                        .fetch_optional(&mut *tx)
                        .await?;
                    let record = row
                        .map(|row| -> Result<_> {
                            Ok(WorldEpochRecord {
                                epoch: row
                                    .try_get::<String, _>("reset_epoch")?
                                    .parse()
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                                retiring: row.try_get("retiring")?,
                                content: WorldContentTuple::read(&row)?,
                            })
                        })
                        .transpose()?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(record)
                })
            })
            .await
    }

    /// The placement keys of every installed House decoration of the active bundle.
    pub async fn installed_house_decorations(&self, world: WorldId) -> Result<Vec<u64>> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let keys: Vec<String> = sqlx::query_scalar(
                        "SELECT DISTINCT d.placement_key::text FROM game_world_reset_active a \
                         JOIN game_world_reset_epochs e USING(world_id,reset_epoch) \
                         JOIN game_house_base_decorations d \
                         ON (d.world_id,d.bundle_digest)=(e.world_id,e.target_digest) \
                         WHERE a.world_id=encode($1,'hex')::uuid",
                    )
                    .bind(world.as_bytes().as_slice())
                    .fetch_all(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    keys.iter()
                        .map(|key| key.parse().map_err(|_| DurabilityError::InvalidStoredState))
                        .collect()
                })
            })
            .await
    }

    /// Write epoch zero of a World without one, from content already issued to every
    /// Channel. `Ok(false)`: the same epoch zero exists.
    pub async fn initialize_world_epoch(
        &self,
        world: WorldId,
        content: WorldContentTuple,
    ) -> Result<std::result::Result<bool, String>> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let created = sqlx::query_scalar::<_, bool>(
                        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$4,$5,$6,$7,1)",
                    )
                    .bind(world.as_bytes().as_slice())
                    .bind(content.target.as_slice())
                    .bind(&content.map_revision)
                    .bind(content.server.as_slice())
                    .bind(content.client.as_slice())
                    .bind(content.frame.as_slice())
                    .bind(CALENDAR)
                    .fetch_one(&mut *tx)
                    .await;
                    let created = match created {
                        Ok(created) => created,
                        Err(error) => return refusal(error).map(Err),
                    };
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(created))
                })
            })
            .await
    }

    /// Publish a cutover: evidence, RETIRING job and Channel cohort in one commit, or
    /// nothing. Repeating the same request after a commit changes nothing.
    pub async fn publish_world_cutover(
        &self,
        world: WorldId,
        cutover: WorldCutover,
    ) -> Result<WorldCutoverOutcome> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let outcome = publish(&mut tx, world, &cutover).await?;
                    // Every other outcome drops the transaction, which rolls it back.
                    if outcome == WorldCutoverOutcome::Published {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(outcome)
                })
            })
            .await
    }
}

async fn publish(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    cutover: &WorldCutover,
) -> Result<WorldCutoverOutcome> {
    let refused = |reason: &str| Ok(WorldCutoverOutcome::Refused(reason.to_owned()));
    // The lock order of game_world_reset_publish.
    lock_admission_relations(tx).await?;
    sqlx::query("LOCK TABLE game_world_reset_jobs IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut **tx)
        .await?;
    let content = &cutover.content;
    let job: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_world_reset_jobs \
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(cutover.epoch.to_string())
    .fetch_one(&mut **tx)
    .await?;
    let epoch = sqlx::query(
        "SELECT e.calendar_revision::text,e.target_digest,e.map_revision,e.server_digest, \
         e.client_digest,e.frame_digest,a.world_id IS NOT NULL AS active \
         FROM game_world_reset_epochs e LEFT JOIN game_world_reset_active a USING(world_id,reset_epoch) \
         WHERE e.world_id=encode($1,'hex')::uuid AND e.reset_epoch=$2::text::numeric",
    )
    .bind(world.as_bytes().as_slice())
    .bind(cutover.epoch.to_string())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(epoch) = epoch else {
        return refused("the World has no such epoch");
    };
    if !job {
        if !epoch.try_get::<bool, _>("active")? {
            return refused("the epoch is not the active one");
        }
        if WorldContentTuple::read(&epoch)? == *content {
            return refused("the active epoch already has this content");
        }
        if let Some(outcome) = qualify_houses(tx, world, cutover).await? {
            return Ok(outcome);
        }
    }
    let published = sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_publish(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,$5,$6,$7,$8::jsonb,$9::text::numeric)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(cutover.epoch.to_string())
    .bind(content.target.as_slice())
    .bind(&content.map_revision)
    .bind(content.server.as_slice())
    .bind(content.client.as_slice())
    .bind(content.frame.as_slice())
    .bind(Json(&cutover.house_tiles))
    .bind(epoch.try_get::<String, _>("calendar_revision")?)
    .fetch_one(&mut **tx)
    .await;
    Ok(match published {
        Ok(true) => WorldCutoverOutcome::Published,
        Ok(false) => WorldCutoverOutcome::AlreadyPublished,
        Err(error) => WorldCutoverOutcome::Refused(refusal(error)?),
    })
}

/// Store the evidence of the target and list every House that stops the cutover.
async fn qualify_houses(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    cutover: &WorldCutover,
) -> Result<Option<WorldCutoverOutcome>> {
    sqlx::query(
        "LOCK TABLE game_house_properties,game_house_ownership,game_house_tiles, \
         game_item_house_interior_locations,game_house_base_decorations IN SHARE MODE",
    )
    .execute(&mut **tx)
    .await?;
    let target = cutover.content.target.as_slice();
    sqlx::query(
        "INSERT INTO game_world_reset_bundle_house_catalogues(bundle_digest,house_tiles,house_keys) \
         VALUES($1,$2::jsonb,$3::jsonb) ON CONFLICT DO NOTHING",
    )
    .bind(target)
    .bind(Json(&cutover.house_tiles))
    .bind(Json(&cutover.house_keys))
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE game_world_reset_bundle_house_catalogues SET house_keys=$2::jsonb \
         WHERE bundle_digest=$1 AND house_keys IS NULL",
    )
    .bind(target)
    .bind(Json(&cutover.house_keys))
    .execute(&mut **tx)
    .await?;
    let equal: bool = sqlx::query_scalar(
        "SELECT house_tiles=$2::jsonb AND house_keys=$3::jsonb \
         FROM game_world_reset_bundle_house_catalogues WHERE bundle_digest=$1",
    )
    .bind(target)
    .bind(Json(&cutover.house_tiles))
    .bind(Json(&cutover.house_keys))
    .fetch_one(&mut **tx)
    .await?;
    if !equal {
        return Ok(Some(WorldCutoverOutcome::Refused(
            "the stored House catalogue of this World bundle differs from this release".to_owned(),
        )));
    }
    let conflicts: Vec<(String, String)> = sqlx::query_as(
        "SELECT house_key,reason \
         FROM game_world_reset_house_moves(encode($1,'hex')::uuid,$2,$3::jsonb,$4::jsonb)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(target)
    .bind(Json(&cutover.house_kinds))
    .bind(Json(&cutover.base_entries))
    .fetch_all(&mut **tx)
    .await?;
    Ok((!conflicts.is_empty()).then_some(WorldCutoverOutcome::HouseConflicts(conflicts)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_differing_part_is_named_with_both_values() {
        let epoch = WorldContentTuple {
            target: [1; 32],
            map_revision: "sha256:a".into(),
            server: [2; 32],
            client: [3; 32],
            frame: [4; 32],
        };
        assert_eq!(epoch.first_difference(&epoch), None);
        let other = WorldContentTuple {
            map_revision: "sha256:b".into(),
            frame: [5; 32],
            ..epoch.clone()
        };
        assert_eq!(
            epoch.first_difference(&other),
            Some(("map_revision", "sha256:a".into(), "sha256:b".into()))
        );
        let server = WorldContentTuple {
            server: [0xab; 32],
            ..epoch.clone()
        };
        assert_eq!(
            epoch.first_difference(&server),
            Some(("server_content", "02".repeat(32), "ab".repeat(32)))
        );
    }
}
