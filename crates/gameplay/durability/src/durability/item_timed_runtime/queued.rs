//! The time and the charges that an item lost in memory (channel memory save design 8.4).
//!
//! The clock of the wear says how long the item was worn since its last mark. Its entry takes that
//! time from whatever the row holds, so nothing else that wrote the row can be undone by it. An
//! item that the Character does not wear any more has paid already: what took it off paid up to
//! that moment, and what ended it needs no time. The last millisecond is never taken here. An item
//! that runs out changes or is gone, and that is the transaction of the clock.
//!
//! The charges of a weapon follow the same rules, but a weapon that is carried now still pays for
//! the hits that it made in the hand. The last charge is never taken here.
use super::super::DurabilityRoot;
use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::character_progression::{
    CharacterProgressionError, assert_item_only_fence, uuid_text,
};
use super::super::db::{begin_type2_transaction, lock_admission_relations};
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use super::super::item_timed_state::{
    self as timed, StoredTimedState, TimedCheckpointRequest, TimedDefinitionFacts, TimedWriteError,
};
use super::super::item_transfer::CurrentCharacterItemFence;
use super::super::runtime_scope_assignment::NodeIncarnationProof;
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

/// What the row holds after `spent` more charges. `None`: there is nothing to write.
fn after_use(
    stored: Option<StoredTimedState>,
    full: TimedValues,
    spent: u32,
) -> Option<TimedValues> {
    let values = stored.map_or(Some(full), |row| row.values)?;
    let charges = values.charges()?;
    let left = charges.saturating_sub(spent).max(1);
    (left < charges)
        .then(|| TimedValues::new(Some(left), values.remaining_ms()).ok())
        .flatten()
}

fn refused(error: TimedWriteError) -> QueuedItemError {
    match error {
        TimedWriteError::Unavailable(error) => error.into(),
        other => QueuedItemError::because(format!("{other:?}")),
    }
}

impl WornTime {
    /// The entry of the list. Many of them share one transaction (migration 5283).
    #[must_use]
    pub fn into_queued(self, fence: &CurrentCharacterItemFence) -> QueuedItem {
        let (id, item) = (self.transaction, self.item);
        QueuedItem::new(id, fence, vec![item], Arc::new(QueuedWornTime(self))).beside_the_carried()
    }

    /// Take the time from the stored row. The caller has locked the root of `holder`, under which
    /// every item of the Character moves.
    pub(in crate::durability) async fn write(
        &self,
        connection: &mut PgConnection,
        holder: CharacterId,
    ) -> Result<(), QueuedItemError> {
        let lost = Lost {
            transaction: self.transaction,
            item: self.item,
            definition: &self.definition,
            carried: false,
        };
        lost.write(connection, holder, |stored| {
            after(stored, self.definition.full, self.elapsed_ms)
        })
        .await
    }
}

/// Charges that a weapon lost and the store does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpentCharges {
    /// The id of the write, a UUIDv7.
    pub transaction: [u8; 16],
    pub item: [u8; 16],
    pub definition: TimedDefinitionFacts,
    pub charges: u32,
}

impl SpentCharges {
    /// The entry of the list, as [`WornTime::into_queued`].
    #[must_use]
    pub fn into_queued(self, fence: &CurrentCharacterItemFence) -> QueuedItem {
        let (id, item) = (self.transaction, self.item);
        QueuedItem::new(id, fence, vec![item], Arc::new(QueuedCharges(self))).beside_the_carried()
    }

    /// Take the charges from the stored row, as [`WornTime::write`]. A weapon that the Character
    /// neither wears nor has directly in a container pays nothing.
    async fn write(
        &self,
        connection: &mut PgConnection,
        holder: CharacterId,
    ) -> Result<(), QueuedItemError> {
        let lost = Lost {
            transaction: self.transaction,
            item: self.item,
            definition: &self.definition,
            carried: true,
        };
        lost.write(connection, holder, |stored| {
            after_use(stored, self.definition.full, self.charges)
        })
        .await
    }
}

impl DurabilityRoot {
    /// Without a list: `spent` in one transaction of its own, under the fence of the session. All
    /// or nothing. After an unknown outcome the same entries are written again and pay once.
    pub async fn write_spent_charges(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        spent: Vec<SpentCharges>,
    ) -> Result<(), QueuedItemError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| QueuedItemError::Refused)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let written = write_all(&mut tx, &fence, &node, &spent).await;
                    match written {
                        Ok(()) => {
                            tx.commit(deadline).await?;
                            Ok(Ok(()))
                        }
                        Err(QueuedItemError::Unavailable(error)) => Err(error),
                        Err(refused) => Ok(Err(refused)),
                    }
                })
            })
            .await?
    }
}

async fn write_all(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterItemFence,
    node: &NodeIncarnationProof,
    spent: &[SpentCharges],
) -> Result<(), QueuedItemError> {
    assert_session(tx, fence, node).await?;
    for entry in spent {
        entry.write(tx, fence.character_id).await?;
    }
    Ok(())
}

/// One entry that lowers what the row of a held item says.
struct Lost<'a> {
    transaction: [u8; 16],
    item: [u8; 16],
    definition: &'a TimedDefinitionFacts,
    /// An item directly in a container pays too.
    carried: bool,
}

impl Lost<'_> {
    async fn write(
        &self,
        connection: &mut PgConnection,
        holder: CharacterId,
        after: impl FnOnce(Option<StoredTimedState>) -> Option<TimedValues>,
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
        let held: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_item_instances i \
                             WHERE i.item_instance_id = encode($2,'hex')::uuid \
                               AND i.lifecycle = 1 AND i.definition_family = $3 \
                               AND i.definition_production_key = $4 \
                               AND i.definition_revision_ref = $5 \
                               AND (EXISTS (SELECT 1 FROM game_character_equipment_slots s \
                                             WHERE s.character_id = encode($1,'hex')::uuid \
                                               AND s.item_instance_id = i.item_instance_id) \
                                    OR ($6 AND EXISTS (SELECT 1 FROM game_item_container_entries e \
                                             WHERE e.character_id = encode($1,'hex')::uuid \
                                               AND e.item_instance_id = i.item_instance_id))))",
        )
        .bind(holder.as_bytes().as_slice())
        .bind(self.item.as_slice())
        .bind(&definition.family)
        .bind(&definition.production_key)
        .bind(&definition.revision_ref)
        .bind(self.carried)
        .fetch_one(&mut *connection)
        .await?;
        if !held {
            return Ok(());
        }
        let stored = timed::load_timed_state(connection, &self.item)
            .await
            .map_err(refused)?;
        let Some(values) = after(stored) else {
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

#[derive(Debug)]
struct QueuedCharges(SpentCharges);

async fn assert_session(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterItemFence,
    node: &NodeIncarnationProof,
) -> Result<(), QueuedItemError> {
    match assert_item_only_fence(tx, fence, node).await? {
        Ok(_) => Ok(()),
        Err(CharacterProgressionError::Unavailable(error)) => Err(error.into()),
        Err(_) => Err(QueuedItemError::Refused),
    }
}

impl QueuedItemWrite for QueuedWornTime {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            assert_session(tx, &context.fence, &context.node).await?;
            self.0.write(tx, context.fence.character_id).await
        })
    }
}

impl QueuedItemWrite for QueuedCharges {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            assert_session(tx, &context.fence, &context.node).await?;
            self.0.write(tx, context.fence.character_id).await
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

    #[test]
    fn a_weapon_pays_its_hits_and_keeps_its_last_charge() {
        let charges = |count| TimedValues::new(Some(count), None).unwrap();
        let full = charges(1_000);
        assert_eq!(after_use(None, full, 3), Some(charges(997)));
        assert_eq!(
            after_use(Some(row(Some(charges(5)))), full, 3),
            Some(charges(2))
        );
        assert_eq!(
            after_use(Some(row(Some(charges(5)))), full, 9),
            Some(charges(1))
        );
        assert_eq!(after_use(Some(row(Some(charges(1)))), full, 9), None);
        assert_eq!(after_use(Some(row(None)), full, 1), None);
        assert_eq!(after_use(Some(row(Some(values(5_000)))), full, 1), None);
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
