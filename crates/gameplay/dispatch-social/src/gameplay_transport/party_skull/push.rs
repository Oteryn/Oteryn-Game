//! The icons that are pushed on every visibility tick. All observers of the Channel share one
//! read of PostgreSQL, on a read connection and without a lock of the Channel, so that the tick
//! of a full Channel leaves the write connection to the players' actions.
use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::IconTurn;
use oteryn_protocol_oteryn::party_skull::CAPABILITY_PARTY_SKULL_V1;

fn busy<T>(_: T) -> DurabilityError {
    DurabilityError::RootNotReady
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
            let states = self.host.spell_states().try_lock().map_err(busy)?;
            assert_observer(&runtime, &states, &admitted, actor, &fence)?;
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
                    present_characters(&runtime)?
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
                        false,
                    )?
                    .await;
                let facts = match read {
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
                };
                // The session may have ended or moved on during the read.
                let runtime = self.runtime.try_lock().map_err(busy)?;
                let states = self.host.spell_states().try_lock().map_err(busy)?;
                assert_observer(&runtime, &states, &admitted, actor, &fence)?;
                facts
            }
        };
        let scene = match updates.icon_scene(&facts) {
            Some(scene) => scene,
            None => {
                let runtime = self.runtime.try_lock().map_err(busy)?;
                let states = self.host.spell_states().try_lock().map_err(busy)?;
                let attack = self.host.attack().try_lock().map_err(busy)?;
                let peers =
                    self.icon_peers(&runtime, &states, &attack, &facts, *channel_id.as_bytes())?;
                drop((attack, states, runtime));
                updates.draw_icon_scene(facts, peers)
            }
        };
        icons_of(
            scene.facts(),
            &scene.peers,
            observer,
            actor.placement_identity(),
            true,
        )
    }
}
