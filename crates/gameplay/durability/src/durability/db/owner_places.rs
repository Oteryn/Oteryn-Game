//! The queue of each account and character for the work that a commit still owes to live memory
//! (5.7 of the parallel durability design).
//!
//! With several write connections two passes of one player can commit in one order and reach
//! memory in the other. A task that puts the result of a shared pass into memory therefore takes
//! a place before it asks for the pass and leaves it when memory has the result. Places are
//! served in arrival order, and a task takes the places of all its owners at once, so no two
//! tasks wait for each other. A background save takes none: it returns only the revision that is
//! stored now.
use super::pass_locks::{PassKey, PassKeys};
use super::{DurabilityRoot, holder_wait_forbidden};
use crate::durability::{DurabilityError, HolderBusy};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;
use tokio::time::Instant;

#[derive(Default)]
struct Line {
    next: u64,
    waiting: VecDeque<(u64, PassKeys)>,
}

#[derive(Default)]
pub(super) struct OwnerPlaces {
    line: Mutex<Line>,
    left: Notify,
}

/// The place of one task, left when it is dropped.
#[must_use = "the next result of these owners may reach memory once the place is dropped"]
pub struct OwnerPlace(Option<(Arc<OwnerPlaces>, u64)>);

impl Drop for OwnerPlace {
    fn drop(&mut self) {
        let Some((places, number)) = self.0.take() else {
            return;
        };
        if let Ok(mut line) = places.line.lock() {
            line.waiting.retain(|(waiting, _)| *waiting != number);
        }
        places.left.notify_waiters();
    }
}

impl OwnerPlaces {
    fn enter(places: &Arc<Self>, keys: PassKeys) -> Result<(OwnerPlace, u64), DurabilityError> {
        let mut line = places
            .line
            .lock()
            .map_err(|_| DurabilityError::RootTaskFailed)?;
        let number = line.next;
        line.next += 1;
        line.waiting.push_back((number, keys));
        drop(line);
        Ok((OwnerPlace(Some((Arc::clone(places), number))), number))
    }

    /// Nobody with one of these owners came before `number`.
    fn first(&self, number: u64) -> Result<bool, DurabilityError> {
        let line = self
            .line
            .lock()
            .map_err(|_| DurabilityError::RootTaskFailed)?;
        let own = line.waiting.iter().find(|(waiting, _)| *waiting == number);
        let (_, keys) = own.ok_or(DurabilityError::RootTaskFailed)?;
        Ok(!line
            .waiting
            .iter()
            .take_while(|(waiting, _)| *waiting != number)
            .any(|(_, before)| before.iter().any(|key| keys.contains(key))))
    }

    async fn take(
        places: &Arc<Self>,
        keys: PassKeys,
        deadline: Instant,
    ) -> Result<OwnerPlace, DurabilityError> {
        let (place, number) = Self::enter(places, keys)?;
        loop {
            let mut left = std::pin::pin!(places.left.notified());
            left.as_mut().enable();
            if places.first(number)? {
                return Ok(place);
            }
            if holder_wait_forbidden() || tokio::time::timeout_at(deadline, left).await.is_err() {
                // Dropping the place lets the ones behind it go on.
                return Err(DurabilityError::HolderBusy(HolderBusy(())));
            }
        }
    }
}

impl DurabilityRoot {
    /// Wait until no earlier task still brings a result of this player into memory. Take the
    /// place before the pass and drop it when memory has the result. With one write connection
    /// the results come back in commit order anyway, so the place is free at once.
    pub async fn player_place(
        &self,
        account: [u8; 16],
        character: [u8; 16],
        deadline: Instant,
    ) -> Result<OwnerPlace, DurabilityError> {
        if !self.has_write_lanes() {
            return Ok(OwnerPlace(None));
        }
        let keys = PassKeys::new([PassKey::Account(account), PassKey::Character(character)]);
        OwnerPlaces::take(&self.owner_places, keys, deadline).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn keys(ids: &[u8]) -> PassKeys {
        PassKeys::new(ids.iter().map(|id| PassKey::Character([*id; 16])))
    }

    #[tokio::test(start_paused = true)]
    async fn a_later_result_of_one_character_waits_until_memory_has_the_earlier_one()
    -> Result<(), DurabilityError> {
        let places = Arc::<OwnerPlaces>::default();
        let end = Instant::now() + Duration::from_secs(5);
        let memory = Mutex::new(Vec::new());
        let note = |result| {
            memory
                .lock()
                .map_err(|_| DurabilityError::RootTaskFailed)
                .map(|mut memory| memory.push(result))
        };
        let earlier = OwnerPlaces::take(&places, keys(&[1, 2]), end).await?;
        tokio::try_join!(
            async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                note("first")?;
                drop(earlier);
                Ok(())
            },
            async {
                let _place = OwnerPlaces::take(&places, keys(&[2, 3]), end).await?;
                note("second")
            },
            async {
                tokio::task::yield_now().await;
                // It shares an owner only with the one that waits, and still goes behind it.
                let _place = OwnerPlaces::take(&places, keys(&[3]), end).await?;
                note("third")
            },
            async {
                let _place = OwnerPlaces::take(&places, keys(&[4]), end).await?;
                note("another character")
            },
        )?;
        let memory = memory
            .into_inner()
            .map_err(|_| DurabilityError::RootTaskFailed)?;
        assert_eq!(memory, ["another character", "first", "second", "third"]);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn a_place_that_does_not_come_in_time_is_busy_and_leaves_the_queue()
    -> Result<(), DurabilityError> {
        let places = Arc::<OwnerPlaces>::default();
        let held = OwnerPlaces::take(&places, keys(&[1]), Instant::now()).await?;
        let late = OwnerPlaces::take(
            &places,
            keys(&[1]),
            Instant::now() + Duration::from_millis(50),
        )
        .await;
        assert!(matches!(late, Err(DurabilityError::HolderBusy(_))));
        drop(held);
        let _next = OwnerPlaces::take(&places, keys(&[1]), Instant::now()).await?;
        Ok(())
    }
}
