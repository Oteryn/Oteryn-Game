//! The time that a worn item was used up in memory (channel memory save design 8.4).
//!
//! The clock of the wear says how long the item was worn since its last mark. Its entry takes that
//! time from whatever the row holds, so nothing else that wrote the row can be undone by it. An
//! item that the Character does not wear any more has paid already: what took it off paid up to
//! that moment, and what ended it needs no time. The last millisecond is never taken here. An item
//! that runs out changes or is gone, and that is the transaction of the clock.
use super::super::character_progression::{
    CharacterProgressionError, assert_item_only_fence, uuid_text,
};
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use super::super::item_timed_state::{
    self as timed, StoredTimedState, TimedCheckpointRequest, TimedDefinitionFacts, TimedWriteError,
};
use super::super::item_transfer::CurrentCharacterItemFence;
use crate::domain::CharacterId;
use crate::domain::timed_item::TimedValues;
use sqlx::PgConnection;
use std::sync::Arc;

/// Time that a worn item was used up and the store does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WornTime {
    /// The id of the write, a UUIDv7.
    pub transaction: [u8; 16],
    pub item: [u8; 16],
    pub definition: TimedDefinitionFacts,
    pub elapsed_ms: u64,
}

/// What the row holds after `elapsed_ms`. `None`: there is nothing to write.
fn after(
    stored: Option<StoredTimedState>,
    full: TimedValues,
    elapsed_ms: u64,
) -> Option<TimedValues> {
    if stored.is_some_and(|row| row.deadline_at.is_some()) {
        return None;
    }
    let values = stored.map_or(Some(full), |row| row.values)?;
    let remaining = values.remaining_ms()?;
    let left = remaining.saturating_sub(elapsed_ms).max(1);
    (left < remaining)
        .then(|| TimedValues::new(values.charges(), Some(left)).ok())
        .flatten()
}

fn refused(error: TimedWriteError) -> QueuedItemError {
    match error {
        TimedWriteError::Unavailable(error) => error.into(),
        _ => QueuedItemError::Refused,
    }
}

impl WornTime {
    /// The entry of the list. One physical transaction takes one time (migration 0058).
    #[must_use]
    pub fn into_queued(self, fence: &CurrentCharacterItemFence) -> QueuedItem {
        let (id, item) = (self.transaction, self.item);
        QueuedItem::new(id, fence, vec![item], Arc::new(QueuedWornTime(self)))
            .beside_the_carried()
            .taking_time()
    }

    /// Take the time from the stored row. The caller has locked the root of `holder`, under which
    /// every item of the Character moves.
    pub(in crate::durability) async fn write(
        &self,
        connection: &mut PgConnection,
        holder: CharacterId,
    ) -> Result<(), QueuedItemError> {
        let earlier: Option<String> = sqlx::query_scalar(
            "SELECT item_instance_id::text FROM game_item_timed_state_writes \
              WHERE transaction_id = encode($1,'hex')::uuid",
        )
        .bind(self.transaction.as_slice())
        .fetch_optional(&mut *connection)
        .await?;
        if let Some(earlier) = earlier {
            return if uuid_text(&earlier)? == self.item {
                Ok(())
            } else {
                Err(QueuedItemError::Refused)
            };
        }
        let definition = &self.definition.definition;
        let worn: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_character_equipment_slots s \
                              JOIN game_item_instances i ON i.item_instance_id = s.item_instance_id \
                             WHERE s.character_id = encode($1,'hex')::uuid \
                               AND s.item_instance_id = encode($2,'hex')::uuid \
                               AND i.lifecycle = 1 AND i.definition_family = $3 \
                               AND i.definition_production_key = $4 \
                               AND i.definition_revision_ref = $5)",
        )
        .bind(holder.as_bytes().as_slice())
        .bind(self.item.as_slice())
        .bind(&definition.family)
        .bind(&definition.production_key)
        .bind(&definition.revision_ref)
        .fetch_one(&mut *connection)
        .await?;
        if !worn {
            return Ok(());
        }
        let stored = timed::load_timed_state(connection, &self.item)
            .await
            .map_err(refused)?;
        let Some(values) = after(stored, self.definition.full, self.elapsed_ms) else {
            return Ok(());
        };
        let request = TimedCheckpointRequest {
            item_instance_id: self.item,
            expected_revision: stored.map_or(0, |row| row.revision),
            transaction_id: self.transaction,
            definition: self.definition.clone(),
            values,
        };
        timed::validate_checkpoint(&request).map_err(refused)?;
        timed::write_checkpoint(connection, holder, &request)
            .await
            .map(|_| ())
            .map_err(refused)
    }
}

#[derive(Debug)]
struct QueuedWornTime(WornTime);

impl QueuedItemWrite for QueuedWornTime {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            match assert_item_only_fence(tx, &context.fence, &context.node).await? {
                Ok(_) => {}
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error.into()),
                Err(_) => return Err(QueuedItemError::Refused),
            }
            self.0.write(&mut ***tx, context.fence.character_id).await
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn values(remaining: u64) -> TimedValues {
        TimedValues::new(None, Some(remaining)).unwrap()
    }

    fn row(values: Option<TimedValues>) -> StoredTimedState {
        StoredTimedState {
            revision: 3,
            values,
            deadline_at: None,
        }
    }

    #[test]
    fn time_is_taken_from_what_the_row_holds() {
        let full = values(600_000);
        assert_eq!(after(None, full, 4_000), Some(values(596_000)));
        assert_eq!(
            after(Some(row(Some(values(5_000)))), full, 4_000),
            Some(values(1_000))
        );
    }

    /// The end of an item is no checkpoint, and a second time after it changes nothing.
    #[test]
    fn the_last_millisecond_stays() {
        let full = values(600_000);
        assert_eq!(
            after(Some(row(Some(values(5_000)))), full, 9_000),
            Some(values(1))
        );
        assert_eq!(after(Some(row(Some(values(1)))), full, 9_000), None);
    }

    #[test]
    fn nothing_is_taken_from_a_row_without_running_time() {
        let full = values(600_000);
        assert_eq!(after(Some(row(None)), full, 4_000), None);
        assert_eq!(after(Some(row(Some(values(5_000)))), full, 0), None);
        let deadline = StoredTimedState {
            deadline_at: Some(1),
            ..row(Some(values(5_000)))
        };
        assert_eq!(after(Some(deadline), full, 4_000), None);
        let charges = TimedValues::new(Some(5), None).unwrap();
        assert_eq!(after(Some(row(Some(charges))), charges, 4_000), None);
    }
}
