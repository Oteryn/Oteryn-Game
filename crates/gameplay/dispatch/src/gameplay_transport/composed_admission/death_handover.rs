//! Deaths whose settlement met a busy write connection, settled beside the players' connections.
//!
//! A settlement needs about ten passes in a row. The cadence of a dead player's connection makes
//! them once and then goes on serving that connection. A refused settlement is handed over to
//! the Channel, which waits in the queue of the write connection for it.
use super::*;
use std::sync::{Arc, Mutex as LeafMutex};
use tokio::sync::Mutex as TurnMutex;

/// One turn of one death: the identity of its lethal delta, or its settlement and respawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HandedDeath {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) generation: u64,
    pub(super) death: actor_spell::PlayerDeath,
    pub(super) lethal: bool,
}

#[derive(Debug)]
struct Entry {
    death: HandedDeath,
    /// The Channel's owner has taken the entry.
    taken: bool,
    /// The resolved identity of the lethal delta, kept for the connection's next cadence.
    identity: Option<Option<[u8; 16]>>,
    /// Held during each turn, so a release waits for the end of the running one.
    turn: Arc<TurnMutex<()>>,
}

#[derive(Debug, Default)]
struct Book {
    /// Whether the Channel's owner runs. Without it nothing is handed over.
    served: bool,
    entries: Vec<Entry>,
}

/// What the cadence of a dead player's connection does with its turn.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HandedTurn {
    /// Nothing is handed over: the cadence makes its own attempt.
    Own,
    /// The Channel's owner still settles this death.
    Pending,
    /// The Channel's owner resolved the identity of the lethal delta.
    Identity(Option<[u8; 16]>),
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
                identity: None,
                turn: Arc::default(),
            });
        }
        drop(book);
        self.handed.notify_one();
    }

    /// What happened to an earlier turn of `death`. An answer is given once.
    pub(super) fn turn(&self, death: HandedDeath) -> HandedTurn {
        let mut book = self.book();
        let Some(index) = book.entries.iter().position(|entry| {
            entry.death.session == death.session && entry.death.death == death.death
        }) else {
            return HandedTurn::Own;
        };
        let Some(identity) = book.entries[index].identity else {
            return HandedTurn::Pending;
        };
        book.entries.swap_remove(index);
        if death.lethal {
            HandedTurn::Identity(identity)
        } else {
            HandedTurn::Own
        }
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

    fn finish(&self, death: HandedDeath, identity: Option<Option<[u8; 16]>>) {
        let mut book = self.book();
        if identity.is_none() {
            book.entries.retain(|entry| entry.death != death);
        } else if let Some(entry) = book.entries.iter_mut().find(|entry| entry.death == death) {
            entry.identity = identity;
        }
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
        let identity = match death.actor.runtime_scope() {
            crate::foundation::RuntimeScopeRefV1::Instance { .. } => {
                match self.activity_runtimes.connection(death.session) {
                    Some(admitted) if admitted.runtime_actor == Some(death.actor) => {
                        match self.resolve_runtime_view(admitted).await {
                            Ok(Some(view)) => view.handed_death_turns(death, &turn).await,
                            Ok(None) | Err(()) => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => self.handed_death_turns(death, &turn).await,
        };
        self.states.death_handovers.finish(death, identity);
    }

    /// Repeats the turn until it has an outcome, is refused for another reason than a busy
    /// connection, or the recovery window ends. The wait between two turns holds nothing. A
    /// repeat is what the next cadence would do: it replays the same occurrence, whose receipt
    /// lets the loss commit only once. Only the identity of a lethal delta has an answer: a
    /// respawn shows in the vitals the connection observes next.
    async fn handed_death_turns(
        &self,
        handed: HandedDeath,
        turn: &TurnMutex<()>,
    ) -> Option<Option<[u8; 16]>> {
        let HandedDeath {
            actor,
            session,
            generation,
            death,
            lethal,
        } = handed;
        crate::durability::DurabilityRoot::with_holder_owner(Box::pin(async move {
            let budget = AdmissionRetryBudget::for_root(&session, self.root);
            loop {
                let running = turn.lock().await;
                if !self.states.death_handovers.wanted(handed) {
                    return None;
                }
                // The wait held nothing: the actor can have left, or its connection been replaced.
                {
                    let (runtime, states) = self.runtime_with_spell_states().await;
                    if !super::super::resting_area::current_vitals_owner(
                        &runtime, &states, actor, session, generation,
                    ) || states.player_death(&runtime, actor, session) != Some(death)
                    {
                        return None;
                    }
                }
                let (settled, refused) =
                    crate::durability::observe_checkout_refusal(Box::pin(async {
                        if lethal {
                            return self
                                .lethal_vitals_occurrence(actor, session, death)
                                .await
                                .map(Some);
                        }
                        self.end_death_summons(actor, session, death)
                            .await
                            .ok_or(())?;
                        self.respawn_after_death(actor, session, death)
                            .await
                            .map(|_| None)
                            .ok_or(())
                    }))
                    .await;
                drop(running);
                if let Ok(identity) = settled {
                    return identity;
                }
                if refused.is_none()
                    || !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                {
                    return None;
                }
            }
        }))
        .await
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

    fn death(lethal: bool) -> HandedDeath {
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
            lethal,
        }
    }

    /// Without an owner the cadence keeps its own attempts, also after an owner ended.
    #[test]
    fn a_death_is_handed_over_only_to_a_running_owner() {
        let handovers = DeathHandovers::default();
        handovers.hand(death(false));
        assert_eq!(handovers.turn(death(false)), HandedTurn::Own);
        let served = handovers.serve();
        handovers.hand(death(false));
        assert_eq!(handovers.turn(death(false)), HandedTurn::Pending);
        drop(served);
        assert_eq!(handovers.turn(death(false)), HandedTurn::Own);
    }

    /// One owner takes the death, and its answer reaches the lethal delta exactly once.
    #[test]
    fn the_identity_of_a_lethal_delta_is_answered_once() {
        let handovers = DeathHandovers::default();
        let _served = handovers.serve();
        handovers.hand(death(true));
        handovers.hand(death(true));
        assert!(handovers.take().is_some());
        assert!(handovers.take().is_none(), "the same death is one entry");
        assert_eq!(handovers.turn(death(true)), HandedTurn::Pending);
        handovers.finish(death(true), Some(Some(id(4))));
        assert_eq!(
            handovers.turn(death(true)),
            HandedTurn::Identity(Some(id(4)))
        );
        assert_eq!(handovers.turn(death(true)), HandedTurn::Own);

        // A settlement that ended without an answer gives the death back.
        handovers.hand(death(false));
        handovers.finish(death(false), None);
        assert_eq!(handovers.turn(death(false)), HandedTurn::Own);
    }

    /// A release of the player takes its death back and begins after the running turn.
    #[tokio::test]
    async fn a_release_waits_for_the_running_turn() {
        let handovers = DeathHandovers::default();
        let _served = handovers.serve();
        handovers.hand(death(false));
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
