//! Durable relocation of an offline Character within its Channel.
use crate::durability::character_last_position::LastPositionCell;
use sqlx::PgConnection;

pub(super) struct CharacterRelocation<'a> {
    pub character_id: &'a str,
    pub world_id: &'a str,
    pub character_lease_generation: &'a str,
    pub expected_write_sequence: &'a str,
    pub coordinate_frame_digest: &'a [u8],
    pub map_revision_digest: &'a [u8],
    pub server_artifact_digest: &'a [u8],
    pub destination: LastPositionCell,
}

/// Advance the saved position under its generation and position revision.
/// The caller holds the current Channel, offline session and destination fences
/// and includes its own audit and receipt in the same transaction.
pub(super) async fn relocate_character(
    tx: &mut PgConnection,
    relocation: CharacterRelocation<'_>,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE game_character_last_positions SET tile_x=$4, tile_y=$5, tile_floor=$6,
          write_sequence=write_sequence+1, map_revision_digest=$9, server_artifact_digest=$10
         WHERE character_id=$1::uuid AND world_id=$2::uuid
           AND character_lease_generation=$8::text::numeric AND write_sequence=$7::text::numeric
           AND coordinate_frame_digest=$3 AND house_key IS NULL",
    )
    .bind(relocation.character_id)
    .bind(relocation.world_id)
    .bind(relocation.coordinate_frame_digest)
    .bind(relocation.destination.x)
    .bind(relocation.destination.y)
    .bind(relocation.destination.floor)
    .bind(relocation.expected_write_sequence)
    .bind(relocation.character_lease_generation)
    .bind(relocation.map_revision_digest)
    .bind(relocation.server_artifact_digest)
    .execute(tx)
    .await?;
    Ok(updated.rows_affected() == 1)
}
