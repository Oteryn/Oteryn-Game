use super::{Harness, TestResult};
use crate::foundation::WorldId;

// Publish reset metadata as in daily_variant_passage.rs:44. Only the reset owner
// rolls daily content and advances counters from the previous day's real credits.
pub(super) async fn publish(h: &Harness, world: WorldId, epoch: u64) -> TestResult {
    let metadata = [7_u8; 32];
    let mut tx = h.pool.begin().await?;
    // Use the admitted digests when a Channel has published its content.
    let (server, client, frame): (Vec<u8>, Vec<u8>, Vec<u8>) = sqlx::query_as(
        "SELECT server_artifact_digest,client_artifact_digest,frame_binding_digest
         FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid
         ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(world.as_bytes().as_slice())
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or_else(|| (metadata.to_vec(), metadata.to_vec(), metadata.to_vec()));
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1,'1970-01-01T09:00:00Z','1970-01')")
            .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind(metadata.as_slice()).bind(server).bind(client).bind(frame).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT (world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
            .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut *tx).await?;
    crate::durability::world_event::changes::finalize_reset_for_test(&mut tx, world, epoch).await?;
    tx.commit().await?;

    Ok(())
}
