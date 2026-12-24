//! What one cast's transaction has read before its owner takes the Channel guards. The guarded
//! span answers from here, so no Channel guard waits for the database.
//!
//! The party rows and the session rows of its members stay locked by the transaction that read
//! them, so a second read in that transaction could only give the same answer. The taints are one
//! sample, as they are for a read in place.
use super::*;
use crate::durability::admission_journal::party_target_binding::{
    CurrentPartyPresence, CurrentVisibleActorObservation,
};
use crate::durability::quest_state::soul_war::{
    CurrentSoulWarTaintFacts, read_current_soul_war_taints_for_observations,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, PartySnapshot};
use std::collections::BTreeSet;
use std::sync::{MutexGuard, PoisonError};

/// The tiles by `(x, y, floor)`, and whether a player was asked about.
type NotedReads = (BTreeSet<(i32, i32, i16)>, bool);

#[derive(Default)]
pub(super) struct KeptReads {
    party: Option<PartySnapshot>,
    characters: Vec<(ExactActorRef, GameSessionId, [u8; 16])>,
    taints: Option<(CurrentVisibleActorObservation, CurrentSoulWarTaintFacts)>,
    /// `Some`: what is missing is noted here instead of being read in place.
    missing: Option<NotedReads>,
}

/// What one guarded span asked for and did not find.
pub struct MissingReads {
    pub tiles: Vec<crate::foundation::MovementLocalPosition>,
}

impl SpellItemAuthority {
    fn kept(&self) -> MutexGuard<'_, KeptReads> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::durability) fn kept_party(&self) -> Option<PartySnapshot> {
        self.kept().party.clone()
    }

    pub(in crate::durability) fn kept_party_character(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<[u8; 16]> {
        self.kept()
            .characters
            .iter()
            .find(|(kept, of, _)| *kept == actor && *of == session)
            .map(|(_, _, character)| *character)
    }

    pub(super) fn kept_taints(
        &self,
        runtime: &ChannelRuntimeV1,
        caster: ExactActorRef,
    ) -> Option<CurrentSoulWarTaintFacts> {
        self.kept()
            .taints
            .as_ref()
            .filter(|(observed, facts)| facts.actor == caster && observed.matches(runtime))
            .map(|(_, facts)| *facts)
    }

    /// From here a missing tile or player is noted, not read, until [`Self::take_missing_reads`].
    pub fn note_missing_reads(&self) {
        self.kept().missing = Some((BTreeSet::new(), false));
    }

    /// `true`: the tile is noted and the caller has to refuse this preparation.
    pub fn note_missing_tile(&self, position: crate::foundation::MovementLocalPosition) -> bool {
        match self.kept().missing.as_mut() {
            Some((tiles, _)) => {
                tiles.insert((position.x, position.y, position.floor));
                true
            }
            None => false,
        }
    }

    /// As [`Self::note_missing_tile`], for a player the PvP rule was asked about.
    pub fn note_missing_player(&self) -> bool {
        match self.kept().missing.as_mut() {
            Some((_, player)) => {
                *player = true;
                true
            }
            None => false,
        }
    }

    /// Ends the noting. `Some`: the preparation refused for want of a read, whatever it answered.
    pub fn take_missing_reads(&self) -> Option<MissingReads> {
        let (tiles, player) = self.kept().missing.take()?;
        (player || !tiles.is_empty()).then(|| MissingReads {
            tiles: tiles
                .into_iter()
                .map(|(x, y, floor)| crate::foundation::MovementLocalPosition { x, y, floor })
                .collect(),
        })
    }
}

/// Reads the caster's World party for this cast. `present` are the other players of the Channel
/// with the Character the runtime binds them to; only party members are looked up.
pub async fn keep_world_party_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    present: &[(CurrentPartyPresence, [u8; 16])],
) -> Result<()> {
    let party =
        crate::durability::world_party::read_world_party_in_transaction(tx, authority).await?;
    let mut characters = Vec::new();
    for (presence, bound) in present {
        if !party
            .members
            .iter()
            .any(|member| member.character == *bound)
        {
            continue;
        }
        if let Some(character) = presence
            .read_current_character_in_scope(
                tx,
                root,
                authority.runtime_scope,
                authority.ownership_generation,
            )
            .await?
        {
            let (actor, session) = presence.actor_session();
            characters.push((actor, session, character));
        }
    }
    let mut kept = authority.kept();
    kept.party = Some(party);
    kept.characters = characters;
    Ok(())
}

/// Reads the caster's Soul War taints for this cast.
pub async fn keep_soul_war_caster_taints_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    observed: CurrentVisibleActorObservation,
) -> Result<()> {
    let facts = read_current_soul_war_taints_for_observations(
        tx,
        &authority.root,
        &authority.read_scope().source_read_scope(),
        std::slice::from_ref(&observed),
    )
    .await?;
    let [fact] = facts.as_slice() else {
        return Err(DurabilityError::InvalidStoredState.into());
    };
    if fact.character != authority.character
        || (fact.actor, fact.session) != observed.actor_session()
        || fact.session != authority.command.game_session_id()
    {
        return Err(DurabilityError::Unavailable.into());
    }
    authority.kept().taints = Some((observed, *fact));
    Ok(())
}
