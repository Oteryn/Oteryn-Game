use super::{
    ComposedFreshAdmission, battle_instinct_status::actor_is_current, capabilities::OfferedCapability,
    connection::{AdmittedSession, FreshAdmissionAuthority},
    weapon_proficiency_select,
};
use crate::durability::weapon_proficiency_state::{
    ProficiencySubmission, ProficiencySubmissionReceipt,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelId, GameSessionId};
use oteryn_protocol_oteryn::weapon_proficiency::{
    ModificationReply, ModificationResult, SelectPerkReply, SelectPerkResult,
};
use oteryn_protocol_oteryn::weapon_proficiency_receipt::{
    CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1, Reply, Request, Submission,
};

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1)
        .collect()
}

macro_rules! authority_methods {
    () => {
        fn authorize_weapon_proficiency_replay(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }

        fn weapon_proficiency_receipt_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _request: oteryn_protocol_oteryn::weapon_proficiency_receipt::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn authorize_weapon_proficiency_replay(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> bool {
            $crate::gameplay_transport::weapon_proficiency_receipt::authorize_replay(self, admitted).await
        }

        async fn weapon_proficiency_receipt_query(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            request: oteryn_protocol_oteryn::weapon_proficiency_receipt::Request,
        ) -> Option<Vec<u8>> {
            $crate::gameplay_transport::weapon_proficiency_receipt::execute(self, admitted, request)
                .await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn receipt_controller_current(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> bool {
    let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
        return false;
    };
    owner.command_controller_current(admitted).await
        && (actor.runtime_scope() != fence.runtime_scope
            || actor_is_current(&*owner.runtime.lock().await, admitted))
}

pub(super) fn house_origin(
    admitted: AdmittedSession,
    fence: &CurrentCharacterItemFence,
) -> Option<ChannelId> {
    // The origin Channel still hosts the actor while the named House owns item custody.
    admitted
        .runtime_actor
        .is_some_and(|actor| actor.runtime_scope() != fence.runtime_scope)
        .then_some(admitted.channel_id)
}

pub(super) async fn authorize_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> bool {
    let Some(fence) = admitted.item_fence else {
        return false;
    };
    let current = owner
        .root
        .authorize_weapon_proficiency_receipt(
            owner.character,
            owner.holder,
            fence,
            house_origin(admitted, &fence),
        )
        .await
        .unwrap_or(false);
    current && receipt_controller_current(owner, admitted).await
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
) -> Option<Vec<u8>> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1)
    {
        return None;
    }
    let fence = admitted.item_fence?;
    if !receipt_controller_current(owner, admitted).await {
        return None;
    }
    let original_session = GameSessionId::decode(request.original_session.as_bytes()).ok()?;
    let occurrence = weapon_proficiency_select::submission_occurrence(
        request.submission,
        request.actor_placement,
        original_session,
        request.original_command_id.get(),
    )?;
    let submission = match request.submission {
        Submission::Select => ProficiencySubmission::Select,
        Submission::Modify => ProficiencySubmission::Modify,
    };
    let receipt = owner
        .root
        .read_weapon_proficiency_receipt(
            owner.character,
            owner.holder,
            fence,
            house_origin(admitted, &fence),
            occurrence,
            submission,
        )
        .await
        .ok()?;
    if !receipt_controller_current(owner, admitted).await {
        return None;
    }
    match receipt {
        None => Reply::NotFound,
        Some(ProficiencySubmissionReceipt::Selected(selections)) => {
            Reply::Selected(SelectPerkReply {
                result: SelectPerkResult::Accepted,
                selections,
            })
        }
        Some(ProficiencySubmissionReceipt::Modified(after)) => Reply::Modified(ModificationReply {
            result: ModificationResult::Accepted,
            slot: after
                .as_ref()
                .map(weapon_proficiency_select::modify::modified_slot),
        }),
        Some(ProficiencySubmissionReceipt::RevisionChanged) => Reply::Modified(ModificationReply {
            result: ModificationResult::RevisionChanged,
            slot: None,
        }),
    }
    .encode()
}
