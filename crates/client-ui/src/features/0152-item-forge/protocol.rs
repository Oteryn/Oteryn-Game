#[path = "protocol/reply.rs"]
pub mod reply;
use super::ItemForgePanel;
use oteryn_client_runtime::cui3::item_forge::{COMMAND_TYPE_ITEM_FORGE, RefusalReason, Request};
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
use std::num::NonZeroU64;
pub fn command(payload: Vec<u8>) -> ServerMechanicCommand {
    ServerMechanicCommand {
        capability: 152,
        command_type: COMMAND_TYPE_ITEM_FORGE,
        payload,
    }
}
pub fn control_request(p: &mut ItemForgePanel) -> Option<ServerMechanicCommand> {
    if p.query_current_dust {
        return request(
            p,
            ServerMechanicCommand {
                capability: 152,
                command_type:
                    oteryn_client_runtime::cui3::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY,
                payload: Vec::new(),
            },
        );
    }
    let pair = p.operation.requires_pair();
    let r = Request {
        operation: p.operation,
        occurrence: p.occurrence,
        first_item: pair.then(|| NonZeroU64::new(p.first_item)).flatten(),
        second_item: pair.then(|| NonZeroU64::new(p.second_item)).flatten(),
        boost: p.boost,
        protect: p.protect,
        history_limit: if p.operation
            == oteryn_client_runtime::cui3::item_forge::Operation::QueryHistory
        {
            p.history_limit
        } else {
            0
        },
    };
    let Some(bytes) = r.encode() else {
        p.feedback = Some(tr!("Select valid items and forge options").into());
        return None;
    };
    request(p, command(bytes.to_vec()))
}
pub fn request(p: &mut ItemForgePanel, c: ServerMechanicCommand) -> Option<ServerMechanicCommand> {
    if !p.selected || p.pending {
        return None;
    }
    let submitted = (c.command_type == COMMAND_TYPE_ITEM_FORGE)
        .then(|| Request::decode(&c.payload))
        .flatten();
    if let Some(submitted) = submitted.filter(|request| {
        request.operation != oteryn_client_runtime::cui3::item_forge::Operation::QueryHistory
    }) {
        if p.retry.is_some_and(|retry| retry != submitted) {
            p.feedback = Some(
                "Resolve or retry the same existing attempt before another paid action".into(),
            );
            return None;
        }
        p.retry_uncertain |= p.retry.is_some();
        p.retry = Some(submitted);
    }
    p.submitted = submitted;
    p.pending = true;
    clear_feedback(p, submitted.is_some_and(paid));
    Some(c)
}
fn paid(request: Request) -> bool {
    request.operation != oteryn_client_runtime::cui3::item_forge::Operation::QueryHistory
}
/// A read keeps what the server said about the last paid attempt.
fn clear_feedback(p: &mut ItemForgePanel, paid: bool) {
    if paid || !p.paid_feedback {
        p.feedback = None;
        p.paid_feedback = false;
    }
}
pub fn apply_result(p: &mut ItemForgePanel, r: &ServerMechanicResponse) {
    let was_pending = p.pending;
    p.pending = false;
    let submitted = p.submitted.take();
    let submitted_mutation = submitted.is_some_and(paid);
    let reason = RefusalReason::decode(&r.payload);
    if reason.is_none()
        && !(r.status == CommandStatus::DuplicateReplay && r.payload.is_empty())
        && matches!(
            r.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        )
    {
        p.response.clone_from(&r.payload);
        if let Some(reply) = super::reply::decode(&r.payload) {
            if let Some(attempt) = submitted.filter(|request| {
                request.operation
                    != oteryn_client_runtime::cui3::item_forge::Operation::QueryHistory
            }) {
                if !matches!(&reply, super::reply::Reply::Result(receipt) if receipt.operation == attempt.operation)
                {
                    p.paid_feedback = true;
                    p.feedback =
                        Some("Outcome did not match the attempt; retry the same occurrence".into());
                    if oteryn_client_runtime::forge_preview::resource_operation(attempt.operation) {
                        p.resource_dialog.message("The reply did not match this operation. Check Forge history before retrying the same unresolved attempt.");
                    }
                    return;
                }
                if let super::reply::Reply::Result(receipt) = &reply
                    && attempt.operation.requires_pair()
                {
                    super::exaltation::show_result(p, attempt, receipt.clone());
                    p.preview.items.retain(|item| {
                        Some(item.handle) != attempt.first_item
                            && Some(item.handle) != attempt.second_item
                    });
                    p.preview.page = None;
                    p.preview.refresh = true;
                    p.tier_effects.clear();
                }
                p.retry = None;
                p.retry_uncertain = false;
                p.preview.invalidate();
            }
            if was_pending
                && (submitted.is_some_and(|r| {
                    r.operation == oteryn_client_runtime::cui3::item_forge::Operation::QueryHistory
                        || oteryn_client_runtime::forge_preview::resource_operation(r.operation)
                }) || matches!(reply, super::reply::Reply::CurrentDust { .. }))
            {
                // A history read leaves an outcome the player has not dismissed.
                if !matches!(
                    p.resource_dialog.content,
                    Some(super::resource_dialog::Content::Exaltation { .. })
                ) {
                    p.resource_dialog.result(reply.clone());
                }
            }
            p.decoded = Some(reply);
            clear_feedback(p, submitted_mutation);
        } else {
            p.paid_feedback = submitted_mutation;
            p.feedback = Some(tr!("Invalid forge reply; refresh to retry").into());
            if was_pending
                && submitted.is_some_and(|r| {
                    oteryn_client_runtime::forge_preview::resource_operation(r.operation)
                })
            {
                p.resource_dialog.message("The operation result could not be confirmed. Check Forge history; no new operation was submitted.");
            }
        }
    } else {
        if submitted_mutation && submitted == p.retry {
            match (r.status, reason) {
                (
                    CommandStatus::Rejected | CommandStatus::DuplicateReplay,
                    Some(RefusalReason::Uncertain | RefusalReason::Busy),
                ) => p.retry_uncertain = true,
                (CommandStatus::Rejected | CommandStatus::DuplicateReplay, Some(_)) => {
                    p.retry = None;
                    p.retry_uncertain = false;
                    p.preview.invalidate();
                }
                (CommandStatus::Rejected, None) if !p.retry_uncertain => {
                    p.retry = None;
                    p.preview.invalidate();
                }
                _ => {}
            }
        }
        let message = match reason {
            Some(reason) => refusal_text(reason),
            None if r.status == CommandStatus::DuplicateOutcomeExpired => {
                tr!("The Forge action result expired. Check Forge history before retrying.")
            }
            None => tr!("The server refused the Forge action."),
        };
        let feedback = if submitted_mutation && p.retry_uncertain {
            match reason {
                Some(RefusalReason::Busy) => {
                    tr!("The Forge is busy. Retry the same attempt.").into()
                }
                Some(RefusalReason::Uncertain) => message.into(),
                _ => lfmt!(
                    "{} The earlier outcome is unconfirmed. Retry the same attempt.",
                    message
                ),
            }
        } else {
            message.into()
        };
        if was_pending
            && submitted.is_some_and(|r| {
                oteryn_client_runtime::forge_preview::resource_operation(r.operation)
            })
        {
            p.resource_dialog.message(&feedback);
        }
        p.paid_feedback = submitted_mutation;
        p.feedback = Some(feedback);
    }
}
fn refusal_text(reason: RefusalReason) -> &'static str {
    match reason {
        RefusalReason::InvalidRequest => {
            tr!("The Forge request was invalid. Check the selected items and options.")
        }
        RefusalReason::CapabilityUnavailable => {
            tr!("This Forge action is unavailable in this session.")
        }
        RefusalReason::SessionStale => tr!("Your Forge session expired. Open the Forge again."),
        RefusalReason::Busy => tr!("The Forge is busy."),
        RefusalReason::CharacterDead => tr!("You cannot use the Forge while dead."),
        RefusalReason::ControlUnavailable => {
            tr!("You cannot use the Forge while character controls are unavailable.")
        }
        RefusalReason::NotAtForge => tr!("Move closer to the Forge."),
        RefusalReason::InvalidItemHandle => {
            tr!("The selected item is no longer available. Refresh your items.")
        }
        RefusalReason::UnsupportedItem => tr!("The selected item cannot be used in the Forge."),
        RefusalReason::WrongTier => tr!("The selected item has the wrong tier."),
        RefusalReason::WrongClassification => {
            tr!("The selected item has the wrong classification.")
        }
        RefusalReason::ItemsNotMatching => tr!("Choose two different copies of the same item."),
        RefusalReason::ConvergenceRules => {
            tr!("Convergence requires class 4 items for the same equipment slot.")
        }
        RefusalReason::InsufficientDust => tr!("You do not have enough Forge dust."),
        RefusalReason::InsufficientGold => tr!("You do not have enough gold."),
        RefusalReason::InsufficientCores => tr!("You do not have enough exalted cores."),
        RefusalReason::InsufficientSlivers => tr!("You do not have enough slivers."),
        RefusalReason::NoRoom => tr!("Make room in your inventory for the Forge result."),
        RefusalReason::Overweight => tr!("You cannot carry the weight of the Forge result."),
        RefusalReason::MaximumDustLimit => tr!("Your dust limit is already at its maximum."),
        RefusalReason::DustLimitChanged => {
            tr!("Your dust limit changed. Refresh your Forge resources.")
        }
        RefusalReason::Cooldown => tr!("Wait before using the Forge again."),
        RefusalReason::CapacityExhausted => tr!("You have reached the Forge capacity limit."),
        RefusalReason::Uncertain => {
            tr!("The Forge outcome is unconfirmed. Retry the same attempt.")
        }
    }
}

/// Read-only projection through the existing Forge capability.
pub fn preview_request(
    panel: &mut ItemForgePanel,
    selection: oteryn_client_runtime::forge_preview::Selection,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    super::preview::request(panel, selection)
}

#[cfg(test)]
// Direct fixture construction keeps the wire assertions readable.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn uncertain_refusal_allows_only_the_submitted_occurrence() -> Result<(), &'static str> {
        use oteryn_client_runtime::cui3::item_forge::{Operation, RefusalReason};

        let mut p = ItemForgePanel {
            selected: true,
            ..Default::default()
        };
        let submitted = Request {
            operation: Operation::DustToSlivers,
            occurrence: [1; 16],
            first_item: None,
            second_item: None,
            boost: false,
            protect: false,
            history_limit: 0,
        };
        let original = submitted.encode().ok_or("original request")?;
        request(&mut p, command(original.to_vec())).ok_or("submit original")?;
        let fresh = Request {
            occurrence: [2; 16],
            ..submitted
        }
        .encode()
        .ok_or("fresh request")?;
        for (command_id, reason) in [(1, RefusalReason::Uncertain), (2, RefusalReason::Busy)] {
            apply_result(
                &mut p,
                &ServerMechanicResponse {
                    command_id,
                    status: CommandStatus::Rejected,
                    server_sequence: command_id,
                    payload: reason.encode().to_vec(),
                },
            );
            assert!(request(&mut p, command(fresh.to_vec())).is_none());
            assert_eq!(
                request(&mut p, command(original.to_vec()))
                    .ok_or("retry original")?
                    .payload,
                original
            );
        }
        Ok(())
    }

    #[test]
    fn definitive_forge_refusal_releases_a_retried_occurrence() -> Result<(), &'static str> {
        use oteryn_client_runtime::cui3::item_forge::Operation;
        let attempt = Request {
            operation: Operation::DustToSlivers,
            occurrence: [1; 16],
            first_item: None,
            second_item: None,
            boost: false,
            protect: false,
            history_limit: 0,
        };
        let original = attempt.encode().ok_or("Forge request")?.to_vec();
        let next = Request {
            occurrence: [2; 16],
            ..attempt
        }
        .encode()
        .ok_or("next Forge request")?;
        for reason in [
            RefusalReason::InsufficientDust,
            RefusalReason::Cooldown,
            RefusalReason::CapacityExhausted,
        ] {
            for (retried, status) in [
                (true, CommandStatus::Rejected),
                (true, CommandStatus::DuplicateReplay),
                (false, CommandStatus::DuplicateReplay),
            ] {
                let mut panel = ItemForgePanel {
                    selected: true,
                    ..Default::default()
                };
                request(&mut panel, command(original.clone())).ok_or("original submit")?;
                if retried {
                    apply_result(
                        &mut panel,
                        &ServerMechanicResponse {
                            command_id: 1,
                            status: CommandStatus::Rejected,
                            server_sequence: 1,
                            payload: RefusalReason::Uncertain.encode().to_vec(),
                        },
                    );
                    request(&mut panel, command(original.clone()))
                        .ok_or("same occurrence retry")?;
                }
                apply_result(
                    &mut panel,
                    &ServerMechanicResponse {
                        command_id: if retried { 2 } else { 1 },
                        status,
                        server_sequence: 2,
                        payload: reason.encode().to_vec(),
                    },
                );
                assert_eq!(panel.retry, None);
                assert!(!panel.retry_uncertain);
                request(&mut panel, command(next.to_vec())).ok_or("new paid action")?;
            }
        }
        Ok(())
    }

    #[test]
    fn controls_encode_reply_and_refusal() {
        let mut p = ItemForgePanel {
            selected: true,
            operation: oteryn_client_runtime::cui3::item_forge::Operation::Fusion,
            occurrence: [1; 16],
            first_item: 2,
            second_item: 3,
            ..Default::default()
        };
        let c = control_request(&mut p).unwrap();
        assert_eq!(c.payload.len(), 51);
        assert_eq!(
            Request::decode(&c.payload)
                .unwrap()
                .first_item
                .unwrap()
                .get(),
            2
        );
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: vec![7],
            },
        );
        assert_eq!(p.response, [7]);
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 2,
                status: CommandStatus::Rejected,
                server_sequence: 2,
                payload: vec![],
            },
        );
        assert!(p.feedback.unwrap().contains("refused"));
    }
}

#[cfg(test)]
#[path = "tests/e2e_p18.rs"]
mod e2e_p18;

#[cfg(test)]
#[path = "tests/overlays.rs"]
mod overlay_tests;
