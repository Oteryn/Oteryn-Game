use crate::play::{
    Outbox, feature_0199_cyclopedia_character::input::refresh_inbox_summary_after_claim,
    mailbox::lock,
};
use oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION;

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn store_modal_select_attempted(
        &mut self,
        answer: oteryn_client_runtime::server_modal::Answer,
    ) {
        if answer.button_id != 2 && self.store.hireling_modal_id == Some(answer.dialog_id) {
            self.store.hireling_modal_unsubmitted = false;
            self.connection.recovering_hireling_purchase = true;
        }
    }

    pub(in crate::play) fn apply_store_modal_answer(
        &mut self,
        answer: oteryn_client_runtime::server_modal::Answer,
    ) {
        if self.store.hireling_modal_id != Some(answer.dialog_id) {
            return;
        }
        self.store.hireling_modal_id = None;
        let unsubmitted = std::mem::take(&mut self.store.hireling_modal_unsubmitted);
        if answer.button_id == 2 && self.connection.recovering_hireling_purchase && !unsubmitted {
            self.store.feedback =
                Some("Use Retry purchase to recover the original Hireling purchase.".into());
            return;
        }
        self.connection.recovering_hireling_purchase = false;
        // The dialog ACK confirms the choice. The purchase result arrives separately.
        if matches!(answer.button_id, 1 | 3) && answer.choice_id.is_some() {
            self.store.balance_refresh = true;
            self.connection.notices.confirm(
                crate::play::mailbox::logout::ExchangeSlot::HirelingCheckout,
                tr!("Hireling checkout answered. The purchase outcome is unknown."),
            );
        }
        if let (Some(record), Some(confirmation)) = (
            &self.connection.store_receipt,
            self.store.confirmed_purchase.take(),
        ) {
            record.clear_completed(&confirmation);
        }
        self.store.feedback = None;
    }
}

#[cfg(test)]
impl Outbox {
    pub(in crate::play) fn store_modal_answered(&self, answer: oteryn_client_runtime::server_modal::Answer) {
        lock(&self.0).apply_store_modal_answer(answer);
    }
}

impl Outbox {
    pub(in crate::play) fn store_initialize(&self, selected: bool, hireling_modal_selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.store.selected = selected;
        if mailbox.store.confirmed_purchase.is_none() {
            mailbox.restore_store_confirmation();
        }
        mailbox.store_inbox_query_queued &= selected;
        mailbox.store_inbox_request_opening = None;
        #[cfg(bevy_shell)]
        {
            mailbox.store_inbox_list_revision = mailbox.store_inbox_list_revision.wrapping_add(1);
        }
        mailbox.store.inbox = Default::default();
        mailbox.store.inbox_page_cursor = None;
        mailbox.store.inbox_query_pending = None;
        mailbox.store.claim = None;
        mailbox.store.cosmetic_tokens = None;
        mailbox.store.token_supported = false;
        mailbox.store.token_balance_refresh = false;
        mailbox.store.balance_refresh = false;
        mailbox.store.retained_feedback = None;
        mailbox.store.hireling_modal_selected = hireling_modal_selected;
        mailbox.store.hireling_modal_id = None;
        mailbox.store.hireling_modal_unsubmitted = false;
        mailbox.store.hireling_modal_input_selected = false;
        mailbox.initialize_store_gift();
    }
    pub(in crate::play) fn store_hireling_modal_input(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.store.hireling_modal_input_selected =
            selected && mailbox.store.hireling_modal_selected;
    }

    pub(in crate::play) fn store_extensions_initialize(&self, home: bool, name: bool) {
        let mut mailbox = lock(&self.0);
        let store = &mut mailbox.store;
        store.home_supported = home && store.selected;
        store.name_input_supported = name && store.selected;
        store.home_banners = None;
        store.home_banners_pending = false;
        store.name_input = None;
    }

    pub(in crate::play) fn store_extension_result(
        &self,
        command_type: u32,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        let mut mailbox = lock(&self.0);
        if mailbox.store.pending && mailbox.store.pending_action == command_type {
            oteryn_client_ui::store::apply_result(&mut mailbox.store, response);
        }
    }

    pub(in crate::play) fn store_tokens_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.store.token_supported = selected && mailbox.store.selected;
        mailbox.store.token_balance_refresh = mailbox.store.token_supported;
    }
    pub(in crate::play) fn store_lamp_result(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        use oteryn_client_runtime::world_interaction::world_object as wire;
        let mut mailbox = lock(&self.0);
        mailbox.store.pending = false;
        let current_opening = inbox_opening_is_current(&mut mailbox);
        use oteryn_client_runtime::server_mechanic::CommandStatus;
        if matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && matches!(
            wire::decode_use_result(&response.payload),
            Ok(wire::UseDisposition::Committed)
        ) {
            if current_opening {
                mailbox.store.inbox.lamp_definition = None;
            }
            mailbox.queue_hireling_management_refresh();
            mailbox.store_inbox_query_queued = mailbox.cyclopedia_character.inbox_items.open;
        } else if current_opening {
            mailbox.store.feedback = Some(
                "The Hireling could not be placed here. Stand on an interior tile in your House."
                    .into(),
            );
        }
    }

    pub(in crate::play) fn store_result(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        use oteryn_client_runtime::cui3::store::{COMMAND_TYPE_STORE_INBOX_CLAIM, StoreClaimCode};
        let mut mailbox = lock(&self.0);
        let confirmation = mailbox.store.confirmed_purchase.clone();
        let action = mailbox.store.pending_action;
        let modal_input = mailbox.server_modal.input_selected();
        let coin_history = mailbox.store.coin_history.pending;
        let inbox_claim =
            action == COMMAND_TYPE_STORE_INBOX_CLAIM && mailbox.store.inbox_query_pending.is_none();
        let retained = mailbox.store.retained_feedback.clone();
        // An opening abandoned by the Inbox says nothing about another request's reply.
        let opening_is_current = inbox_opening_is_current(&mut mailbox);
        let mut retired_claim;
        let panel = if opening_is_current || action != COMMAND_TYPE_STORE_INBOX_CLAIM {
            #[cfg(bevy_shell)]
            if action == COMMAND_TYPE_STORE_INBOX_CLAIM {
                mailbox.store_inbox_list_revision =
                    mailbox.store_inbox_list_revision.wrapping_add(1);
            }
            &mut mailbox.store
        } else {
            mailbox.store.pending = false;
            mailbox.store.inbox_query_pending = None;
            if !inbox_claim {
                return;
            }
            // Keep the retired receipt separate from the current Inbox projection.
            retired_claim = oteryn_client_ui::store::StorePanel {
                pending_action: action,
                ..Default::default()
            };
            &mut retired_claim
        };
        oteryn_client_ui::store::apply_result_with_modal_input(panel, response, modal_input);
        let terminal_purchase =
            matches!(action, 185 | 6188 | COMMAND_TYPE_HIRELING_STORE_SELECTION)
                && panel.confirmed_purchase.is_none();
        let quantity_changed = inbox_claim
            && panel.feedback.is_none()
            && panel.claim.as_ref().is_some_and(|claim| {
                matches!(
                    claim.result,
                    StoreClaimCode::Committed | StoreClaimCode::Revoked
                )
            });
        let text = if let Some(feedback) = &panel.feedback {
            // A background read keeps the earlier message, which was already announced.
            match &retained {
                Some(retained) if feedback == retained => return,
                Some(retained) => feedback
                    .strip_prefix(retained.as_str())
                    .map_or(feedback.as_str(), str::trim_start)
                    .to_owned(),
                None => feedback.clone(),
            }
        } else if matches!(action, 185 | 6188)
            && let Some(purchase) = &panel.purchase
        {
            oteryn_client_ui::store::purchase_notice(purchase.code).into()
        } else if inbox_claim && let Some(claim) = &panel.claim {
            match claim.result {
                StoreClaimCode::Committed => "Item claimed from the Store Inbox.",
                StoreClaimCode::Revoked => "This delivery was revoked and removed from the Store Inbox.",
                StoreClaimCode::NotClaimable => "This delivery is no longer claimable. Refresh the Store Inbox for its current status.",
                StoreClaimCode::Rejected => "The server refused the claim. Refresh the Store Inbox before trying again.",
            }.into()
        } else if action == 183 {
            "Store catalogue updated.".into()
        } else if action == 184 {
            if coin_history {
                "Coin history updated.".into()
            } else {
                "Store purchase history updated.".into()
            }
        } else {
            return;
        };
        if terminal_purchase {
            if action == COMMAND_TYPE_HIRELING_STORE_SELECTION {
                mailbox.connection.recovering_hireling_purchase = false;
            }
            if let (Some(record), Some(confirmation)) =
                (&mailbox.connection.store_receipt, confirmation)
            {
                record.clear_completed(&confirmation);
            }
        }
        if quantity_changed {
            refresh_inbox_summary_after_claim(&mut mailbox);
        }
        let received = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        #[cfg(bevy_shell)]
        mailbox.window_notice(
            crate::play::feature_local_text_messages::view::NoticeKind::Store,
            text.clone(),
        );
        mailbox.chat.console.push_notice(
            oteryn_client_ui::chat::NoticeClass::Store,
            &text,
            received,
        );
    }
}

fn inbox_opening_is_current(mailbox: &mut crate::play::mailbox::Mailbox) -> bool {
    mailbox
        .store_inbox_request_opening
        .take()
        .is_none_or(|opening| opening.is_current(mailbox))
}
