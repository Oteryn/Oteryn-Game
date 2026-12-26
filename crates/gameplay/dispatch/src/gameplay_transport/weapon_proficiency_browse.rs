//! Registers the proficiency page of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_browse;
use oteryn_protocol_oteryn::weapon_proficiency::ProficiencyPage;

macro_rules! authority_methods {
    () => {
        fn weapon_proficiency_browse(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _session: $crate::foundation::GameSessionId,
            _offset: u32,
        ) -> impl std::future::Future<
            Output = Option<oteryn_protocol_oteryn::weapon_proficiency::ProficiencyPage>,
        > {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn weapon_proficiency_browse(
            &self,
            actor: $crate::foundation::ExactActorRef,
            session: $crate::foundation::GameSessionId,
            offset: u32,
        ) -> Option<oteryn_protocol_oteryn::weapon_proficiency::ProficiencyPage> {
            $crate::gameplay_transport::weapon_proficiency_browse::execute(
                self, actor, session, offset,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    offset: u32,
) -> Option<ProficiencyPage> {
    weapon_proficiency_browse::execute(&owner.progression(), actor, session, offset).await
}
