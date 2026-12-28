//! Refresh the derived contribution under the current Character and physical actor fences.

use crate::foundation::{CommandId, ExactActorRef, GameSessionId};
use crate::gameplay_transport::cyclopedia::discovery_roster;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::DiscoveryCopy;
use oteryn_protocol_oteryn::cyclopedia as wire;

/// Reads of one refresh while other writers keep changing the row.
pub const DISCOVERY_READS: u8 = 3;

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// Installs the local movement contribution and returns the earned reward for the tooltip.
    pub async fn refresh_cyclopedia_speed(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<u16> {
        let copies = &self.states.owner_copies;
        if let Some(copy) = copies.discovery(session) {
            return self.apply_discovery_speed(actor, session, &copy).await;
        }
        {
            let mut runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            runtime.set_player_discovery_speed(actor, session, 0).ok()?;
        }
        if self.bundle_map().is_none() {
            return Some(0);
        }
        for _ in 0..DISCOVERY_READS {
            let note = copies.note(session);
            let mut fence =
                oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(self, session, false).await?;
            let row = {
                let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
                fence.expected_character_revision =
                    slot.cursor(self.root, self.character).await.ok()?;
                self.root
                    .read_cyclopedia_discovery(self.character, self.holder, fence)
                    .await
                    .ok()?
            };
            // A discovery written during the read makes the row old.
            if copies.unmoved(note) {
                let copy = std::sync::Arc::new(DiscoveryCopy { fence, row });
                let earned = self.apply_discovery_speed(actor, session, &copy).await?;
                copies.install_discovery(note, copy);
                return Some(earned);
            }
        }
        None
    }

    /// Derives the contribution at the actor's current cell. Every refusal leaves none: an old
    /// area's contribution is never carried across a physical boundary or a failed read.
    pub async fn apply_discovery_speed(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        copy: &DiscoveryCopy,
    ) -> Option<u16> {
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        let binding = runtime.binding();
        let current = binding.runtime_scope() == copy.fence.runtime_scope
            && binding.scope_generation() == copy.fence.scope_ownership_generation;
        // Also refuses an actor under a control loss.
        runtime.set_player_discovery_speed(actor, session, 0).ok()?;
        if !current {
            return None;
        }
        let Some(position) =
            oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
        else {
            return Some(0);
        };
        let area = position
            .map
            .overlay
            .base()
            .subareas
            .resolve(
                u16::try_from(position.at.x).ok()?,
                u16::try_from(position.at.y).ok()?,
                i8::try_from(position.at.floor).ok()?,
            )
            .map(|(area, _)| area);
        let (earned, active) = copy.row.speed(&discovery_roster(position.map), area)?;
        runtime
            .set_player_discovery_speed(actor, session, active)
            .ok()?;
        Some(earned)
    }

    pub async fn cyclopedia_speed_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> GuildReply {
        if !payload.is_empty()
            || CommandId::new(id).is_err()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_CYCLOPEDIA_MAP_V1)
        {
            return GuildReply::Rejected;
        }
        let (Some(actor), Some(expected)) = (admitted.runtime_actor, admitted.item_fence) else {
            return GuildReply::Rejected;
        };
        let Some(current) =
            oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(
                self,
                admitted.game_session_id,
                false,
            )
            .await
        else {
            return GuildReply::Rejected;
        };
        if current.item_fence() != expected
            || current.connection_generation.get() != admitted.continuity.connection_generation
        {
            return GuildReply::Rejected;
        }
        self.refresh_cyclopedia_speed(actor, admitted.game_session_id)
            .await
            .map(|bonus| GuildReply::Payload(bonus.to_le_bytes().to_vec()))
            .unwrap_or(GuildReply::Rejected)
    }
}
