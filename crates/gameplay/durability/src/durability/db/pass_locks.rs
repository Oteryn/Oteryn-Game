//! What a pass that may run beside others locks, and in which order.
//!
//! An ordinary pass is alone and locks the admission relations against every other writer. A
//! shared pass names its owners instead. Its relation lock keeps out only the ordinary passes,
//! here and on another node, and one lock per owner keeps out the passes of the same owner. Both
//! are taken by [`super::lock_admission_relations`], so the same pass code serves both kinds.
use crate::durability::DurabilityError;
use crate::foundation::RuntimeScopeRefV1;
use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;

/// One owner of a shared pass. The order of the variants is the order of their locks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::durability) enum PassKey {
    Account([u8; 16]),
    Character([u8; 16]),
    Scope {
        kind: u8,
        world: [u8; 16],
        id: [u8; 16],
    },
    /// Kept in memory only: a save can hold thousands of items, and in the database an item is
    /// guarded by its row and the compare of its owner and revision.
    Item([u8; 16]),
}

impl PassKey {
    pub(in crate::durability) fn scope(scope: RuntimeScopeRefV1) -> Self {
        match scope {
            RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            } => Self::Scope {
                kind: 1,
                world: *world_id.as_bytes(),
                id: *channel_id.as_bytes(),
            },
            RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            } => Self::Scope {
                kind: 2,
                world: *world_id.as_bytes(),
                id: instance_id,
            },
        }
    }

    /// The database lock of this owner, the same one that `lock_admission_domain` takes.
    fn bucket(&self) -> Option<i64> {
        match self {
            Self::Account(id) => Some(lock_bucket(b"account", id)),
            Self::Character(id) => Some(lock_bucket(b"character", id)),
            Self::Scope { kind, world, id } => Some(lock_bucket(
                b"runtime",
                &[&[*kind], world.as_slice(), id.as_slice()].concat(),
            )),
            Self::Item(_) => None,
        }
    }
}

/// The owners of one shared pass, sorted and without a duplicate.
#[derive(Clone, Debug)]
pub(in crate::durability) struct PassKeys(Arc<[PassKey]>);

impl PassKeys {
    pub(in crate::durability) fn new(keys: impl IntoIterator<Item = PassKey>) -> Self {
        let mut keys: Vec<PassKey> = keys.into_iter().collect();
        keys.sort_unstable();
        keys.dedup();
        Self(keys.into())
    }

    fn buckets(&self) -> Vec<i64> {
        self.0.iter().filter_map(PassKey::bucket).collect()
    }
}

/// Stable FNV-1a only chooses serialization buckets. Hash collisions may over-serialize;
/// complete typed identities remain mandatory SQL predicates.
pub(super) fn lock_bucket(domain: &[u8], key: &[u8]) -> i64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in b"oteryn-admission-v1"
        .iter()
        .chain(domain)
        .chain([0].iter())
        .chain(key)
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    i64::from_be_bytes(hash.to_be_bytes())
}

struct SharedPass {
    keys: PassKeys,
    /// Whether the open transaction holds the locks of `keys`.
    locked: Cell<bool>,
}

tokio::task_local! {
    static SHARED_PASS: SharedPass;
}

/// Runs a pass as a shared one. Only the caller that also asks the gate for a shared place may
/// use it: the relation lock of such a pass no longer keeps out other shared passes.
pub(super) fn shared<F: Future>(keys: PassKeys, pass: F) -> impl Future<Output = F::Output> {
    SHARED_PASS.scope(
        SharedPass {
            keys,
            locked: Cell::new(false),
        },
        pass,
    )
}

/// A new transaction holds none of the locks of the one before it.
pub(super) fn transaction_began() {
    let _ = SHARED_PASS.try_with(|pass| pass.locked.set(false));
}

/// A shared pass is about to commit a transaction that never took the locks of its owners.
/// Nothing would keep another shared pass of the same owner out, so it must not commit.
pub(super) fn writes_unlocked() -> bool {
    SHARED_PASS
        .try_with(|pass| !pass.locked.get())
        .unwrap_or(false)
}

/// The owners of the running pass when it is a shared one.
pub(super) fn shared_keys() -> Option<PassKeys> {
    SHARED_PASS.try_with(|pass| pass.keys.clone()).ok()
}

/// The relation lock of a shared pass and then the locks of its owners, each in the one order.
pub(super) async fn lock_shared(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    keys: &PassKeys,
    relations: &'static str,
) -> Result<(), DurabilityError> {
    sqlx::query(relations).execute(&mut **transaction).await?;
    // PostgreSQL reads the array in its order. Facts are read in later statements, because a
    // statement that waited still sees the rows from before its wait.
    sqlx::query("SELECT pg_advisory_xact_lock(owner) FROM unnest($1::bigint[]) AS owners(owner)")
        .bind(keys.buckets())
        .execute(&mut **transaction)
        .await?;
    let _ = SHARED_PASS.try_with(|pass| pass.locked.set(true));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_have_one_order_whatever_order_they_are_named_in() {
        let scope = PassKey::Scope {
            kind: 1,
            world: [1; 16],
            id: [2; 16],
        };
        let named = [
            PassKey::Item([0; 16]),
            scope,
            PassKey::Character([9; 16]),
            PassKey::Character([3; 16]),
            PassKey::Account([8; 16]),
            PassKey::Character([9; 16]),
        ];
        let keys = PassKeys::new(named);
        assert_eq!(
            keys.0.as_ref(),
            [
                PassKey::Account([8; 16]),
                PassKey::Character([3; 16]),
                PassKey::Character([9; 16]),
                scope,
                PassKey::Item([0; 16]),
            ]
        );
        assert_eq!(keys.buckets().len(), 4, "an item has no database lock");
        assert_eq!(
            keys.buckets(),
            PassKeys::new(named.into_iter().rev()).buckets()
        );
    }

    #[test]
    fn an_account_and_a_character_with_the_same_id_are_two_owners() {
        assert_ne!(
            PassKey::Account([5; 16]).bucket(),
            PassKey::Character([5; 16]).bucket()
        );
    }
}
