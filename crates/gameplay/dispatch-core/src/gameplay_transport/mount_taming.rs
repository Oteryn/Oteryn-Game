//! The taming command's receipt and its creature reservation.
use crate::content::native_gameplay::mount_taming::TamingRule;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::{
    ScopeCreatureReservationProof, source_reservation_seal,
};

pub struct Receipt {
    pub binding: [u8; 32],
    pub subject: Option<TamingSubject>,
}

impl Receipt {
    pub fn has_reserved_subject(&self) -> bool {
        self.subject.is_some()
    }
}

pub struct TamingSubject {
    pub actor: ExactActorRef,
    pub event: [u8; 16],
    pub binding: [u8; 32],
    pub content: [u8; 32],
    pub rule: &'static TamingRule,
}

impl source_reservation_seal::Sealed for TamingSubject {}

impl ScopeCreatureReservationProof for TamingSubject {
    fn scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (self.actor.runtime_scope(), self.actor.scope_generation())
    }

    fn event_identity(&self) -> [u8; 16] {
        self.event
    }

    fn source_binding_digest(&self) -> [u8; 32] {
        self.binding
    }

    fn affected_creatures(&self) -> &[ExactActorRef] {
        std::slice::from_ref(&self.actor)
    }

    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.content_pin().server_artifact_digest() == self.content
            && runtime.matches_live_creature_identity(self.actor, self.rule.creature_key.as_bytes())
    }
}

impl TamingSubject {
    pub fn settle(&self, runtime: &mut ChannelRuntimeV1, outcome: Option<u8>) -> Option<()> {
        // Recovery can follow a successful live projection whose result was lost.
        if !self.current_for(runtime) {
            return Some(());
        }
        let remove = match outcome {
            Some(outcome) => self.rule.effects(outcome)?.1,
            None => false,
        };
        if !runtime.actor_spell_reserved(self.actor) {
            return (!remove).then_some(());
        }
        let reservation = runtime.prepare_scope_creature_reservation(self).ok()?;
        if remove {
            runtime
                .remove_scope_creature_after_observed_outcome(
                    reservation,
                    self,
                    self.actor,
                    &self.rule.creature_key,
                    self.content,
                )
                .ok()
        } else {
            runtime
                .release_scope_creatures_after_observed_outcome(reservation, self)
                .ok()
        }
    }
}
