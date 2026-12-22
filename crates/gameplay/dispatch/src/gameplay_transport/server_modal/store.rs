//! Crystal 201189f hireling.lua:676-708; gamestore/init.lua:1914-2020.
//! Collect rename input and select an identity before the ordinary Store owner buys the service.
use super::{ComposedFreshAdmission, owner::Root};
use crate::durability::store::canonical_hireling_name;
use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure, connection::AdmittedSession};
use oteryn_protocol_oteryn::{
    CommandStatus,
    server_modal::{
        Answer, Dialog, HIRELING_STORE_UNSUBMITTED_SELECT, Reply,
        input::{CAPABILITY_SERVER_MODAL_INPUT_V1, DialogInput, InputKind, InputValue},
    },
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

#[derive(Clone, PartialEq, Eq)]
pub(super) struct RenamePrompt {
    selector: Dialog,
    selection: Selection,
}

impl Selection {
    pub(super) fn same_request(&self, other: &Self) -> bool {
        self.request == other.request
            && self.customization == other.customization
            && self.select_button == other.select_button
    }
}

impl RenamePrompt {
    pub(super) fn same_request(&self, other: &Self) -> bool {
        self.selection.same_request(&other.selection)
    }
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
    let ask_name = match (request.offer_key.as_str(), customization.as_ref()) {
        ("store:hireling:25438", Some(c)) if c.hireling_id.is_none() && c.sex.is_none() => {
            canonical_hireling_name(c.name.as_deref()?)?;
            false
        }
        ("store:hireling:25438", None)
            if request.requested_name.is_none()
                && admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_SERVER_MODAL_INPUT_V1) =>
        {
            true
        }
        ("store:hireling:25437", None) => false,
        _ => return None,
    };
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
    if !super::actor_is_current(&runtime, admitted)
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
    let selection = Selection {
        request,
        customization,
        identities: hirelings.into_iter().map(|(id, _)| id).collect(),
        select_button,
    };
    if ask_name {
        return owner.states.server_modals.offer_rule_with_input(
            root,
            Dialog {
                id: 1,
                title: "Rename a Hireling".into(),
                message: "Enter the new name.".into(),
                choices: Vec::new(),
                buttons: vec![(1, "Continue".into()), (2, "Cancel".into())],
                default_button: Some(1),
                cancel_button: Some(2),
                image: None,
            },
            Some(DialogInput {
                kind: InputKind::Text,
                minimum: 3,
                maximum: 18,
                initial: None,
            }),
            super::rules::Selection::HirelingRenameName(RenamePrompt {
                selector: dialog,
                selection,
            }),
        ).map(super::ServerModalOutcome::Reply);
    }
    owner.states.server_modals.offer_rule(
        root,
        dialog,
        super::rules::Selection::HirelingStore(selection),
    ).map(super::ServerModalOutcome::Reply)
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
    let (selection, value, _) = owner.states.server_modals.rule_selection(root, answer)?;
    let rejected = || super::ServerModalOutcome::Receipt(
        ReceiptOutcome::Committed((CommandStatus::Rejected, Vec::new())),
    );
    match selection {
        super::rules::Selection::HirelingRenameName(prompt) => {
            if answer.button_id == 2 {
                return Some(owner.states.server_modals.finish_rule(root, answer)
                    .map_or_else(rejected, super::ServerModalOutcome::Reply));
            }
            let reply = advance_rename(owner, admitted, root, answer, prompt, value).await;
            if reply.is_none() {
                owner.states.server_modals.refused_rule(root, answer)?;
            }
            Some(reply.map_or_else(rejected, super::ServerModalOutcome::Reply))
        }
        super::rules::Selection::HirelingStore(selection) if value.is_none() => {
            Some(complete(owner, admitted, root, command_id, answer, selection, original_payload)
                .await.unwrap_or_else(rejected))
        }
        _ => None,
    }
}

async fn advance_rename(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    answer: Answer,
    RenamePrompt {
        selector,
        mut selection,
    }: RenamePrompt,
    value: Option<InputValue>,
) -> Option<Vec<u8>> {
    let Some(InputValue::Text(name)) = value else {
        return None;
    };
    let name = canonical_hireling_name(&name)?;
    let runtime = owner.runtime.lock().await;
    if !super::actor_is_current(&runtime, admitted)
        || owner.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) != Some(root)
    {
        return None;
    }
    selection.customization = Some(StoreHirelingCustomization {
        name: Some(name),
        ..StoreHirelingCustomization::default()
    });
    owner.states.server_modals.advance_input_rule(
        root,
        answer,
        selector,
        super::rules::Selection::HirelingStore(selection),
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
        paid_awaiting_delivery: admitted.continuity.selected_capabilities
            .contains(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1),
        refusal_reason: admitted.continuity.selected_capabilities
            .contains(wire::CAPABILITY_STORE_REFUSAL_REASON_V1),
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
    paid_awaiting_delivery: bool,
    refusal_reason: bool,
}

/// What the player reads about a settled purchase.
fn message(
    code: wire::StorePurchaseCode,
    reason: Option<wire::StoreRefusalReason>,
) -> String {
    use wire::{StorePurchaseCode as Code, StoreRefusalReason as Reason};
    if let Some(reason) = reason {
        let reason = match reason {
            Reason::NameUnavailable => "The name is taken, reserved or not allowed.",
            Reason::AlreadyOwned => "The service is already owned or active.",
            Reason::LimitReached => "The purchase does not fit under a limit.",
            Reason::TargetIneligible => "The recipient cannot receive this service.",
            Reason::Refunded => "The purchase was refunded before it was applied.",
            Reason::Other => "The service could not be applied.",
        };
        return format!("{reason} The refund appears in the coin history.");
    }
    match code {
        Code::Accepted => "The purchase is complete.",
        Code::StaleQuote => "The offer has changed. Reload the Store and try again.",
        Code::OfferUnavailable => "The offer is not available.",
        Code::PurchaseDisabled => "Purchases are currently disabled.",
        Code::InsufficientBalance => "You do not have enough coins.",
        Code::AccountRestricted => "Purchases are not available for this account.",
        Code::PaidAwaitingDelivery => "Paid, awaiting delivery. You will not be charged again.",
    }
    .to_owned()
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
        if status != CommandStatus::Accepted && bytes.is_empty() {
            return (status, Vec::new());
        }
        let Ok((result, reason)) = wire::decode_purchase_result_with_reason(
            self.paid_awaiting_delivery, self.refusal_reason, &bytes,
        ) else {
            return (CommandStatus::Rejected, Vec::new());
        };
        // Notification is presentation; a lost connection cannot erase a committed result.
        let _ = owner.states.server_modals.notify(
            self.root,
            Dialog {
                id: 1,
                title: "Store purchase".into(),
                message: message(result.code, reason),
                choices: Vec::new(),
                buttons: vec![(1, "Close".into())],
                default_button: Some(1),
                cancel_button: Some(1),
                image: None,
            },
        );
        if status == CommandStatus::Accepted {
            (status, self.reply.clone())
        } else {
            (status, Vec::new())
        }
    }
}
