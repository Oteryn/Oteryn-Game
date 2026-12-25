//! Staff warnings use the native modal query and acknowledgement already sent
//! by clients after admission. The durable decision survives an unanswered offer.
use super::{ComposedFreshAdmission, ServerModalOutcome, owner::Root, rules::Selection};
use crate::gameplay_transport::connection::AdmittedSession;
use oteryn_protocol_oteryn::server_modal::{Answer, Dialog};

pub(super) async fn offer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
) {
    let Some(fence) = admitted.item_fence else {
        return;
    };
    let Ok(Some(warning)) = owner
        .root
        .next_staff_warning(owner.character, owner.holder, fence)
        .await
    else {
        return;
    };
    let dialog = Dialog {
        id: 1,
        title: "Staff warning".into(),
        message: warning.text,
        choices: Vec::new(),
        buttons: vec![(1, "OK".into())],
        default_button: Some(1),
        cancel_button: None,
        image: None,
    };
    let _ = owner
        .states
        .server_modals
        .offer_rule(root, dialog, Selection::StaffWarning(warning.stream_id));
}

pub(super) async fn acknowledge(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    answer: Answer,
    stream: String,
) -> Option<ServerModalOutcome> {
    match owner
        .root
        .acknowledge_staff_warning(owner.character, owner.holder, admitted.item_fence?, stream)
        .await
    {
        Ok(true) => owner
            .states
            .server_modals
            .finish_rule(root, answer)
            .map(ServerModalOutcome::Reply),
        Ok(false) => {
            owner.states.server_modals.refused_rule(root, answer)?;
            None
        }
        Err(_) => Some(ServerModalOutcome::Unavailable),
    }
}
