//! The icons that are pushed on every visibility tick. All observers of the Channel share one
//! read of PostgreSQL, on a read connection and without a lock of the Channel, so that the tick
//! of a full Channel leaves the write connection to the players' actions.
use super::*;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::{
    IconTurn, PartyIconPeer, PartyIconScene,
};
use oteryn_protocol_oteryn::party_skull::CAPABILITY_PARTY_SKULL_V1;
use std::sync::Arc;

fn busy<T>(_: T) -> DurabilityError {
    DurabilityError::RootNotReady
}
fn gone<T>(_: T) -> DurabilityError {
    DurabilityError::Unavailable
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub(super) async fn push_icons(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PARTY_SKULL_V1)
        {
            return Err(DurabilityError::Unavailable);
        }
        let actor = admitted.runtime_actor.ok_or(DurabilityError::Unavailable)?;
        let fence = current_fence(&admitted)?;
        let observer = *fence.character_id.as_bytes();
        let updates = self.host.party_icon_updates();
        let (scope, generation) = {
            let runtime = self.runtime.try_lock().map_err(busy)?;
            assert_observer(&runtime, &admitted, actor, &fence)?;
            let binding = runtime.binding();
            (binding.runtime_scope(), binding.scope_generation())
        };
        let RuntimeScopeRefV1::Channel { channel_id, .. } = scope else {
            return Err(DurabilityError::Unavailable);
        };
        let facts = match updates.icon_turn((scope, generation.get()), observer) {
            IconTurn::Draw(facts) => facts,
            IconTurn::Wait => return Err(DurabilityError::RootNotReady),
            IconTurn::Read(turn) => {
                let players = {
                    let runtime = self.runtime.try_lock().map_err(busy)?;
                    let mut players = Vec::new();
                    for (current, _, session) in runtime.positioned_player_census().map_err(gone)? {
                        // A player whose session just ended has no icon.
                        if let Ok(lease) = runtime.bound_attacker_lease(current, session) {
                            players.push(*lease.character_id().as_bytes());
                        }
                    }
                    players
                };
                if !players.contains(&observer) {
                    return Err(DurabilityError::Unavailable);
                }
                let read = self
                    .root
                    .observe_party_icon_facts(
                        self.character,
                        self.holder,
                        scope,
                        generation,
                        players,
                    )?
                    .await;
                match read {
                    Ok(read) => turn.finish(read),
                    Err(error)
                        if error.is_holder_unavailable()
                            || matches!(error, DurabilityError::RootPassDeadlineExceeded) =>
                    {
                        return Err(DurabilityError::RootNotReady);
                    }
                    Err(error) => {
                        turn.refuse();
                        return Err(error);
                    }
                }
            }
        };
        let scene = match updates.icon_scene(&facts) {
            Some(scene) => scene,
            None => {
                let runtime = self.runtime.try_lock().map_err(busy)?;
                let states = self.host.spell_states().try_lock().map_err(busy)?;
                let attack = self.host.attack().try_lock().map_err(busy)?;
                let now = self.host.owner_now();
                let mut sharing = BTreeMap::new();
                let mut present = BTreeMap::new();
                for (current, position, session) in
                    runtime.positioned_player_census().map_err(gone)?
                {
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
                            .get(&runtime, current, session)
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
                            active: attack
                                .shared_experience_active(&runtime, current, session, now),
                        },
                    );
                }
                let visible = runtime.visible_players_and_npcs().players;
                drop((attack, states, runtime));
                let mut whole_parties = BTreeMap::new();
                let mut peers = BTreeMap::new();
                for shown in visible {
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
                                        || member.channel == Some(*channel_id.as_bytes())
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
                updates.draw_icon_scene(facts, peers)
            }
        };
        icons_of(&scene, observer, actor.placement_identity())
    }
}

fn icons_of(
    scene: &Arc<PartyIconScene>,
    observer: [u8; 16],
    placement: [u8; 16],
) -> Result<Vec<PartyIcon>, DurabilityError> {
    let facts = scene.facts();
    let own = facts
        .players
        .get(&observer)
        .ok_or(DurabilityError::Unavailable)?
        .party
        .party_id;
    Ok(scene
        .peers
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
            let skull = if !facts.open {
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
