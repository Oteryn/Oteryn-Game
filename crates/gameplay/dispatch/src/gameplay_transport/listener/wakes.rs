//! One waker for each connection of the shared listener task. A wake says which connection it
//! is for, so the listener polls that one and not every other player's as well.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::task::{Context, Poll, Wake, Waker};

/// The waker of the listener task itself, as its last poll gave it.
#[derive(Default)]
struct Listener(Mutex<Option<Waker>>);

impl Listener {
    fn wake(&self) {
        // Wake outside the lock: a waker may run foreign code.
        let waker = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct OwnWake {
    woken: AtomicBool,
    listener: Arc<Listener>,
}

impl Wake for OwnWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        // Whoever set the mark wakes the listener; until its poll takes the mark, one is enough.
        if !self.woken.swap(true, Ordering::AcqRel) {
            self.listener.wake();
        }
    }
}

/// Gives every tracked item its own waker.
#[derive(Default)]
pub(super) struct Wakes {
    listener: Arc<Listener>,
}

impl Wakes {
    /// Every poll of the listener starts here, before it looks at any item. A wake that came
    /// before marked its item, and a later one finds the new waker, so none is lost.
    pub(super) fn listen(&self, context: &Context<'_>) {
        let mut listener = self
            .listener
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !listener
            .as_ref()
            .is_some_and(|waker| waker.will_wake(context.waker()))
        {
            *listener = Some(context.waker().clone());
        }
    }

    /// The first [`Tracked::poll_woken`] always polls the item.
    pub(super) fn track<T>(&self, item: T) -> Tracked<T> {
        let own = Arc::new(OwnWake {
            woken: AtomicBool::new(true),
            listener: Arc::clone(&self.listener),
        });
        Tracked {
            item,
            waker: Waker::from(Arc::clone(&own)),
            own,
        }
    }
}

pub(super) struct Tracked<T> {
    item: T,
    own: Arc<OwnWake>,
    waker: Waker,
}

impl<T> Tracked<T> {
    /// Polls the item with its own waker if it was woken since its last poll.
    pub(super) fn poll_woken<R>(
        &mut self,
        poll: impl FnOnce(&mut T, &mut Context<'_>) -> Poll<R>,
    ) -> Poll<R> {
        // The mark is taken before the poll: a wake during it counts for the next one.
        if !self.own.woken.swap(false, Ordering::AcqRel) {
            return Poll::Pending;
        }
        poll(&mut self.item, &mut Context::from_waker(&self.waker))
    }
}

#[cfg(test)]
#[path = "wakes_tests.rs"]
mod tests;
