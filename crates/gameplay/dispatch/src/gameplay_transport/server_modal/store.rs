//! Crystal 201189f hireling.lua:676-708; gamestore/init.lua:1914-2020.
//! The modal selects an identity; the ordinary Store owner alone can buy the service.
use super::{ComposedFreshAdmission, owner::Root};
use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure, connection::AdmittedSession};
use oteryn_protocol_oteryn::{
    CommandStatus,
    server_modal::{Answer, Dialog, HIRELING_STORE_UNSUBMITTED_SELECT, Reply},
    store::{self as wire, StoreHirelingCustomization, StorePurchaseRequest},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Selection {
    request: StorePurchaseRequest,
    customization: Option<StoreHirelingCustomization>,
    identities: Vec<[u8; 16]>,
    // The hub compares selections before replaying an existing descriptor.
    select_button: u8,
}

fn selected(admitted: AdmittedSession) -> bool {
    [
        wire::CAPABILITY_STORE_V1,
        oteryn_protocol_oteryn::hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1,
    ]
    .iter()
    .all(|id| admitted.continuity.selected_capabilities.contains(*id))
}

pub(super) async fn start(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    payload: &[u8],
) -> Option<super::ServerModalOutcome> {
    if !selected(admitted) {
        return None;
    }
    let (request, customization) = wire::decode_purchase_request_with_hireling(payload).ok()?;
    match (request.offer_key.as_str(), customization.as_ref()) {
        ("store:hireling:25438", Some(c)) if c.hireling_id.is_none() && c.sex.is_none() => {
            crate::durability::store::canonical_hireling_name(c.name.as_deref()?)?;
        }
        ("store:hireling:25437", None) => {}
        _ => return None,
    }
    let targets = owner
        .root
        .read_hireling_store_targets(
            owner.character,
            owner.holder,
            admitted.item_fence?,
            *admitted.channel_id.as_bytes(),
            request.purchase_request_id,
        )
        .await
        .inspect_err(super::super::flag_checkout_ref)
        .ok()?;
    // Re-prove the connected actor after the fenced read, before replying.
    let runtime = owner.runtime.lock().await;
    if !super::super::battle_instinct_status::actor_is_current(&runtime, admitted)
        || owner.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) != Some(root)
    {
        return None;
    }
    let extended = admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1);
    let hirelings = targets.hirelings;
    if hirelings.is_empty() {
        return Some(super::ServerModalOutcome::Receipt(
            ReceiptOutcome::Committed(super::super::store::purchase_recovery::purchase_refusal(
                extended && targets.unsubmitted,
                wire::StorePurchaseCode::OfferUnavailable,
            )),
        ));
    }
    let select_button = if extended && targets.unsubmitted {
        HIRELING_STORE_UNSUBMITTED_SELECT
    } else {
        1
    };
    let dialog = Dialog {
        id: 1,
        title: "Choose a Hireling".into(),
        message: "Select a hireling below".into(),
        choices: hirelings
            .iter()
            .enumerate()
            .map(|(i, (_, name))| ((i + 1) as u8, format!("#{} - {name}", i + 1)))
            .collect(),
        buttons: vec![(select_button, "Select".into()), (2, "Cancel".into())],
        default_button: Some(select_button),
        cancel_button: Some(2),
        image: None,
    };
    owner
        .states
        .server_modals
        .offer_rule(
            root,
            dialog,
            super::rules::Selection::HirelingStore(Selection {
                request,
                customization,
                identities: hirelings.into_iter().map(|(id, _)| id).collect(),
                select_button,
            }),
        )
        .map(super::ServerModalOutcome::Reply)
}

/// Dispatch an answer only when this dialog belongs to Hireling checkout.
pub(super) async fn answer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    command_id: u64,
    payload: &[u8],
    original_payload: &[u8],
) -> Option<super::ServerModalOutcome> {
    let answer = Answer::decode(payload).ok()?;
    // The Hireling dialog asks for no input, so an answer carrying a value never reaches it.
    let (super::rules::Selection::HirelingStore(selection), None, _) =
        owner.states.server_modals.rule_selection(root, answer)?
    else {
        return None;
    };
    Some(
        complete(
            owner,
            admitted,
            root,
            command_id,
            answer,
            selection,
            original_payload,
        )
        .await
        .unwrap_or(super::ServerModalOutcome::Receipt(
            super::super::ReceiptOutcome::Committed((CommandStatus::Rejected, Vec::new())),
        )),
    )
}

async fn complete(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    command_id: u64,
    answer: Answer,
    selection: Selection,
    original_payload: &[u8],
) -> Option<super::ServerModalOutcome> {
    if !selected(admitted) {
        return None;
    }
    if answer.button_id == 2 {
        return owner
            .states
            .server_modals
            .finish_rule(root, answer)
            .map(super::ServerModalOutcome::Reply);
    }
    if answer.button_id != selection.select_button {
        return None;
    }
    let hireling = *selection
        .identities
        .get(usize::from(answer.choice_id?.checked_sub(1)?))?;
    let mut customization = selection.customization.unwrap_or_default();
    customization.hireling_id = Some(hireling);
    let purchase =
        wire::encode_hireling_purchase_request(&selection.request, &customization).ok()?;
    let reply = Reply::Answered(answer).encode().ok()?;
    let completion = Completion {
        purchase,
        root,
        answer,
        reply,
    };
    Some(super::ServerModalOutcome::Receipt(
        super::super::store::purchase_recovery::execute(
            owner,
            admitted,
            command_id,
            oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER,
            original_payload,
            Some(completion),
        )
        .await,
    ))
}

/// The selected identity and answer survive connection teardown for receipt recovery.
#[derive(Clone)]
pub(in crate::gameplay_transport) struct Completion {
    pub(in crate::gameplay_transport) purchase: Vec<u8>,
    root: Root,
    answer: Answer,
    reply: Vec<u8>,
}
impl Completion {
    pub(in crate::gameplay_transport) fn settle(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        outcome: ReceiptOutcome<(CommandStatus, Vec<u8>)>,
    ) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
        match outcome {
            ReceiptOutcome::NotIssued
            | ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable) => {
                // Checkout proved it did not issue. Keep the dialog available for another answer.
                owner.states.server_modals.release_store_submission(self.root, self.answer);
                outcome
            }
            _ => outcome.map(|result| self.finish(owner, result)),
        }
    }

    fn finish(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        result: (CommandStatus, Vec<u8>),
    ) -> (CommandStatus, Vec<u8>) {
        // A settled checkout consumes the dialog when the original connection is still live.
        let _ = owner.states.server_modals.finish_rule(self.root, self.answer);
        let (status, bytes) = result;
        if status != CommandStatus::Accepted {
            return (status, Vec::new());
        }
        let Ok(result) = wire::decode_purchase_result(&bytes) else {
            return (CommandStatus::Rejected, Vec::new());
        };
        // Notification is presentation; a lost connection cannot erase a committed result.
        let _ = owner.states.server_modals.notify(
            self.root,
            Dialog {
                id: 1,
                title: "Store purchase".into(),
                message: format!("Purchase: {:?}", result.code),
                choices: Vec::new(),
                buttons: vec![(1, "Close".into())],
                default_button: Some(1),
                cancel_button: Some(1),
                image: None,
            },
        );
        (CommandStatus::Accepted, self.reply.clone())
    }
}
