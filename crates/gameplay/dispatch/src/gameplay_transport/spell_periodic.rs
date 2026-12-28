//! Actual Channel periodic turns join fenced tile reads to the existing player
//! condition store. A historical field creator is never a current PvP grant.
use super::super::ComposedFreshAdmission;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::spell_periodic::combine_elements;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::spell_periodic::{
    StaticItemFact, fold_static,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn run_condition_damage_cycle(
        &self,
        stop: &oteryn_foundation::CancellationToken,
    ) {
        self.combat().run_condition_damage_cycle(stop).await;
    }

    pub(in crate::gameplay_transport) async fn tick_spell_periodic(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        self.combat().tick_spell_periodic(actor, session).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn tick_spell_periodic_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        self.combat()
            .tick_spell_periodic_at(actor, session, now)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod standing_fact_tests {
    use super::*;
    #[test]
    fn static_bundle_field_is_not_lost_and_unknown_stays_unknown() {
        let fire = Some(Some(DotElement::Fire));
        assert_eq!(combine_elements(Some(None), fire), fire);
        assert_eq!(combine_elements(fire, Some(None)), fire);
        assert_eq!(combine_elements(Some(None), Some(None)), Some(None));
        assert_eq!(combine_elements(None, fire), None);
        assert_eq!(combine_elements(fire, None), None);
    }
    #[test]
    fn an_unprofiled_static_item_is_unknown_not_a_known_non_field() {
        use StaticItemFact::*;
        assert_eq!(fold_static([Plain, NoPolicy]), None);
        assert_eq!(
            fold_static([NoPolicy, Field(Some(Some(DotElement::Fire)))]),
            None
        );
        assert_eq!(fold_static([Plain, Unknown]), None);
        assert_eq!(fold_static([Plain, Plain]), Some(None));
        assert_eq!(
            fold_static([Plain, Field(Some(Some(DotElement::Fire)))]),
            Some(Some(DotElement::Fire))
        );
        assert_eq!(fold_static([Field(None)]), None);
        let fire = Field(Some(Some(DotElement::Fire)));
        assert_eq!(fold_static([fire, NoPolicy]), None);
        assert_eq!(fold_static([fire, Unknown]), None);
        assert_eq!(fold_static([fire, Plain]), Some(Some(DotElement::Fire)));
        assert_eq!(
            fold_static([fire, Field(Some(Some(DotElement::Energy)))]),
            Some(Some(DotElement::Fire))
        );
    }
}
