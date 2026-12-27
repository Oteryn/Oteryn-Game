//! Ground handles share the World callback's selected-tool transaction.
use super::*;
use crate::durability::item_use::ItemUseInventory;
use oteryn_protocol_oteryn::world_object::UseIntent;

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::definition_target::GroundUseProof;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::definition_target::{GroundUseGuard, GroundUseTurn, PendingGroundActors};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn reserve_tomb_entry(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        command: CommandRef,
        fence: CurrentCharacterGameplayFence,
        callback: &Callback,
    ) -> Option<GroundUseGuard<'_, '_>> {
        let encounter = callback.effects.encounter.as_ref()?;
        let census = runtime.positioned_melee_census().ok()?;
        let mut affected = vec![encounter::koshei_defender(runtime, encounter, &census).ok()?];
        for member in &encounter.players {
            let who = census
                .iter()
                .find(|(_, at, session)| session.is_some() && at.position() == local(member.from))?
                .0;
            if who != actor {
                affected.push(who);
            }
        }
        self.reserve_ground_actors(runtime, actor, command, fence, callback, affected)
    }

    pub(super) fn reserve_ground_actors(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        command: CommandRef,
        fence: CurrentCharacterGameplayFence,
        callback: &Callback,
        affected: Vec<ExactActorRef>,
    ) -> Option<GroundUseGuard<'_, '_>> {
        use sha2::{Digest, Sha256};
        let proof = GroundUseProof {
            actor,
            command,
            fence,
            at: runtime.read_actor_position(actor).ok()?,
            binding: Sha256::digest(callback.key.as_bytes()).into(),
            affected,
        };
        let mut reservation = runtime.prepare_source_actor_reservation(&proof).ok()?;
        runtime
            .reserve_source_actors(&mut reservation, &proof)
            .ok()?;
        Some(GroundUseGuard {
            owner: &self.runtime,
            cancelled: &self.states.quest_callbacks.ground_use_cleanup,
            turn: Some(GroundUseTurn(proof, reservation)),
        })
    }

    pub(in crate::gameplay_transport) async fn reconcile_ground_use_receipt(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().reconcile_ground_use_receipt(session).await
    }

    fn finish_ground_use(&self, command: CommandRef, runtime: &mut ChannelRuntimeV1) -> bool {
        self.quests().finish_ground_use(command, runtime)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn use_ground_definition_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        target: Option<[u8; 16]>,
        inventory: &ItemUseInventory,
        encoded: &[u8],
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_ground_definition_callback(
                actor, command, intent, source, target, inventory, encoded,
            )
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_cult_initiate_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: super::super::item_view::ItemKey,
        intent: &[u8],
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_cult_initiate_corpse(actor, command, key, intent)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_koshei_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: super::super::item_view::ItemKey,
    ) -> Option<UseOutcome> {
        self.quests().use_koshei_corpse(actor, command, key).await
    }
}
