//! Creatures of hostile factions fight each other. Crystal monster.cpp:222-227
//! (`isEnemyFaction`), `:719-745` (`isOpponent`) and `:975-1003` (`isTarget`).
//!
//! A creature looks for an enemy only while it perceives a player, so nobody pays for a fight
//! that nobody sees, and it looks in the areas around it and not at the whole Channel.
use super::near_players::NearPlayers;
use super::profile_schedule::ScheduleList;
use super::targeting::{self, TargetCandidate};
use super::*;
use crate::foundation::ChannelRuntimeV1;

impl CreatureAiTable {
    /// The creatures of factions by area, where one of `thinking` has an enemy among creatures.
    pub(super) fn rivals(
        &mut self,
        runtime: &ChannelRuntimeV1,
        mut thinking: impl Iterator<Item = ExactActorRef>,
        now_us: u64,
    ) -> NearPlayers {
        if !thinking.any(|actor| {
            self.state(actor)
                .is_some_and(|state| state.profile.fights_creatures())
        }) {
            return NearPlayers::default();
        }
        NearPlayers::new(self.entries.of_factions().filter_map(|entry| {
            let actor = entry.state.actor;
            let health = runtime
                .live_creature_health(actor)
                .filter(|health| *health > 0)?;
            let position = runtime.read_actor_position(actor).ok()?;
            (position.context() == runtime.pinned_movement_context()).then(|| TargetCandidate {
                actor,
                position: position.position(),
                eligible: true,
                invisible: runtime
                    .actor_conditions(actor, None)
                    .is_ok_and(|conditions| conditions.invisible_at(now_us)),
                recifar_disguise: false,
                health,
                damage: 0,
            })
        }))
    }

    /// Adds the enemies `actor` perceives to the candidates of its think, and refuses it the
    /// players its faction leaves alone.
    pub(super) fn add_rivals(
        &self,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        rivals: &NearPlayers,
        candidates: &mut Vec<TargetCandidate>,
    ) {
        let Some(state) = self.state(actor) else {
            return;
        };
        let profile = &state.profile;
        if !profile.fights_players() {
            for candidate in &mut *candidates {
                candidate.eligible = false;
            }
        }
        if candidates.is_empty() || !profile.fights_creatures() {
            return;
        }
        candidates.extend(
            rivals
                .around(at)
                .filter(|rival| {
                    targeting::perceives(profile.is_native(), at, rival.position)
                        && self.are_enemies(actor, rival.actor)
                })
                .copied(),
        );
    }

    /// Whether the faction of the wild creature `actor` fights the one of the wild `other`.
    #[must_use]
    pub fn are_enemies(&self, actor: ExactActorRef, other: ExactActorRef) -> bool {
        self.state(actor)
            .zip(self.state(other))
            .is_some_and(|(state, other)| {
                state.companion.is_none()
                    && other.companion.is_none()
                    && state.profile.enemy_of(&other.profile)
            })
    }

    /// Whether an area spell of the wild `actor` hurts the creature `other`. Crystal
    /// combat.cpp:542-560: any monster hurts the summons of players, unless its faction leaves
    /// players alone, and only an enemy faction hurts a wild creature.
    #[must_use]
    pub fn hurts(&self, actor: ExactActorRef, other: ExactActorRef) -> bool {
        if self.is_companion(other) {
            self.state(actor)
                .is_some_and(|state| state.profile.fights_players())
        } else {
            self.are_enemies(actor, other)
        }
    }

    /// Hands the spells that may hit a creature to their owner, by [`Self::take_creature_casts`].
    /// Crystal combat.cpp:542-560: an area hits the players and the creatures on it, whomever the
    /// monster aimed at. So a spell stays in `proposals`, whose owner hits the players, when the
    /// monster fights players, and one aimed at a player goes to the creatures too.
    pub(super) fn set_creature_casts_aside(
        &mut self,
        actor: ExactActorRef,
        proposals: &mut Vec<ProfileAbilityProposal>,
    ) {
        let profile = self.state(actor).map(|state| &state.profile);
        let fights_players = profile.is_some_and(|profile| profile.fights_players());
        let meets_creatures = (fights_players && self.has_companions())
            || profile.is_some_and(|profile| profile.fights_creatures());
        let attacks = |proposal: &ProfileAbilityProposal| proposal.list == ScheduleList::Attack;
        let on_creature = |proposal: &ProfileAbilityProposal| {
            self.is_companion(proposal.target) || self.are_enemies(actor, proposal.target)
        };
        let aside: Vec<_> = proposals
            .iter()
            .filter(|proposal| {
                on_creature(proposal)
                    || (meets_creatures && attacks(proposal) && proposal.target != actor)
            })
            .cloned()
            .collect();
        proposals
            .retain(|proposal| !on_creature(proposal) || (fights_players && attacks(proposal)));
        if aside.is_empty() {
            self.creature_casts.remove(&actor.actor_local_id());
        } else {
            self.creature_casts.insert(actor.actor_local_id(), aside);
        }
    }

    /// The spells wild creatures chose for other creatures since the last call.
    pub fn take_creature_casts(&mut self) -> Vec<ProfileAbilityProposal> {
        std::mem::take(&mut self.creature_casts)
            .into_values()
            .flatten()
            .collect()
    }
}
