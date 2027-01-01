use crate::play::{Outbox, mailbox::lock};
use crate::{combat_input::PlayCommand, play::mailbox::{
    Mailbox,
    logout::{ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeReplyDecoder, ExchangeRequest, ExchangeSlot, Release},
    outcome_notices::Family,
}};
use oteryn_client_runtime::{imbue::{self, ImbueResponse, imbuement as wire}, raw_feature::FeatureCommand};
use oteryn_client_ui::imbue::{ImbuePanel, Intent};
use oteryn_session::{GatedCommandResult, SessionError};
use tokio::sync::mpsc::UnboundedSender;

pub(super) fn register(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, intent: Intent) {
    if mailbox.world_input_blocked()
        || mailbox.imbue.protection_pending.is_some()
        || mailbox.connection.imbue_reservation.is_some()
    {
        return;
    }
    let mut panel = mailbox.imbue.clone();
    let Some(command) = oteryn_client_ui::imbue::request(&mut panel, intent) else {
        mailbox.imbue.feedback = panel.feedback;
        return;
    };
    let Ok(payload) = wire::encode_imbuement_request(&command.0) else { return };
    let mutation = command.0.action != wire::ImbuementAction::Query;
    mailbox.register_fifo_exchange(commands, ExchangeRequest {
        kind: if mutation { ExchangeKind::Mutation } else { ExchangeKind::Read },
        command: FeatureCommand { capability: wire::CAPABILITY_IMBUE_V1, kind: wire::COMMAND_TYPE_IMBUEMENT, payload },
        stamp: None,
        recovery: None,
        projection: Box::new(ImbueExchange { prepared: Some(panel), item: command.0.item, mutation }),
    });
}

#[derive(Debug)]
struct ImbueExchange {
    prepared: Option<ImbuePanel>,
    item: oteryn_session::ItemHandle,
    mutation: bool,
}

fn decode_registered(
    command: &FeatureCommand,
    result: GatedCommandResult,
    selected: &dyn Fn(u32) -> bool,
) -> Result<ExchangeReply, SessionError> {
    let request = wire::decode_imbuement_request(&command.payload)
        .map_err(|_| SessionError::SessionUnusable)?;
    let response = imbue::decode_reply(&request, &result, selected(wire::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1))?;
    Ok(ExchangeReply::Decoded { command_id: result.command_id, response: Box::new(response) })
}

impl ExchangeProjection for ImbueExchange {
    fn slot(&self) -> Option<ExchangeSlot> { Some(ExchangeSlot::Imbue) }

    fn reply_decoder(&self) -> Option<ExchangeReplyDecoder> { Some(decode_registered) }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool {
        let Some(panel) = self.prepared.take() else { return false };
        mailbox.connection.imbue_reservation = Some(id);
        mailbox.imbue = panel;
        true
    }

    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool {
        mailbox.connection.imbue_reservation == Some(id)
            && mailbox.imbue.pending
            && mailbox.imbue.item == Some(self.item)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, current: bool) -> ExchangeReduction {
        if let ExchangeReply::Decoded { response, .. } = reply
            && let Ok(response) = response.downcast::<ImbueResponse>()
        {
            if current {
                oteryn_client_ui::imbue::apply_result(&mut mailbox.imbue, &response);
            }
            if self.mutation {
                let feedback = if current {
                    mailbox.imbue.feedback
                } else {
                    let mut panel = ImbuePanel::default();
                    oteryn_client_ui::imbue::apply_result(&mut panel, &response);
                    panel.feedback
                };
                let feedback = feedback.unwrap_or_else(|| tr!("Imbuement confirmed."));
                mailbox.connection.notices.confirm(ExchangeSlot::Imbue, feedback);
                let different_item = mailbox.imbue.item.is_some_and(|item| item != self.item);
                if (!current || mailbox.logout_pending()) && !different_item {
                    mailbox.imbue.feedback = Some(feedback);
                }
                // The read that waits behind this answer takes its text out of the panel at once.
                #[cfg(bevy_shell)]
                if !current
                    && (different_item
                        || !mailbox.imbue.open
                        || mailbox.panel_read_pending(crate::play::activity_scope::PanelRead::Imbue))
                    && !mailbox.terminal_claimed()
                {
                    mailbox.window_notice(
                        crate::play::feature_local_text_messages::view::NoticeKind::System,
                        feedback.into(),
                    );
                }
            }
        }
        ExchangeReduction::Applied
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, id: ExchangeId, outcome: ExchangeOutcome, sent: bool) {
        if self.mutation && sent && outcome == ExchangeOutcome::Released(Release::Uncertain) {
            mailbox.connection.notices.record(Family::Imbue, id, None);
        }
        if self.current(mailbox, id) {
            mailbox.imbue.pending = false;
            match outcome {
                ExchangeOutcome::Released(Release::QueueClosed) => {
                    mailbox.imbue.feedback = Some(tr!("The session has ended"));
                }
                ExchangeOutcome::Released(Release::Unavailable) => {
                    mailbox.imbue.feedback = Some(tr!("Unavailable in this session"));
                }
                ExchangeOutcome::Released(Release::Uncertain) => mailbox.imbue.invalidate_item_scope(),
                _ => {}
            }
        }
        if mailbox.connection.imbue_reservation == Some(id) {
            mailbox.connection.imbue_reservation = None;
        }
    }
}


impl Outbox {
    pub(in crate::play) fn imbue_items_changed(&self) {
        let mut mailbox = lock(&self.0);
        if let Some(item) = mailbox.imbue.item
            && !super::input::carried_items(&mailbox)
                .iter()
                .any(|entry| entry.handle == item)
        {
            mailbox.imbue.invalidate_item_scope();
        }
    }

    pub(in crate::play) fn imbue_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        let details_selected = mailbox.imbue.details_selected;
        let affordability_selected = mailbox.imbue.affordability_selected;
        let success_selected = mailbox.imbue.success_selected;
        mailbox.imbue = oteryn_client_ui::imbue::ImbuePanel {
            selected,
            details_selected,
            affordability_selected,
            success_selected,
            open: mailbox.panel_open_during_init(crate::play::activity_scope::PanelRead::Imbue),
            tracker_open: mailbox.panel_open_during_init(crate::play::activity_scope::PanelRead::ImbueTracker),
            tracker_hidden: mailbox.imbue.tracker_hidden,
            ..Default::default()
        };
        mailbox.imbue_shutdown = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn imbue_result(&self, response: &ImbueResponse) {
        if !self.fixture_settle_slot(ExchangeSlot::Imbue, ExchangeReply::Decoded {
            command_id: 1,
            response: Box::new(response.clone()),
        }) {
            oteryn_client_ui::imbue::apply_result(&mut lock(&self.0).imbue, response);
        }
    }

    pub(in crate::play) fn imbue_details_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        oteryn_client_ui::imbue::details::apply(&mut lock(&self.0).imbue, command, result);
    }
}

pub(in crate::play) fn equipment_inspection_result(
    mailbox: &mut crate::play::mailbox::Mailbox,
    response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
) {
    let scope = super::input::tracker::scope(mailbox);
    mailbox.imbue.equipment.reconcile(scope);
    let aside = mailbox.imbue.equipment.aside.take().is_some();
    if mailbox.world_input_blocked() {
        mailbox.imbue.equipment.pending = None;
        return;
    }
    if aside {
        mailbox.imbue.equipment.accept(response);
        return;
    }
    if matches!(mailbox.discovery.inspection.last_request,
        Some(oteryn_client_ui::inspection::Request::Item(item)) if mailbox.imbue.equipment.pending == Some(item))
    {
        mailbox.imbue.equipment.accept(response);
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_imbue_equipment(&self, inventory: oteryn_session::CharacterInventory) {
        lock(&self.0).depot.items.inventory = inventory;
    }
    pub fn bevy_imbue_initialize(&self) {
        self.imbue_initialize(true);
    }
    pub fn bevy_imbue_result(&self, response: &ImbueResponse) {
        self.imbue_result(response);
    }
}
