//! Read-only cache of a genuinely observed World party, stored on the actual actor slot.
//! The authoritative membership is PostgreSQL; this cache never grants consent, membership,
//! caster legality or current authority. None means unavailable, never an invented solo party.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum PartyAction {
    Invite {
        target: [u8; 16],
    },
    Accept {
        party: [u8; 16],
    },
    Decline {
        party: [u8; 16],
    },
    Revoke {
        target: [u8; 16],
    },
    Leave,
    Kick {
        target: [u8; 16],
    },
    TransferLeader {
        target: [u8; 16],
    },
    SetSharedExperience {
        enabled: bool,
    },
    /// Server operations; an untrusted wire child resolves its own actor/opaque handles.
    Block {
        target: [u8; 16],
    },
    Unblock {
        target: [u8; 16],
    },
    SetPartyInvites {
        anyone: bool,
    },
    SetChannelVisibility {
        hidden: bool,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyCommand {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub command: CommandRef,
    pub action: PartyAction,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyReceipt {
    pub applied: bool,
    pub party_id: Option<[u8; 16]>,
    pub revision: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyPresence {
    Channel,
    Hidden,
    Offline,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyMemberSnapshot {
    pub character: [u8; 16],
    pub invitation_order: u64,
    pub presence_revision: u64,
    pub presence: PartyPresence,
    pub channel: Option<[u8; 16]>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartySnapshot {
    pub world: [u8; 16],
    pub character: [u8; 16],
    pub party_id: Option<[u8; 16]>,
    pub revision: Option<u64>,
    pub leader: Option<[u8; 16]>,
    /// Observed durable preference only; actual XP eligibility remains its owner's decision.
    pub shared_xp_enabled: bool,
    pub members: Vec<PartyMemberSnapshot>,
    pub observed_database_micros: i64,
}
impl PartySnapshot {
    /// Shape check only. Neither this value nor the actor cache grants authority/freshness.
    pub fn is_well_formed(&self) -> bool {
        if self.party_id.is_none() {
            return self.revision.is_none()
                && self.leader.is_none()
                && !self.shared_xp_enabled
                && self.members.is_empty();
        }
        let members = &self.members;
        let unique: std::collections::BTreeSet<_> =
            members.iter().map(|member| member.character).collect();
        let sequences: std::collections::BTreeSet<_> = members
            .iter()
            .map(|member| member.invitation_order)
            .collect();
        self.revision.is_some_and(|revision| revision != 0)
            && (1..=50).contains(&members.len())
            && unique.len() == members.len()
            && sequences.len() == members.len()
            && unique.contains(&self.character)
            && self.leader.is_some_and(|leader| unique.contains(&leader))
            && members
                .windows(2)
                .all(|pair| pair[0].invitation_order < pair[1].invitation_order)
            && members.iter().all(|member| {
                member.invitation_order != 0
                    && member.presence_revision != 0
                    && match member.presence {
                        PartyPresence::Channel => member.channel.is_some(),
                        PartyPresence::Hidden | PartyPresence::Offline => member.channel.is_none(),
                    }
            })
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartyActorState {
    projection: Option<(PartySnapshot, std::time::Instant)>,
}
/// A copy older than this decides nothing about a party, so older changes are forgotten.
const CHANGES_KEPT: std::time::Duration = std::time::Duration::from_secs(60);

/// When the party of a Character was last changed by a command of this Channel. A copy of the
/// parties that was read earlier may still name the former members.
#[derive(Debug, Default)]
pub(crate) struct PartyChanges(std::collections::BTreeMap<[u8; 16], std::time::Instant>);

impl PartyChanges {
    fn note(&mut self, characters: impl IntoIterator<Item = [u8; 16]>, now: std::time::Instant) {
        self.0
            .retain(|_, at| now.saturating_duration_since(*at) < CHANGES_KEPT);
        self.0
            .extend(characters.into_iter().map(|character| (character, now)));
    }

    /// The one who left, or who removed another, is named by the views of all former members.
    /// Those who gained a member are noted themselves.
    fn after(&self, view: &PartySnapshot, read_at: std::time::Instant) -> bool {
        view.members
            .iter()
            .map(|member| member.character)
            .chain([view.character])
            .any(|character| self.0.get(&character).is_some_and(|at| *at >= read_at))
    }
}

impl ChannelRuntimeV1 {
    /// A party command of `character` was committed, or its answer was lost. Call it under the
    /// runtime guard that was held across the commit, with the party that is stored now when it
    /// is known.
    pub fn note_party_change(&mut self, character: [u8; 16], stored: Option<&PartySnapshot>) {
        let members = stored
            .into_iter()
            .flat_map(|party| &party.members)
            .map(|member| member.character);
        self.party_changes
            .note(members.chain([character]), std::time::Instant::now());
    }

    /// Whether a party command changed this party after `read_at`, when `view` was read.
    pub fn party_changed_since(&self, view: &PartySnapshot, read_at: std::time::Instant) -> bool {
        self.party_changes.after(view, read_at)
    }

    /// A presentation/cache update only. Spell consumers use a fresh same-TX strong World read.
    pub fn project_world_party(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        projection: PartySnapshot,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(actor)?;
        if self
            .player_control_facts(actor, session)?
            .control_loss
            .is_some()
            || projection.world != *self.binding.world_id.as_bytes()
            || !projection.is_well_formed()
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let index = self
            .carrier
            .player_slot_index(&self.continuity, actor.0, session)?;
        let Slot::Occupied { spell_combat, .. } = &mut self.carrier.slots[index] else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        };
        spell_combat.party.projection = Some((projection, std::time::Instant::now()));
        Ok(())
    }
    pub fn cached_world_party(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<&PartySnapshot>, CarrierError> {
        let index = self
            .carrier
            .player_slot_index(&self.continuity, actor.0, session)?;
        let Slot::Occupied { spell_combat, .. } = &self.carrier.slots[index] else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        };
        Ok(spell_combat.party.projection.as_ref().map(|(view, _)| view))
    }

    /// Local walkthrough uses the current actor slots and the last observed World roster.
    pub fn party_step_companion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        occupant: ExactActorRef,
        occupant_session: GameSessionId,
        observed: impl FnOnce([u8; 16], [u8; 16]) -> Option<bool>,
    ) -> bool {
        let (Ok(mover), Ok(peer)) = (
            self.bound_attacker_lease(actor, session),
            self.bound_attacker_lease(occupant, occupant_session),
        ) else {
            return false;
        };
        let mover = *mover.character_id().as_bytes();
        let peer = *peer.character_id().as_bytes();
        if let Some(companions) = observed(mover, peer) {
            return companions;
        }
        self.party_projects_companion(actor, session, mover, peer)
            || self.party_projects_companion(occupant, occupant_session, peer, mover)
    }

    fn party_projects_companion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        character: [u8; 16],
        companion: [u8; 16],
    ) -> bool {
        let Ok(index) = self
            .carrier
            .player_slot_index(&self.continuity, actor.0, session)
        else {
            return false;
        };
        let Slot::Occupied { spell_combat, .. } = &self.carrier.slots[index] else {
            return false;
        };
        let Some((party, observed)) = &spell_combat.party.projection else {
            return false;
        };
        party.party_id.is_some()
            && party.character == character
            && observed.elapsed() < CHANGES_KEPT
            && !self.party_changed_since(party, *observed)
            && party
                .members
                .iter()
                .any(|member| member.character == companion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn view(character: u8, members: &[u8]) -> PartySnapshot {
        PartySnapshot {
            world: [1; 16],
            character: [character; 16],
            party_id: (!members.is_empty()).then_some([9; 16]),
            revision: (!members.is_empty()).then_some(1),
            leader: members.first().map(|leader| [*leader; 16]),
            shared_xp_enabled: false,
            members: members
                .iter()
                .zip(1..)
                .map(|(member, order)| PartyMemberSnapshot {
                    character: [*member; 16],
                    invitation_order: order,
                    presence_revision: 1,
                    presence: PartyPresence::Channel,
                    channel: Some([2; 16]),
                })
                .collect(),
            observed_database_micros: 1,
        }
    }

    #[test]
    fn a_party_change_ends_every_earlier_view_of_that_party_and_no_other() {
        let read = Instant::now();
        let change = read + Duration::from_millis(5);
        let mut changes = PartyChanges::default();
        // Member 12 left the party of 11, 12 and 13.
        changes.note([[12; 16]], change);
        for viewer in [11, 12, 13] {
            assert!(changes.after(&view(viewer, &[11, 12, 13]), read));
            assert!(!changes.after(
                &view(viewer, &[11, 12, 13]),
                change + Duration::from_millis(1)
            ));
        }
        assert!(!changes.after(&view(21, &[21, 22]), read));
        // Character 14 joins 11 and 13: their earlier views do not name it.
        changes.note([[11; 16], [13; 16], [14; 16]], change);
        assert!(changes.after(&view(11, &[11, 13]), read));
        assert!(changes.after(&view(14, &[]), read));
        // Forgotten once no copy can be that old.
        changes.note([[31; 16]], change + CHANGES_KEPT);
        assert!(!changes.after(&view(11, &[11, 13]), read));
    }
}
