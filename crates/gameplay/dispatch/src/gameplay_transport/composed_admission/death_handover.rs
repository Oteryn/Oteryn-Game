//! Deaths whose settlement met a busy write connection, settled beside the players' connections.
//!
//! A settlement needs about ten passes in a row. The cadence of a dead player's connection makes
//! them once and then goes on serving that connection. A refused settlement is handed over to
//! the Channel, which waits in the queue of the write connection for it.
use super::*;
use std::sync::{Arc, Mutex as LeafMutex};
use tokio::sync::Mutex as TurnMutex;

/// One death whose settlement and respawn are still to be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HandedDeath {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) generation: u64,
    pub(super) death: actor_spell::PlayerDeath,
}

#[derive(Debug)]
struct Entry {
    death: HandedDeath,
    /// The Channel's owner has taken the entry.
    taken: bool,
    /// Held during each turn, so a release waits for the end of the running one.
    turn: Arc<TurnMutex<()>>,
}

#[derive(Debug, Default)]
struct Book {
    /// Whether the Channel's owner runs. Without it nothing is handed over.
    served: bool,
    entries: Vec<Entry>,
}

/// The handed-over deaths of a Channel and of its activity scopes. The book is a leaf lock,
/// never held across an await.
#[derive(Debug, Default)]
pub(in crate::gameplay_transport) struct DeathHandovers {
    book: LeafMutex<Book>,
    handed: tokio::sync::Notify,
}

/// Marks the Channel's owner as running. Its end gives every death back to the cadences.
struct Served<'a>(&'a DeathHandovers);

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

    fn serve(&self) -> Served<'_> {
        self.book().served = true;
        Served(self)
    }

    /// Hands a refused turn over. While no owner runs the next cadence makes it again.
    pub(super) fn hand(&self, death: HandedDeath) {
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
    pub(super) fn settling(&self, death: HandedDeath) -> bool {
        self.book()
            .entries
            .iter()
            .any(|entry| entry.death.session == death.session && entry.death.death == death.death)
    }

    fn take(&self) -> Option<(HandedDeath, Arc<TurnMutex<()>>)> {
        let mut book = self.book();
        let entry = book.entries.iter_mut().find(|entry| !entry.taken)?;
        entry.taken = true;
        Some((entry.death, Arc::clone(&entry.turn)))
    }

    fn wanted(&self, death: HandedDeath) -> bool {
        self.book().entries.iter().any(|entry| entry.death == death)
    }

    fn finish(&self, death: HandedDeath) {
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

    pub(in crate::gameplay_transport) fn forget(&self, session: GameSessionId) {
        let _ = self.withdraw(session);
    }

    /// Takes the deaths of `session` back for its release and waits for the end of a running turn.
    pub(super) async fn release(&self, session: GameSessionId) {
        let turn = self.withdraw(session);
        if let Some(turn) = turn {
            drop(turn.lock().await);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Settles the handed-over deaths of this Channel and of its activity scopes, each as an
    /// owner of its own in the queue of the write connection. Runs until it is dropped.
    pub(in crate::gameplay_transport) async fn run_handed_deaths(&self) {
        let handovers = &self.states.death_handovers;
        let _served = handovers.serve();
        let mut running: Vec<std::pin::Pin<Box<dyn Future<Output = ()> + '_>>> = Vec::new();
        loop {
            while let Some((death, turn)) = handovers.take() {
                running.push(Box::pin(self.settle_handed_death(death, turn)));
            }
            let mut handed = pin!(handovers.handed.notified());
            poll_fn(|context| {
                running.retain_mut(|settlement| settlement.as_mut().poll(context).is_pending());
                handed.as_mut().poll(context)
            })
            .await;
        }
    }

    async fn settle_handed_death(&self, death: HandedDeath, turn: Arc<TurnMutex<()>>) {
        match death.actor.runtime_scope() {
            crate::foundation::RuntimeScopeRefV1::Instance { .. } => {
                match self.activity_runtimes.connection(death.session) {
                    Some(admitted) if admitted.runtime_actor == Some(death.actor) => {
                        if let Ok(Some(view)) = self.resolve_runtime_view(admitted).await {
                            view.handed_death_turns(death, &turn).await;
                        }
                    }
                    _ => {}
                }
            }
            _ => self.handed_death_turns(death, &turn).await,
        }
        self.states.death_handovers.finish(death);
    }

    /// Repeats the turn until it has an outcome, is refused for another reason than a busy
    /// connection, or the recovery window ends. The wait between two turns holds nothing. A
    /// repeat is what the next cadence would do: it replays the same occurrence, whose receipt
    /// lets the loss commit only once. The respawn shows in the vitals the connection observes
    /// next.
    async fn handed_death_turns(&self, handed: HandedDeath, turn: &TurnMutex<()>) {
        let HandedDeath {
            actor,
            session,
            generation,
            death,
        } = handed;
        crate::durability::DurabilityRoot::with_holder_owner(Box::pin(async move {
            let budget = AdmissionRetryBudget::for_root(&session, self.root);
            loop {
                let running = turn.lock().await;
                if !self.states.death_handovers.wanted(handed) {
                    return;
                }
                // The wait held nothing: the actor can have left, or its connection been replaced.
                {
                    let (runtime, states) = self.runtime_with_spell_states().await;
                    if !super::super::resting_area::current_vitals_owner(
                        &runtime, &states, actor, session, generation,
                    ) || states.player_death(&runtime, actor, session) != Some(death)
                    {
                        return;
                    }
                }
                let (settled, refused) =
                    crate::durability::observe_checkout_refusal(Box::pin(async {
                        self.end_death_summons(actor, session, death).await?;
                        self.respawn_after_death(actor, session, death).await
                    }))
                    .await;
                drop(running);
                if settled.is_some()
                    || refused.is_none()
                    || !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                {
                    return;
                }
            }
        }))
        .await;
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::durability::character_death::PlayerDeathOccurrence;
    use crate::foundation::{ChannelId, MovementLocalPosition, WorldId};

    fn id(tag: u8) -> [u8; 16] {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70 | (tag & 0x0f);
        bytes[8] = 0x80 | (tag & 0x3f);
        bytes
    }

    fn death() -> HandedDeath {
        HandedDeath {
            actor: ExactActorRef::transport_fixture(
                WorldId::decode(&id(1)).expect("world"),
                ChannelId::decode(&id(2)).expect("channel"),
            ),
            session: GameSessionId::decode(&id(3)).expect("session"),
            generation: 1,
            death: actor_spell::PlayerDeath {
                public_cause: None,
                occurrence: PlayerDeathOccurrence::from_bytes(id(4)).expect("occurrence"),
                cell: MovementLocalPosition {
                    x: 1,
                    y: 2,
                    floor: 7,
                },
            },
        }
    }

    /// Without an owner the cadence keeps its own attempts, also after an owner ended.
    #[test]
    fn a_death_is_handed_over_only_to_a_running_owner() {
        let handovers = DeathHandovers::default();
        handovers.hand(death());
        assert!(!handovers.settling(death()));
        let served = handovers.serve();
        handovers.hand(death());
        assert!(handovers.settling(death()));
        drop(served);
        assert!(!handovers.settling(death()));
    }

    /// One owner takes the death, and its end gives the death back to the cadence.
    #[test]
    fn a_handed_death_is_settled_by_one_owner() {
        let handovers = DeathHandovers::default();
        let _served = handovers.serve();
        handovers.hand(death());
        handovers.hand(death());
        assert!(handovers.take().is_some());
        assert!(handovers.take().is_none(), "the same death is one entry");
        assert!(handovers.settling(death()));
        handovers.finish(death());
        assert!(!handovers.settling(death()));
    }

    /// A release of the player takes its death back and begins after the running turn.
    #[tokio::test]
    async fn a_release_waits_for_the_running_turn() {
        let handovers = DeathHandovers::default();
        let _served = handovers.serve();
        handovers.hand(death());
        let (taken, turn) = handovers.take().expect("the handed death");
        let running = turn.lock().await;
        let mut release = pin!(handovers.release(taken.session));
        assert!(
            poll_fn(|context| Poll::Ready(release.as_mut().poll(context).is_pending())).await,
            "a turn is running"
        );
        assert!(!handovers.wanted(taken), "no further turn starts");
        drop(running);
        release.await;
    }
}
