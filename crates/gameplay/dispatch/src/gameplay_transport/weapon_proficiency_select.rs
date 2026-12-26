//! Registers the proficiency commands of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use crate::foundation::ExactActorRef;
use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_select;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_select::submission_occurrence;
use oteryn_protocol_oteryn::weapon_proficiency::{SelectPerkReply, SelectPerkRequest};

macro_rules! authority_methods {
    () => {
        fn weapon_proficiency_catalogue(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _offset: u32,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::weapon_proficiency::ProficiencyCataloguePage>> {
            async { None }
        }
        fn weapon_proficiency_select(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::weapon_proficiency::SelectPerkRequest,
        ) -> impl std::future::Future<
            Output = Option<oteryn_protocol_oteryn::weapon_proficiency::SelectPerkReply>,
        > {
            async {
                Some(oteryn_protocol_oteryn::weapon_proficiency::SelectPerkReply {
                    result: oteryn_protocol_oteryn::weapon_proficiency::SelectPerkResult::Rejected,
                    selections: Vec::new(),
                })
            }
        }

        /// P08: a Proficiency Catalyst used on a weapon; `None` when the source is no catalyst.
        fn use_proficiency_catalyst(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _catalyst: $crate::gameplay_transport::item_view::ItemKey,
            _weapon: $crate::gameplay_transport::item_view::ItemKey,
        ) -> impl std::future::Future<
            Output = Result<Option<$crate::gameplay_transport::connection::UseOutcome>, ()>,
        > {
            async { Ok(None) }
        }

        /// P08: one perk modification command (PROFICIENCY-1B §11.1).
        fn weapon_proficiency_modify(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::weapon_proficiency::ModificationRequest,
        ) -> impl std::future::Future<
            Output = Option<oteryn_protocol_oteryn::weapon_proficiency::ModificationReply>,
        > {
            async {
                Some(oteryn_protocol_oteryn::weapon_proficiency::ModificationReply {
                    result:
                        oteryn_protocol_oteryn::weapon_proficiency::ModificationResult::NotAdmitted,
                    slot: None,
                })
            }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn weapon_proficiency_catalogue(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            offset: u32,
        ) -> Option<oteryn_protocol_oteryn::weapon_proficiency::ProficiencyCataloguePage> {
            let fence = command.item_fence?;
            if fence.game_session_id != command.game_session_id
                || self
                    .current_quest_fence(command.game_session_id)
                    .await
                    .ok()??
                    .item_fence()
                    != fence
            {
                return None;
            }
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            let binding = runtime.binding();
            let lease = runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .ok()?;
            if fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || fence.character_id.as_bytes() != lease.character_id().as_bytes()
                || fence.character_lease_generation != lease.generation()
                || runtime
                    .player_control_facts(actor, command.game_session_id)
                    .ok()?
                    .control_loss
                    .is_some()
            {
                return None;
            }
            let index = $crate::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )?;
            let catalogue = self.proficiency_catalogue.as_ref()?;
            let tracks = self.states.proficiencies.lock().ok()?;
            let native = self.active_generation?.native_gameplay()?;
            catalogue.catalogue_page(index, native, tracks.get(&command.game_session_id), offset)
        }
        async fn weapon_proficiency_select(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::weapon_proficiency::SelectPerkRequest,
        ) -> Option<oteryn_protocol_oteryn::weapon_proficiency::SelectPerkReply> {
            $crate::gameplay_transport::weapon_proficiency_select::execute(
                self, actor, command, request,
            )
            .await
        }

        async fn use_proficiency_catalyst(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            catalyst: $crate::gameplay_transport::item_view::ItemKey,
            weapon: $crate::gameplay_transport::item_view::ItemKey,
        ) -> Result<Option<$crate::gameplay_transport::connection::UseOutcome>, ()> {
            $crate::gameplay_transport::weapon_proficiency_select::catalyst::use_catalyst(
                self, actor, command, catalyst, weapon,
            )
            .await
            .transpose()
        }

        async fn weapon_proficiency_modify(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::weapon_proficiency::ModificationRequest,
        ) -> Option<oteryn_protocol_oteryn::weapon_proficiency::ModificationReply> {
            $crate::gameplay_transport::weapon_proficiency_select::modify::execute(
                self, actor, command, request,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: SelectPerkRequest,
) -> Option<SelectPerkReply> {
    weapon_proficiency_select::execute(&owner.progression(), actor, command, request).await
}

pub(super) mod catalyst {
    use super::super::connection::UseOutcome;
    use super::super::item_view::ItemKey;
    use super::*;
    use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_select::catalyst;

    pub(in crate::gameplay_transport) async fn use_catalyst(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        command: UseCommand,
        catalyst: ItemKey,
        weapon: ItemKey,
    ) -> Option<Result<UseOutcome, ()>> {
        catalyst::use_catalyst(&owner.progression(), actor, command, catalyst, weapon).await
    }
}

pub(super) mod modify {
    use super::*;
    use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_select::modify;
    use oteryn_protocol_oteryn::weapon_proficiency::{ModificationReply, ModificationRequest};

    pub(in crate::gameplay_transport) async fn execute(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        command: UseCommand,
        request: ModificationRequest,
    ) -> Option<ModificationReply> {
        modify::execute(&owner.progression(), actor, command, request).await
    }
}
