//! Crystal 201189f hireling.lua:676-708; gamestore/init.lua:1914-2020.
//! Collect rename input and select an identity before the ordinary Store owner buys the service.
use super::{ComposedFreshAdmission, owner::Root};
use crate::durability::store::canonical_hireling_name;
use crate::gameplay_transport::connection::AdmittedSession;
use oteryn_protocol_oteryn::{
    CommandStatus,
    server_modal::{
        Answer, Dialog,
        input::{CAPABILITY_SERVER_MODAL_INPUT_V1, DialogInput, InputKind, InputValue},
    },
    store::{self as wire, StoreHirelingCustomization, StorePurchaseRequest},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Selection {
    request: StorePurchaseRequest,
    customization: Option<StoreHirelingCustomization>,
    identities: Vec<[u8; 16]>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct RenamePrompt {
    selector: Dialog,
    selection: Selection,
}

impl Selection {
    pub(super) fn same_request(&self, other: &Self) -> bool {
        self.request == other.request && self.customization == other.customization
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
) -> Option<Vec<u8>> {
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
    let hirelings = owner
        .root
        .read_owned_hirelings(
            owner.character,
            owner.holder,
            admitted.item_fence?,
            *admitted.channel_id.as_bytes(),
        )
        .await
        .ok()?;
    if hirelings.is_empty() {
        return None;
    }
    let dialog = Dialog {
        id: 1,
        title: "Choose a Hireling".into(),
        message: "Select a hireling below".into(),
        choices: hirelings
            .iter()
            .enumerate()
            .map(|(i, hireling)| ((i + 1) as u8, format!("#{} - {}", i + 1, hireling.name)))
            .collect(),
        buttons: vec![(1, "Select".into()), (2, "Cancel".into())],
        default_button: Some(1),
        cancel_button: Some(2),
        image: None,
    };
    // Re-prove the connected actor after the fenced read, before publishing the offer.
    let runtime = owner.runtime.lock().await;
    if !super::actor_is_current(&runtime, admitted)
        || owner.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) != Some(root)
    {
        return None;
    }
    let selection = Selection {
        request,
        customization,
        identities: hirelings.into_iter().map(|h| h.id).collect(),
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
        );
    }
    owner.states.server_modals.offer_rule(
        root,
        dialog,
        super::rules::Selection::HirelingStore(selection),
    )
}

/// Outer None means an informational dialog; inner None preserves a retryable selection.
pub(super) async fn answer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    command_id: u64,
    payload: &[u8],
) -> Option<Option<Vec<u8>>> {
    let answer = Answer::decode(payload).ok()?;
    let (selection, value, _) = owner.states.server_modals.rule_selection(root, answer)?;
    match selection {
        super::rules::Selection::HirelingRenameName(prompt) => {
            if answer.button_id == 2 {
                return Some(owner.states.server_modals.finish_rule(root, answer));
            }
            let reply = advance_rename(owner, admitted, root, answer, prompt, value).await;
            if reply.is_none() {
                owner.states.server_modals.refused_rule(root, answer)?;
            }
            Some(reply)
        }
        super::rules::Selection::HirelingStore(selection) if value.is_none() => {
            Some(complete(owner, admitted, root, command_id, answer, selection).await)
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
) -> Option<Vec<u8>> {
    if !selected(admitted) {
        return None;
    }
    if answer.button_id == 2 {
        return owner.states.server_modals.finish_rule(root, answer);
    }
    let hireling = *selection
        .identities
        .get(usize::from(answer.choice_id?.checked_sub(1)?))?;
    let mut customization = selection.customization.unwrap_or_default();
    customization.hireling_id = Some(hireling);
    let purchase =
        wire::encode_hireling_purchase_request(&selection.request, &customization).ok()?;
    let (status, bytes) = super::super::store::execute(
        owner,
        admitted,
        command_id,
        wire::COMMAND_TYPE_STORE_PURCHASE,
        &purchase,
    )
    .await;
    if status != CommandStatus::Accepted {
        return None;
    }
    let result = wire::decode_purchase_result(&bytes).ok()?;
    let runtime = owner.runtime.lock().await;
    if !super::actor_is_current(&runtime, admitted)
        || owner.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) != Some(root)
    {
        return None;
    }
    let reply = owner.states.server_modals.finish_rule(root, answer)?;
    owner.states.server_modals.notify(
        root,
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
    )?;
    Some(reply)
}
