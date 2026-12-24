//! What the visibility timers of every player ask, answered from one read for the whole
//! Channel: the guilds once per second, staff enforcement in every visibility round. Only a hint: a caller without a fresh, matching answer reads as before.
use super::{ComposedFreshAdmission, Copies, OwnerCopies};
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::owner_watch::{OrdinarySession, TimerFacts, enforcement_changes};
use crate::foundation::{GameSessionId, WorldId};
use oteryn_protocol_oteryn::guild_emblem::Emblem;
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::Instant;

/// Guilds are used for this long after their read began: one missed read is bridged, no more.
const FRESH_FOR: Duration = Duration::from_secs(2);
/// A session counts as ordinary for one visibility round after the read of it began. A ban that
/// becomes due, or one committed by another process, announces itself in no other way.
const ORDINARY_FOR: Duration = Duration::from_millis(250);
/// Shorter than [`ORDINARY_FOR`] by the time a read may take before players read for themselves.
pub(super) const ORDINARY_EVERY: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(super) struct Facts {
    read: Option<Instant>,
    characters: HashMap<[u8; 16], TimerFacts>,
}

/// The sessions on which staff enforcement had nothing to say.
#[derive(Default)]
pub(super) struct Ordinary {
    /// When the read began, and the number of announced changes at that time.
    read: Option<(Instant, u64)>,
    sessions: HashMap<[u8; 16], OrdinarySession>,
}

impl Facts {
    /// The facts of the exact connection that asks.
    fn of(&self, fence: &CurrentCharacterItemFence) -> Option<&TimerFacts> {
        self.characters
            .get(fence.character_id.as_bytes())
            .filter(|facts| {
                facts.session == fence.game_session_id
                    && facts.connection_generation == fence.connection_generation.get()
            })
    }
}

fn fresh(copies: &Copies) -> Option<&Facts> {
    copies
        .facts
        .read
        .is_some_and(|started| started.elapsed() < FRESH_FOR)
        .then_some(&copies.facts)
}

impl OwnerCopies {
    pub(super) fn install_facts(&self, started: Instant, read: Vec<TimerFacts>) {
        if let Some(mut copies) = self.proven() {
            copies.facts = Facts {
                read: Some(started),
                characters: read
                    .into_iter()
                    .map(|facts| (facts.character, facts))
                    .collect(),
            };
        }
    }

    /// `started` and `changes` were taken before the read.
    pub(super) fn install_ordinary(
        &self,
        started: Instant,
        changes: u64,
        read: Vec<OrdinarySession>,
    ) {
        if let Some(mut copies) = self.proven() {
            copies.ordinary = Ordinary {
                read: Some((started, changes)),
                sessions: read
                    .into_iter()
                    .map(|session| (session.character, session))
                    .collect(),
            };
        }
    }

    /// True while no ban, disconnect order, revocation or staff right is stored for this exact
    /// connection. False also when that is not known.
    pub(in crate::gameplay_transport) fn ordinary(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> bool {
        self.proven().is_some_and(|copies| {
            copies.ordinary.read.is_some_and(|(started, changes)| {
                started.elapsed() < ORDINARY_FOR && changes == enforcement_changes()
            }) && copies
                .ordinary
                .sessions
                .get(fence.character_id.as_bytes())
                .is_some_and(|ordinary| {
                    ordinary.session == fence.game_session_id
                        && ordinary.connection_generation == fence.connection_generation.get()
                })
        })
    }

    /// The emblem of each viewed Character that is in a guild, as the observer sees it. `None`
    /// unless every one of them is known.
    pub(in crate::gameplay_transport) fn guild_emblems(
        &self,
        observer: &CurrentCharacterItemFence,
        viewed: &[[u8; 16]],
    ) -> Option<Vec<([u8; 16], Emblem)>> {
        let copies = self.proven()?;
        let facts = fresh(&copies)?;
        let own = facts.of(observer)?.guild.as_ref();
        let mut emblems = Vec::new();
        for character in viewed {
            let Some(guild) = facts.characters.get(character)?.guild.as_ref() else {
                continue;
            };
            let emblem = Emblem::relation(
                true,
                own.is_some_and(|own| own.guild == guild.guild),
                !guild.enemies.is_empty(),
                own.is_some_and(|own| own.enemies.contains(&guild.guild)),
            )?;
            emblems.push((*character, emblem));
        }
        Some(emblems)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Reads the timer facts of every positioned player once. After a failure the last ones
    /// only grow old.
    pub(in crate::gameplay_transport) async fn refresh_timer_facts(
        &self,
        world: WorldId,
    ) -> Result<(), DurabilityError> {
        let sessions = self.positioned_sessions().await?;
        if sessions.is_empty() {
            return Ok(());
        }
        let started = Instant::now();
        let read = self
            .root
            .read_timer_facts(self.character, world, &sessions)
            .await?;
        self.states.owner_copies.install_facts(started, read);
        Ok(())
    }

    /// Asks once for every positioned player whether staff enforcement has anything to say.
    pub(in crate::gameplay_transport) async fn refresh_ordinary(
        &self,
    ) -> Result<(), DurabilityError> {
        let sessions = self.positioned_sessions().await?;
        if sessions.is_empty() {
            return Ok(());
        }
        let (started, changes) = (Instant::now(), enforcement_changes());
        let read = self
            .root
            .read_ordinary_sessions(self.character, &sessions)
            .await?;
        self.states
            .owner_copies
            .install_ordinary(started, changes, read);
        Ok(())
    }

    async fn positioned_sessions(&self) -> Result<Vec<GameSessionId>, DurabilityError> {
        let runtime = self.runtime.lock().await;
        Ok(runtime
            .positioned_melee_player_census()
            .map_err(|_| DurabilityError::Unavailable)?
            .into_iter()
            .map(|(_, _, session)| session)
            .collect())
    }
}
