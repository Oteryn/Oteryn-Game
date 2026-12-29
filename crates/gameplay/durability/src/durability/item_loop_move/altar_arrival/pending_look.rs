//! Whether any altar boss is latched, asked before the poll takes the lane of its Channel.
use super::*;
use crate::foundation::RuntimeScopeRefV1;

impl DurabilityRoot {
    /// False only when a read connection saw no latch of this Channel in this epoch. A root
    /// without read connections and a failed read leave it to the realization. This grants no
    /// spawn authority.
    pub async fn may_have_latched_altar_bosses(
        &self,
        scope: RuntimeScopeRefV1,
        epoch: i64,
    ) -> bool {
        let Some(channel) = scope.channel_id() else {
            return true;
        };
        if !self.has_read_connections() {
            return true;
        }
        let world = scope.world_id();
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                crate::durability::db::bound_periodic_lock_wait(tx).await?;
                Ok(sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM game_elemental_boss_latches WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND reset_epoch=$3)")
                    .bind(world.as_bytes().as_slice())
                    .bind(channel.as_bytes().as_slice())
                    .bind(epoch)
                    .fetch_one(&mut **tx)
                    .await?)
            })
        })
        .await
        .unwrap_or(true)
    }
}
