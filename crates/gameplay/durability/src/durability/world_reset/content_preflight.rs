//! Bind the independently decoded target catalogue and content to the frozen job.
//! `source` is None for a bundle target: the epoch row is the replaced content.
use crate::durability::db::commit_semantic_read;
use super::*;
use super::activation::ResetContent;
use super::bundle_houses::HouseTile;
use sqlx::types::Json;

pub(super) async fn check(
    root: &DurabilityRoot,
    reset: RetiringWorldReset,
    source: Option<&ResetContent<'_>>,
    target: &ResetContent<'_>,
    house_tiles: Option<&[HouseTile]>,
    known_empty: bool,
) -> Result<()> {
    let source_map = source.map(|source| source.map.to_owned());
    let source_server = source.map(|source| source.server.to_vec());
    let source_client = source.map(|source| source.client.to_vec());
    let source_frame = source.map(|source| source.frame.to_vec());
    let target_map = target.map.to_owned();
    let (target_server, target_client, target_frame) = (target.server, target.client, target.frame);
    let same_content = source.is_some_and(|source| {
        (source.map, source.server, source.client, source.frame)
            == (target.map, target.server, target.client, target.frame)
    });
    let bundle = house_tiles.is_some();
    let house_tiles = house_tiles.map(|tiles| Json(tiles.to_vec()));
    root.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
        let mut tx = begin_semantic_transaction(holder, deadline).await?;
        crate::durability::db::lock_admission_relations(&mut tx).await?;
        let durable_houses: Option<bool> = sqlx::query_scalar(
            "SELECT $13::jsonb IS NULL AND j.target_house_tiles <> '[]'::jsonb
             FROM game_world_reset_house_preflight(encode($1,'hex')::uuid,$2::text::numeric) j
             JOIN game_world_reset_epochs e USING(world_id,reset_epoch) \
             WHERE j.world_id=encode($1,'hex')::uuid AND j.reset_epoch=$2::text::numeric \
             AND j.target_digest=$3 AND j.retirement_binding=$4 \
             AND ($5::text IS NULL OR (e.map_revision,e.server_digest,e.client_digest,e.frame_digest)=($5,$6,$7,$8)) \
             AND (j.target_map_revision,j.target_server_digest,j.target_client_digest,j.target_frame_digest)=($9,$10,$11,$12) \
             AND ($13::jsonb IS NULL OR j.target_house_tiles=$13::jsonb)")
            .bind(reset.world.as_bytes().as_slice()).bind(reset.epoch.to_string())
            .bind(reset.target.as_slice()).bind(reset.binding.as_slice())
            .bind(source_map).bind(source_server).bind(source_client).bind(source_frame)
            .bind(target_map).bind(target_server.as_slice()).bind(target_client.as_slice()).bind(target_frame.as_slice())
            .bind(house_tiles)
            .fetch_optional(&mut *tx).await?;
        validate_house_qualification(durable_houses, same_content, known_empty || bundle)
            .ok_or(DurabilityError::InvalidStoredState)?;
        commit_semantic_read(tx, deadline).await
    })).await
}

const fn validate_house_qualification(
    durable_houses: Option<bool>,
    same_content: bool,
    known_empty_rooms: bool,
) -> Option<bool> {
    match durable_houses {
        Some(true) if same_content => Some(true),
        Some(false) if known_empty_rooms => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
