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
    p.feedback = None;
    Some(c)
}
pub fn apply_result(p: &mut ItemForgePanel, r: &ServerMechanicResponse) {
    let was_pending = p.pending;
    p.pending = false;
    let submitted = p.submitted.take();
    let reason = RefusalReason::decode(&r.payload);
    if reason.is_none()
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
                p.resource_dialog.result(reply.clone());
            }
            p.decoded = Some(reply);
            p.feedback = None;
        } else {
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
        let submitted_mutation = submitted.is_some_and(|request| {
            request.operation != oteryn_client_runtime::cui3::item_forge::Operation::QueryHistory
        });
        if submitted_mutation && submitted == p.retry {
            match (r.status, reason) {
                (
                    CommandStatus::Rejected | CommandStatus::DuplicateReplay,
                    Some(RefusalReason::Uncertain),
                ) => p.retry_uncertain = true,
                (
                    CommandStatus::Rejected | CommandStatus::DuplicateReplay,
                    Some(RefusalReason::Busy),
                ) if p.retry_uncertain => {}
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
        p.feedback = Some(if submitted_mutation && p.retry_uncertain {
            "The forge outcome is unconfirmed. Retry the same attempt.".into()
        } else {
            reason.map_or_else(
                || lfmt!("Server refused forge action: {:?}", r.status),
                |reason| lfmt!("Server refused forge action: {:?}", reason),
            )
        });
        if was_pending
            && submitted.is_some_and(|r| {
                oteryn_client_runtime::forge_preview::resource_operation(r.operation)
            })
        {
            if p.retry_uncertain {
                p.resource_dialog.message(
                    "The operation result could not be confirmed. Retry the same attempt.",
                );
            } else {
                p.resource_dialog.message("The server refused the resource operation. Refresh your resources before another attempt.");
            }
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
    fn terminal_cooldown_forge_reply_releases_a_retried_occurrence() -> Result<(), &'static str> {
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
                request(&mut panel, command(original.clone())).ok_or("same occurrence retry")?;
            }
            apply_result(
                &mut panel,
                &ServerMechanicResponse {
                    command_id: if retried { 2 } else { 1 },
                    status,
                    server_sequence: 2,
                    payload: RefusalReason::Cooldown.encode().to_vec(),
                },
            );
            assert_eq!(panel.retry, None);
            assert!(!panel.retry_uncertain);
            request(&mut panel, command(next.to_vec())).ok_or("new paid action")?;
        }
        Ok(())
    }

    #[test]
    fn first_busy_forge_reply_releases_the_occurrence() -> Result<(), &'static str> {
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
        let original = attempt.encode().ok_or("Forge request")?;
        let next = Request {
            occurrence: [2; 16],
            ..attempt
        }
        .encode()
        .ok_or("next Forge request")?;
        for status in [CommandStatus::Rejected, CommandStatus::DuplicateReplay] {
            let mut panel = ItemForgePanel {
                selected: true,
                ..Default::default()
            };
            request(&mut panel, command(original.to_vec())).ok_or("original submit")?;
            apply_result(
                &mut panel,
                &ServerMechanicResponse {
                    command_id: 1,
                    status,
                    server_sequence: 1,
                    payload: RefusalReason::Busy.encode().to_vec(),
                },
            );
            assert_eq!(panel.retry, None);
            request(&mut panel, command(next.to_vec())).ok_or("new paid action")?;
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
