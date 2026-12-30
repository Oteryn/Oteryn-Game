//! Observer-relative party icons and the player's own PvP status.
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::world_party::PartyIconFacts;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, PartySnapshot, RuntimeScopeRefV1};
use crate::gameplay_transport::host::ChannelSpellStates;
use crate::gameplay_transport::host::{AdmittedSession, SocialHost, SocialOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states;
use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::PartyIconPeer;
use oteryn_protocol_oteryn::{party_skull::PartyIcon, world_spatial_entities::EntityRef};
use std::collections::BTreeMap;

fn shield(
    same: bool,
    leader: bool,
    enabled: bool,
    all: bool,
    eligible: bool,
    outsider: bool,
) -> u8 {
    if !same {
        return if outsider { 11 } else { 0 };
    }
    match (leader, enabled, all, eligible) {
        (false, false, _, _) => 3,
        (true, false, _, _) => 4,
        (false, true, true, _) => 5,
        (true, true, true, _) => 6,
        (false, true, false, false) => 7,
        (true, true, false, false) => 8,
        (false, true, false, true) => 9,
        (true, true, false, true) => 10,
    }
}

/// What shared experience asks of one player.
struct Sharing {
    level: u32,
    x: i32,
    y: i32,
    active: bool,
}

fn eligible(
    source: &PartySnapshot,
    character: &[u8; 16],
    members: &BTreeMap<[u8; 16], Sharing>,
) -> bool {
    let sharing = |id: &[u8; 16]| members.get(id).map(std::borrow::Borrow::borrow);
    if source.members.len() < 2 {
        return false;
    }
    let Some(member) = sharing(character) else {
        return false;
    };
    let Some(leader) = source.leader.and_then(|id| sharing(&id)) else {
        return false;
    };
    let highest = source
        .members
        .iter()
        .filter_map(|m| sharing(&m.character))
        .map(|m| m.level)
        .max()
        .unwrap_or(0);
    member.active
        && u64::from(member.level) * 3 >= u64::from(highest) * 2
        && member.x.abs_diff(leader.x) <= 30
        && member.y.abs_diff(leader.y) <= 30
}

fn current_fence(admitted: &AdmittedSession) -> Result<CurrentCharacterItemFence, DurabilityError> {
    admitted
        .item_fence
        .filter(|fence| {
            fence.game_session_id == admitted.game_session_id
                && fence.connection_generation.get() == admitted.continuity.connection_generation
        })
        .ok_or(DurabilityError::Unavailable)
}

/// The observer's own actor still plays under the session's lease.
fn assert_observer(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    admitted: &AdmittedSession,
    actor: ExactActorRef,
    fence: &CurrentCharacterItemFence,
) -> Result<(), DurabilityError> {
    runtime
        .assert_actor_spell_unreserved(actor)
        .map_err(|_| DurabilityError::Unavailable)?;
    let lease = runtime
        .bound_attacker_lease(actor, admitted.game_session_id)
        .map_err(|_| DurabilityError::Unavailable)?;
    if lease.character_id().as_bytes() != fence.character_id.as_bytes()
        || lease.generation() != fence.character_lease_generation
    {
        return Err(DurabilityError::Unavailable);
    }
    // A resume keeps the actor, the session and the lease: only the connection generation
    // tells the connection it replaced from the current one.
    if states.cooldown_transport_generation(actor, admitted.game_session_id)
        > admitted.continuity.connection_generation
    {
        return Err(DurabilityError::Unavailable);
    }
    if runtime
        .player_control_facts(actor, admitted.game_session_id)
        .map_err(|_| DurabilityError::Unavailable)?
        .control_loss
        .is_some()
    {
        return Err(DurabilityError::Unavailable);
    }
    Ok(())
}

fn gone<T>(_: T) -> DurabilityError {
    DurabilityError::Unavailable
}

fn present_characters(runtime: &ChannelRuntimeV1) -> Result<Vec<[u8; 16]>, DurabilityError> {
    // A player whose session just ended has no icon.
    Ok(runtime
        .positioned_player_census()
        .map_err(gone)?
        .into_iter()
        .filter_map(|(actor, _, session)| runtime.bound_attacker_lease(actor, session).ok())
        .map(|lease| *lease.character_id().as_bytes())
        .collect())
}

fn icons_of(
    facts: &PartyIconFacts,
    peers: &BTreeMap<[u8; 16], PartyIconPeer>,
    observer: [u8; 16],
    placement: [u8; 16],
    skulls: bool,
) -> Result<Vec<PartyIcon>, DurabilityError> {
    let open = skulls && facts.open.ok_or(DurabilityError::Unavailable)?;
    let own = facts
        .players
        .get(&observer)
        .ok_or(DurabilityError::Unavailable)?
        .party
        .party_id;
    Ok(peers
        .iter()
        .map(|(id, peer)| {
            let same = own.is_some() && own == peer.party;
            let shield = if !same && facts.invitations.contains(&(observer, *id)) {
                2
            } else if !same && facts.invitations.contains(&(*id, observer)) {
                1
            } else {
                shield(
                    same,
                    peer.leads,
                    peer.shared_xp,
                    peer.all_eligible,
                    peer.eligible,
                    peer.party.is_some(),
                )
            };
            let stored = facts.players.get(id).map_or(0, |player| player.skull);
            let revenge = if *id == observer {
                facts.unavenged_killers.contains(id)
            } else {
                facts.revenges.contains(&(*id, observer))
            };
            let skull = if !open {
                0
            } else if stored != 0 {
                stored
            } else if revenge {
                6
            } else if same {
                2
            } else {
                u8::from(
                    facts
                        .aggressions
                        .contains(&(peer.entity.identity, placement)),
                )
            };
            // The connection keeps only the players its client sees.
            PartyIcon {
                entity: peer.entity,
                shield,
                skull,
            }
        })
        .collect())
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    /// The icons without skulls, which need no PvP policy.
    pub async fn observe_party_shields(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.read_icons(admitted, false).await
    }

    pub async fn query_party_skull(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.read_icons(admitted, true).await
    }

    pub async fn observe_party_skull_for_push(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.push_icons(admitted).await
    }

    /// One picture for one observer, newer than anything it did before it asked.
    async fn read_icons(
        &self,
        admitted: AdmittedSession,
        skulls: bool,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        use oteryn_protocol_oteryn::{
            party::CAPABILITY_PARTY_LIST_V1, party_effects::CAPABILITY_PARTY_EFFECTS_V1,
            party_skull::CAPABILITY_PARTY_SKULL_V1,
        };
        if ![
            CAPABILITY_PARTY_SKULL_V1,
            CAPABILITY_PARTY_EFFECTS_V1,
            CAPABILITY_PARTY_LIST_V1,
        ]
        .into_iter()
        .any(|capability| {
            admitted
                .continuity
                .selected_capabilities
                .contains(capability)
        }) {
            return Err(DurabilityError::Unavailable);
        }
        let actor = admitted.runtime_actor.ok_or(DurabilityError::Unavailable)?;
        let fence = current_fence(&admitted)?;
        let observer = *fence.character_id.as_bytes();
        let (scope, generation, players) = {
            let (runtime, states) =
                lock_runtime_and_spell_states(&self.runtime, self.host.spell_states()).await;
            assert_observer(&runtime, &states, &admitted, actor, &fence)?;
            let binding = runtime.binding();
            (
                binding.runtime_scope(),
                binding.scope_generation(),
                present_characters(&runtime)?,
            )
        };
        let RuntimeScopeRefV1::Channel { channel_id, .. } = scope else {
            return Err(DurabilityError::Unavailable);
        };
        let facts = self
            .root
            .observe_party_icon_facts(
                self.character,
                self.holder,
                scope,
                generation,
                players,
                true,
            )?
            .await?;
        let peers = {
            let (runtime, states) =
                lock_runtime_and_spell_states(&self.runtime, self.host.spell_states()).await;
            assert_observer(&runtime, &states, &admitted, actor, &fence)?;
            let attack = self.host.attack().lock().await;
            self.icon_peers(&runtime, &states, &attack, &facts, *channel_id.as_bytes())?
        };
        icons_of(&facts, &peers, observer, actor.placement_identity(), skulls)
    }

    /// The players the facts know, as the Channel holds them now.
    fn icon_peers(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        attack: &ChannelAttackStates,
        facts: &PartyIconFacts,
        channel: [u8; 16],
    ) -> Result<BTreeMap<[u8; 16], PartyIconPeer>, DurabilityError> {
        let now = self.host.owner_now();
        let mut sharing = BTreeMap::new();
        let mut present = BTreeMap::new();
        for (current, position, session) in runtime.positioned_player_census().map_err(gone)? {
            let Ok(lease) = runtime.bound_attacker_lease(current, session) else {
                continue;
            };
            let id = *lease.character_id().as_bytes();
            // One who came after the read is drawn with the next one.
            let Some(player) = facts.players.get(&id) else {
                continue;
            };
            let level = match player.level {
                Some(level) => u32::try_from(level).map_err(gone)?,
                None => states
                    .get(runtime, current, session)
                    .map_or(1, |state| state.character_facts().level),
            };
            let place = position.position();
            present.insert(current.placement_identity(), id);
            sharing.insert(
                id,
                Sharing {
                    level,
                    x: place.x,
                    y: place.y,
                    active: attack.shared_experience_active(runtime, current, session, now),
                },
            );
        }
        let mut whole_parties = BTreeMap::new();
        let mut peers = BTreeMap::new();
        for shown in runtime.visible_players_and_npcs().players {
            let Some(id) = present.get(&shown.actor.placement_identity()) else {
                continue;
            };
            let Some(party) = facts.players.get(id).map(|player| &player.party) else {
                continue;
            };
            // The same Channel-local membership and eligibility as PARTY-XP-1.
            let all_eligible = party.party_id.is_some_and(|party_id| {
                *whole_parties.entry(party_id).or_insert_with(|| {
                    party
                        .members
                        .iter()
                        .filter(|member| {
                            sharing.contains_key(&member.character)
                                || member.channel == Some(channel)
                        })
                        .all(|member| eligible(party, &member.character, &sharing))
                        && party
                            .leader
                            .filter(|leader| sharing.contains_key(leader))
                            .and_then(|leader| facts.players.get(&leader))
                            .is_some_and(|leader| !leader.pz_blocked)
                })
            });
            peers.insert(
                *id,
                PartyIconPeer {
                    entity: EntityRef {
                        identity: shown.actor.placement_identity(),
                        generation: shown.generation,
                    },
                    leads: party.leader == Some(*id),
                    party: party.party_id,
                    shared_xp: party.shared_xp_enabled,
                    all_eligible,
                    eligible: eligible(party, id, &sharing),
                },
            );
        }
        Ok(peers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn party_skull_all_shield_states() {
        for (leader, plain, shared, blink, inactive) in [(false, 3, 5, 7, 9), (true, 4, 6, 8, 10)] {
            assert_eq!(shield(true, leader, false, false, false, true), plain);
            assert_eq!(shield(true, leader, true, true, true, true), shared);
            assert_eq!(shield(true, leader, true, false, false, true), blink);
            assert_eq!(shield(true, leader, true, false, true, true), inactive);
        }
        assert_eq!(shield(false, false, true, true, true, true), 11);
        assert_eq!(shield(false, false, true, true, true, false), 0);
    }
}

#[path = "party_skull/push.rs"]
mod push;
#[path = "party_skull/status.rs"]
mod status;
