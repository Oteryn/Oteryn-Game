use super::super::{AdmittedSession, ExactActorRef, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, mail::{MailIntent, decode_intent}};
use std::num::NonZeroU64;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(authority: &A, actor: ExactActorRef, admitted: &AdmittedSession, command: ClientCommandView<'_>, item_view: &Option<SessionItemView>) -> Option<Dispatch> {
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    let resolve = |raw| item_view.as_ref()?.resolve(NonZeroU64::new(raw)?);
    let (item, mailbox) = match decode_intent(command.payload).ok() {
        Some(MailIntent::Post { item_handle, mailbox_handle }) => (resolve(item_handle), resolve(mailbox_handle)),
        Some(MailIntent::WriteText { item_handle, .. }) => (resolve(item_handle), None),
        _ => (None, None),
    };
    match authority
        .mail_command(actor, *admitted, command.command_id, command.payload, item, mailbox)
        .await
    {
        Some(outcome) => Some(Dispatch::Reply(CommandStatus::Accepted, vec![outcome as u8])),
        None => {
            let write = crate::gameplay_transport::current_write();
            Some(Dispatch::Interrupted(write))
        }
    }
}

pub(in super::super) fn changes_inventory(command_type: u32, payload: &[u8]) -> bool {
    use oteryn_protocol_oteryn::mail::{COMMAND_TYPE_MAIL, MailOutcome};
    command_type == u32::from(COMMAND_TYPE_MAIL)
        && matches!(payload, [outcome] if *outcome == MailOutcome::TextWritten as u8
            || *outcome == MailOutcome::Posted as u8)
}
