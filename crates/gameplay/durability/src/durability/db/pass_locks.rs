//! What a pass that may run beside others locks, and in which order.
//!
//! An ordinary pass is alone and locks the admission relations against every other writer. A
//! shared pass names its owners instead. Its relation lock keeps out only the ordinary passes,
//! here and in another process, and one lock per owner keeps out the passes of the same owner.
//! Both are taken by [`super::lock_admission_relations`], so the same pass code serves both kinds.
//!
//! Several Channel processes write into one World database, so a pass that knows its owners is a
//! shared one with one write connection too. Inside such a process the one connection still keeps
//! its passes in order; what is shared is the database. A process of an older version locks the
//! relations `EXCLUSIVE` for every pass. That conflicts with the shared mode, so the two are
//! correct beside each other and only wait more.
use super::format_trace;
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::durability::db::pass_locks::{PassKey, PassKeys};
use crate::foundation::RuntimeScopeRefV1;
use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;

/// One owner of a shared pass.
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
    /// The account of `id`, the canonical text of its UUID.
    pub(in crate::durability) fn account(id: &str) -> Option<Self> {
        let mut digits = id.chars().filter(|digit| *digit != '-');
        let mut bytes = [0_u8; 16];
        for byte in &mut bytes {
            let high = digits.next()?.to_digit(16)?;
            let low = digits.next()?.to_digit(16)?;
            *byte = u8::try_from(high * 16 + low).ok()?;
        }
        (digits.next().is_none() && format_trace(bytes) == id).then_some(Self::Account(bytes))
    }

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

    /// The owner as a stable number.
    pub(super) fn number(&self) -> u64 {
        self.bucket().map_or(0, i64::cast_unsigned)
    }

    /// The database lock of this owner, the same one that `lock_admission_domain` takes.
    fn bucket(&self) -> Option<i64> {
        match self {
            // An admission record has the account as text and locks that text.
            Self::Account(id) => Some(lock_bucket(b"account", format_trace(*id).as_bytes())),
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

    /// The one owner of a pass that locks only the rows of this Character, for example a read of
    /// the Character's own receipt that has to wait for an earlier write of the same Character.
    pub(in crate::durability) fn of_character(character: CharacterId) -> Self {
        Self::new([PassKey::Character(*character.as_bytes())])
    }

    pub(super) fn iter(&self) -> std::slice::Iter<'_, PassKey> {
        self.0.iter()
    }

    pub(in crate::durability) fn contains(&self, key: &PassKey) -> bool {
        self.0.binary_search(key).is_ok()
    }

    /// A stable number of the one owner whose passes keep one connection: the first character,
    /// else the first owner.
    pub(super) fn home(&self) -> u64 {
        self.0
            .iter()
            .find(|key| matches!(key, PassKey::Character(_)))
            .or_else(|| self.0.first())
            .map_or(0, PassKey::number)
    }

    /// The database locks in the one order that `lock_admission_domain` uses too: by the lock
    /// itself. Two owners can share a lock, so the order of the owners would not be one order.
    fn buckets(&self) -> Vec<i64> {
        let mut buckets: Vec<i64> = self.0.iter().filter_map(PassKey::bucket).collect();
        buckets.sort_unstable();
        buckets.dedup();
        buckets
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

/// Runs a pass as a shared one. The relation lock of such a pass no longer keeps out other
/// shared passes, so its caller either has a shared place of the gate or the one holder.
fn shared<F: Future>(keys: PassKeys, pass: F) -> impl Future<Output = F::Output> {
    SHARED_PASS.scope(
        SharedPass {
            keys,
            locked: Cell::new(false),
        },
        pass,
    )
}

/// Runs the pass as a shared one when it has owners.
pub(super) async fn owned<F: Future>(keys: Option<PassKeys>, pass: F) -> F::Output {
    match keys {
        Some(keys) => shared(keys, pass).await,
        None => pass.await,
    }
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
        assert!(
            keys.buckets().is_sorted_by(|left, right| left < right),
            "the locks have the order in which lock_admission_domain takes them"
        );
        assert_eq!(
            keys.buckets(),
            PassKeys::new(named.into_iter().rev()).buckets()
        );
    }

    #[test]
    fn an_account_has_the_lock_of_its_text() {
        let text = "00112233-4455-6677-8899-aabbccddeeff";
        let key = PassKey::account(text);
        assert_eq!(
            key.as_ref().and_then(PassKey::bucket),
            Some(lock_bucket(b"account", text.as_bytes()))
        );
        for other in [
            "00112233445566778899aabbccddeeff",
            "00112233-4455-6677-8899-AABBCCDDEEFF",
            "00112233-4455-6677-8899-aabbccddee",
            "",
        ] {
            assert_eq!(PassKey::account(other), None, "{other}");
        }
    }

    #[test]
    fn an_account_and_a_character_with_the_same_id_are_two_owners() {
        assert_ne!(
            PassKey::Account([5; 16]).bucket(),
            PassKey::Character([5; 16]).bucket()
        );
    }
}
