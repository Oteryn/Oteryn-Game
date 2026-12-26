//! The most players that were ever online in one World at once.
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::WorldId;
use sqlx::Row;

/// The players online now and the record so far, zero when there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnlineRecord {
    pub online: u32,
    pub record: u32,
}

impl DurabilityRoot {
    /// Reads all Channels of the World. It counts the same Characters as the login page.
    pub async fn read_online_record(
        &self,
        world: WorldId,
    ) -> Result<OnlineRecord, DurabilityError> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let row = sqlx::query(
                    "WITH requested AS (SELECT encode($1,'hex')::uuid AS world_id)
                    SELECT (SELECT count(*)
                        FROM game_durability_admission_character_guards g
                        JOIN game_durability_reconnect_sessions s ON s.game_session_id=g.holder_game_session_id
                        JOIN game_character_roots c ON c.character_id=g.character_id AND c.world_id=g.world_id
                        WHERE g.world_id=w.world_id AND g.eligible AND s.world_id=w.world_id
                          AND s.character_id=g.character_id
                          AND s.account_id=g.account_id AND c.account_id=g.account_id
                          AND s.character_lease_generation=g.lease_generation
                          AND s.session_state=2 AND s.current_transport_ref IS NOT NULL
                          AND c.lifecycle=1 AND NOT game_account_closure_detached(g.character_id)
                      ) AS online,
                      coalesce((SELECT r.players FROM game_world_online_records r
                        WHERE r.world_id=w.world_id),0) AS record
                    FROM requested w",
                )
                .bind(world.as_bytes().as_slice())
                .fetch_one(&mut **tx)
                .await?;
                let invalid = |_| DurabilityError::InvalidStoredState;
                Ok(OnlineRecord {
                    online: u32::try_from(row.try_get::<i64, _>("online")?).map_err(invalid)?,
                    record: u32::try_from(row.try_get::<i32, _>("record")?).map_err(invalid)?,
                })
            })
        })
        .await
    }

    /// Raises the record to `players`. A record that is as high already stays as it is.
    pub async fn raise_online_record(
        &self,
        world: WorldId,
        players: u32,
    ) -> Result<(), DurabilityError> {
        let players = i32::try_from(players).map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    sqlx::query(
                        "INSERT INTO game_world_online_records(world_id,players)
                         VALUES(encode($1,'hex')::uuid,$2)
                         ON CONFLICT (world_id) DO UPDATE
                         SET players=EXCLUDED.players,reached_at=EXCLUDED.reached_at
                         WHERE game_world_online_records.players<EXCLUDED.players",
                    )
                    .bind(world.as_bytes().as_slice())
                    .bind(players)
                    .execute(&mut *tx)
                    .await?;
                    super::db::commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }
}
