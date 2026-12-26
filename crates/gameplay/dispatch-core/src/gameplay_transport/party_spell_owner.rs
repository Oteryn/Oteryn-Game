//! Core part of `gameplay_transport::party_spell_owner`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::chat_intent::host::ChannelSpellStates;
use crate::durability::spell_item_transaction::SpellItemError;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementPositionSnapshot;
use crate::foundation::PartySnapshot;
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::ChainCreature;
use crate::spell::harmony::SereneWorld;
use crate::spell::party::PartyWorld;
use oteryn_gameplay_spell_rules::native_actor_states::PartyMemberFacts;

#[derive(Debug)]
pub struct SourcePartyWorld {
    pub source: PartySnapshot,
    pub caster: ChainCreature,
    pub party: Option<Vec<ChainCreature>>,
    pub physical: Vec<(
        ExactActorRef,
        GameSessionId,
        MovementPositionSnapshot,
        PlayerSpellState,
    )>,
    pub caster_facts: PartyMemberFacts,
    pub member_facts: Vec<PartyMemberFacts>,
    pub adjacent_masterless_monsters: u32,
}

impl SourcePartyWorld {
    pub fn caster_facts(&self) -> PartyMemberFacts {
        self.caster_facts
    }
    pub fn member_facts(&self) -> &[PartyMemberFacts] {
        &self.member_facts
    }
    pub fn source(&self) -> &PartySnapshot {
        &self.source
    }
    pub fn matches_current_world(&self, current: &PartySnapshot) -> bool {
        self.source.world == current.world
            && self.source.character == current.character
            && self.source.party_id == current.party_id
            && self.source.revision == current.revision
            && self.source.leader == current.leader
            && self.source.members == current.members
    }

    pub fn player_predecessors(&self) -> Vec<(ExactActorRef, GameSessionId, PlayerSpellState)> {
        self.physical
            .iter()
            .map(|(a, s, _, state)| (*a, *s, state.clone()))
            .collect()
    }
    pub fn actor_for_id(&self, id: u64) -> Option<(ExactActorRef, GameSessionId)> {
        self.physical
            .iter()
            .find(|(actor, _, _, _)| u64::from(actor.actor_local_id()) == id)
            .map(|(a, s, _, _)| (*a, *s))
    }
    pub fn validate_physical(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Result<(), SpellItemError> {
        for (actor, session, position, state) in &self.physical {
            if runtime.read_actor_position(*actor) != Ok(*position)
                || states.get(runtime, *actor, *session) != Some(state)
            {
                return Err(SpellItemError::Rejected(
                    "source party physical predecessor changed",
                ));
            }
        }
        Ok(())
    }
}

impl PartyWorld for SourcePartyWorld {
    fn caster(&self) -> &ChainCreature {
        &self.caster
    }
    fn party(&self) -> Option<&[ChainCreature]> {
        self.party.as_deref()
    }
}

impl SereneWorld for SourcePartyWorld {
    fn monk(&self) -> &ChainCreature {
        &self.caster
    }
    fn party(&self) -> Option<&[ChainCreature]> {
        self.party.as_deref()
    }
    fn adjacent_creatures(&self) -> u32 {
        self.adjacent_masterless_monsters
    }
}
