//! Core part of `gameplay_transport::composed_admission::death_handover`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::sync::Arc;
use std::sync::Mutex as LeafMutex;
use tokio::sync::Mutex as TurnMutex;

/// One death whose settlement and respawn are still to be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandedDeath {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub generation: u64,
    pub death: actor_spell::PlayerDeath,
}

#[derive(Debug)]
pub struct Entry {
    pub death: HandedDeath,
    /// The Channel's owner has taken the entry.
    pub taken: bool,
    /// Held during each turn, so a release waits for the end of the running one.
    pub turn: Arc<TurnMutex<()>>,
}

#[derive(Debug, Default)]
pub struct Book {
    /// Whether the Channel's owner runs. Without it nothing is handed over.
    pub served: bool,
    entries: Vec<Entry>,
}

/// The handed-over deaths of a Channel and of its activity scopes. The book is a leaf lock,
/// never held across an await.
#[derive(Debug, Default)]
pub struct DeathHandovers {
    book: LeafMutex<Book>,
    pub handed: tokio::sync::Notify,
}

/// Marks the Channel's owner as running. Its end gives every death back to the cadences.
pub struct Served<'a>(&'a DeathHandovers);

impl Drop for Served<'_> {
    fn drop(&mut self) {
        let mut book = self.0.book();
        book.served = false;
        book.entries.clear();
    }
}

impl DeathHandovers {
    fn book(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn serve(&self) -> Served<'_> {
        self.book().served = true;
        Served(self)
    }

    /// Hands a refused turn over. While no owner runs the next cadence makes it again.
    pub fn hand(&self, death: HandedDeath) {
        let mut book = self.book();
        if !book.served {
            return;
        }
        if !book.entries.iter().any(|entry| entry.death == death) {
            book.entries.push(Entry {
                death,
                taken: false,
                turn: Arc::default(),
            });
        }
        drop(book);
        self.handed.notify_one();
    }

    /// Whether the Channel's owner still settles this death. Otherwise the cadence makes its own
    /// attempt.
    pub fn settling(&self, death: HandedDeath) -> bool {
        self.book()
            .entries
            .iter()
            .any(|entry| entry.death.session == death.session && entry.death.death == death.death)
    }

    pub fn take(&self) -> Option<(HandedDeath, Arc<TurnMutex<()>>)> {
        let mut book = self.book();
        let entry = book.entries.iter_mut().find(|entry| !entry.taken)?;
        entry.taken = true;
        Some((entry.death, Arc::clone(&entry.turn)))
    }

    pub fn wanted(&self, death: HandedDeath) -> bool {
        self.book().entries.iter().any(|entry| entry.death == death)
    }

    pub fn finish(&self, death: HandedDeath) {
        self.book().entries.retain(|entry| entry.death != death);
    }

    /// Takes the deaths of `session` back and returns what its running turn holds.
    fn withdraw(&self, session: GameSessionId) -> Option<Arc<TurnMutex<()>>> {
        let mut book = self.book();
        let index = book
            .entries
            .iter()
            .position(|entry| entry.death.session == session)?;
        let turn = book.entries.swap_remove(index).turn;
        book.entries.retain(|entry| entry.death.session != session);
        Some(turn)
    }

    pub fn forget(&self, session: GameSessionId) {
        let _ = self.withdraw(session);
    }

    /// Takes the deaths of `session` back for its release and waits for the end of a running turn.
    pub async fn release(&self, session: GameSessionId) {
        let turn = self.withdraw(session);
        if let Some(turn) = turn {
            drop(turn.lock().await);
        }
    }
}
