//! A torch that was lit or put out from memory (channel memory save design 8.4).
//!
//! Only a torch in the main backpack itself. Its light starts and stops at the moment of the
//! action, and the save tells that moment to the database, so a torch that is lit and put out
//! between two saves has burned for the time between them. The last seconds of a stage belong to
//! the owner of the deadlines, which changes the torch.
use super::super::character_progression::{
    CharacterProgressionError, assert_item_only_fence, uuid_text,
};
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{
    QueuedFuture, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use super::super::item_use::ItemUseInventory;
use super::*;
use sqlx::PgConnection;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const KEY: &str = "oteryn:item.tibia.i";
/// Three pairs, unlit and lit, and what is left of a torch.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TorchStages {
    first: u16,
    #[serde(rename = "last")]
    burnt: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TORCH_STAGES: std::sync::LazyLock<TorchStages> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/torch-stages.json"
    ))
    .expect("invalid items/torch-stages.json")
});

#[test]
fn loads_torch_stages() {
    assert!(
        TORCH_STAGES.burnt > TORCH_STAGES.first
            && !is_lit(TORCH_STAGES.first)
            && !is_lit(TORCH_STAGES.burnt)
    );
}

/// A torch that burns no longer than this is left to its deadline. The clocks of the store and of
/// this process are read one after the other, and never this far apart.
const ENDS: Duration = Duration::from_secs(5);

/// What a torch has left in its stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorchTime {
    Burns { until: Instant },
    Out { left: Duration },
}

fn stage(definition: &str) -> Option<u16> {
    let stage = definition.strip_prefix(KEY)?.parse().ok()?;
    (TORCH_STAGES.first..=TORCH_STAGES.burnt)
        .contains(&stage)
        .then_some(stage)
}

const fn is_lit(stage: u16) -> bool {
    stage % 2 == 1
}

/// The torches that lie in the main backpack itself. Nothing is asked when there is none.
pub(in crate::durability) async fn read_times(
    connection: &mut PgConnection,
    carried: &ItemUseInventory,
) -> Result<BTreeMap<[u8; 16], TorchTime>, DurabilityError> {
    let torches: BTreeMap<_, _> = carried
        .backpack
        .iter()
        .flat_map(|backpack| &backpack.entries)
        .filter_map(|entry| {
            let stage = stage(&entry.item.definition.production_key)?;
            Some((entry.item.item_instance_id, stage))
        })
        .filter(|(_, stage)| *stage != TORCH_STAGES.burnt)
        .collect();
    if torches.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked = Instant::now();
    let items: Vec<&[u8]> = torches.keys().map(|item| item.as_slice()).collect();
    let rows: Vec<(String, Option<i64>, i64)> = sqlx::query_as(
        "SELECT i.item_instance_id::text, \
                c.deadline_ms - floor(extract(epoch FROM clock_timestamp())*1000)::bigint, \
                coalesce(c.remaining_ms, s.duration_ms) \
           FROM game_item_instances i \
           CROSS JOIN LATERAL game_torch_stage(i.definition_production_key) s \
           LEFT JOIN game_torch_clocks c USING (item_instance_id) \
          WHERE i.item_instance_id = ANY(SELECT encode(x,'hex')::uuid FROM unnest($1::bytea[]) x)",
    )
    .bind(items)
    .fetch_all(connection)
    .await?;
    let mut times = BTreeMap::new();
    for (item, burns, left) in rows {
        let item = uuid_text(&item)?;
        let milliseconds = |ms: i64| Duration::from_millis(u64::try_from(ms).unwrap_or(0));
        let time = match burns {
            Some(burns) => TorchTime::Burns {
                until: asked + milliseconds(burns),
            },
            None => TorchTime::Out {
                left: milliseconds(left),
            },
        };
        // A lit torch without a deadline has no owner that could end it.
        if torches.get(&item).copied().is_some_and(is_lit) == burns.is_some() {
            times.insert(item, time);
        }
    }
    Ok(times)
}

/// One torch that was lit or put out.
#[derive(Debug)]
pub struct QueuedTorch {
    command: CommandRef,
    transaction: [u8; 16],
    item: [u8; 16],
    before: String,
    /// The words of the command, which its repeat must have.
    intent: Vec<u8>,
    /// When the player was answered.
    at: Instant,
}

/// The use of `item` at `now`, and what the Character carries after it. `None` leaves it to the
/// owner: it is no torch in the main backpack itself, its time is not known, or it is almost over.
#[must_use]
pub fn plan_torch(
    carried: &ItemUseInventory,
    item: [u8; 16],
    (command, intent): (CommandRef, Vec<u8>),
    transaction: [u8; 16],
    now: Instant,
) -> Option<(QueuedTorch, ItemUseInventory)> {
    let mut after = carried.clone();
    let torch = after
        .backpack
        .as_mut()?
        .entries
        .iter_mut()
        .map(|entry| &mut entry.item)
        .find(|held| held.item_instance_id == item)?;
    let definition = &mut torch.definition;
    let known = definition.family == "Item"
        && definition.revision_ref == "definition-r1"
        && torch.quantity == 1
        && (1..=MAX_USE_INTENT_BYTES).contains(&intent.len());
    let stage =
        stage(&definition.production_key).filter(|stage| known && *stage != TORCH_STAGES.burnt)?;
    let (next, time) = match carried.torches.get(&item)? {
        TorchTime::Out { left } if !is_lit(stage) => (
            stage + 1,
            TorchTime::Burns {
                until: now.checked_add(*left)?,
            },
        ),
        TorchTime::Burns { until } if is_lit(stage) => (
            stage - 1,
            TorchTime::Out {
                left: until
                    .checked_duration_since(now)
                    .filter(|left| *left > ENDS)?,
            },
        ),
        TorchTime::Out { .. } | TorchTime::Burns { .. } => return None,
    };
    let before = std::mem::replace(&mut definition.production_key, format!("{KEY}{next}"));
    after.torches.insert(item, time);
    let queued = QueuedTorch {
        command,
        transaction,
        item,
        before,
        intent,
        at: now,
    };
    Some((queued, after))
}

impl QueuedItemWrite for QueuedTorch {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            let fence = &context.fence;
            match assert_item_only_fence(tx, fence, &context.node).await? {
                Ok(_) => {}
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error.into()),
                Err(_) => return Err(QueuedItemError::Refused),
            }
            let session = self.command.game_session_id();
            if session != fence.game_session_id {
                return Err(QueuedItemError::Refused);
            }
            // The clock of the store and that of this process may differ, so only the time since
            // the action is taken from here.
            let age = i64::try_from(self.at.elapsed().as_millis())
                .map_err(|_| QueuedItemError::Refused)?;
            let result: i16 = sqlx::query_scalar(
                "SELECT game_torch_use_at(encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                   $3::text::numeric, $4, $5::text::numeric, $6::text::numeric, \
                   encode($7,'hex')::uuid, $8, GREATEST( \
                     floor(extract(epoch FROM clock_timestamp())*1000)::bigint - $9, \
                     (SELECT max(occurred_at_ms) FROM game_torch_transitions \
                       WHERE item_instance_id = encode($1,'hex')::uuid)))",
            )
            .bind(self.item.as_slice())
            .bind(session.as_bytes().as_slice())
            .bind(self.command.command_id().get().to_string())
            .bind(self.intent.as_slice())
            .bind(fence.scope_ownership_generation.get().to_string())
            .bind(fence.connection_generation.get().to_string())
            .bind(self.transaction.as_slice())
            .bind(&self.before)
            .bind(age)
            .fetch_one(&mut ***tx)
            .await?;
            if result == 1 {
                Ok(())
            } else {
                Err(QueuedItemError::Refused)
            }
        })
    }
}

#[cfg(test)]
#[path = "queued_tests.rs"]
mod tests;
