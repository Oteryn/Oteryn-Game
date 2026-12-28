//! The real native one-second player cadence, after periodic conditions.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::qualifies_source;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taint_five::QualifiedFifthTaint;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn tick_soul_war_fifth_taint(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::actor_spell::ActorVitals)> {
        let permit = self.host.optional_spell_lane_permit().await?;
        let now = self.owner_now().get();
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime
            .player_control_facts(actor, session)
            .ok()?
            .control_loss
            .is_some()
            || states.is_dead(actor)
            || states.has_pending_spell_commit(actor, session)
        {
            return None;
        }
        states.get(&runtime, actor, session)?;
        if !states
            .soul_war_callbacks
            .fifth
            .observe(&runtime, actor, session, now)
        {
            return None;
        }
        let room = self.effective_rooms().gate_monster_ai()?;
        let active = self.active_generation?;
        let native = active.native_gameplay()?;
        if !qualifies_source(&runtime, native) {
            return None;
        }
        let geometry = if let Some(role) = room
            .pinned_activity_source_room()
            .filter(|r| oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::boss_room(*r))
        {
            if runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
                || runtime.map_revision_digest() != room.map_revision_digest()
            {
                return None;
            }
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::Boss(role)
        } else {
            let proof = active.qualify_published_world_context(room, runtime.content_pin())?;
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::World(proof.source_frame())
        };
        if !geometry.contains(runtime.read_actor_position(actor).ok()?.position()) {
            return None;
        }
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                None
            }
        })?;
        let mut context = (self, &mut *runtime, &mut *states, &permit, geometry);
        pass.run_with_context(&mut context,move|holder,deadline,context|Box::pin(async move {
            use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction; use crate::durability::spell_item_transaction::begin_spell_owner_transaction; use crate::durability::spell_item_transaction::check_scope_transaction;
            let (owner,runtime,states,permit,geometry)=context;
            let mut tx=begin_spell_owner_transaction(holder,deadline).await?;
            let scope=runtime.binding().runtime_scope();let generation=runtime.binding().scope_generation();
            let authority=assert_spell_item_scope_in_transaction(&mut tx,permit,owner.root,owner.character,owner.holder,scope,generation.get())
                .await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            let facts=crate::durability::quest_state::soul_war::read_current_soul_war_taints_in_transaction(
                &mut tx,owner.root,&authority,runtime,&[(actor,session)]).await?;
            let Some(fact)=facts.first() else{return Ok(None);};
            let proof=QualifiedFifthTaint{binding:oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::binding(runtime),actor,session,now,geometry:*geometry,count:fact.count_at_use(),revision:states.get(runtime,actor,session).ok_or(crate::durability::DurabilityError::Unavailable)?.revision()};
            // A failed read/transaction cannot publish partial HP or mana.
            check_scope_transaction(&mut tx,&authority).await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            tx.rollback().await?;
            let Some(hit)=states.apply_soul_war_fifth_taint(runtime,actor,session,&proof,crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now)) else{return Ok(None);};
            Ok(states.get(runtime,actor,session).map(|state|(hit.vitals_revision,state.vitals())))
        })).await.ok().flatten()
    }
}
