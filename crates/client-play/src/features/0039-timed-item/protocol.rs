use crate::play::{
    Outbox,
    feature_0115_mail::protocol::{accepted, handle},
    mailbox::lock,
};
use oteryn_client_runtime::{
    raw_feature::{FeatureCommand, GatedCommandResult},
    timed_item as wire,
};
use oteryn_client_ui::timed_item::{Intent, Panel};
pub(in crate::play) fn command(
    panel: &Panel,
    intent: Intent,
    repair_npc: Option<oteryn_session::EntityRef>,
) -> Result<FeatureCommand, String> {
    let (action, npc) = match intent {
        Intent::Inspect => (wire::TimedAction::Inspect, None),
        Intent::Use => (wire::TimedAction::Use, None),
        Intent::Repair => (
            wire::TimedAction::Repair,
            Some(repair_npc.ok_or("Talk to Aldo to repair worn soft boots")?),
        ),
    };
    let payload = wire::encode_timed_item_intent(wire::TimedItemIntent {
        action,
        target: handle(&panel.fields[0])?,
        expected_revision: panel.fields[1]
            .trim()
            .parse()
            .map_err(|_| tr!("Enter the expected item revision"))?,
        npc,
    })
    .map_err(|_| tr!("Invalid timed item request"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_TIMED_ITEM_V1,
        kind: wire::COMMAND_TYPE_TIMED_ITEM_INTENT,
        payload,
    })
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;

    // Timed refusals carry a typed result even when the envelope status is Rejected.
    let state = match wire::decode_timed_item_result_with_refusal_revision(&result.payload) {
        Ok(state) => state,
        Err(_) => {
            panel.feedback = if accepted(result) {
                tr!("Invalid timed item reply")
            } else {
                tr!("The server refused the request")
            }
            .into();
            return;
        }
    };
    use wire::TimedDisposition as Disposition;
    if state.revision != 0
        && matches!(state.disposition, Disposition::Rejected | Disposition::Stale)
    {
        panel.fields[1] = state.revision.to_string();
    }
    panel.feedback = match state.disposition {
        Disposition::Rejected => tr!("The server refused the timed item request"),
        Disposition::Stale => tr!("The item revision is stale; inspect the item again"),
        Disposition::InsufficientFunds => tr!("Insufficient funds for repair"),
        Disposition::Ok if !accepted(result) => tr!("The server refused the request"),
        Disposition::Ok => {
            panel.fields[1] = state.revision.to_string();
            panel.summary = lfmt!("Revision {} | Charges {:?} | Remaining ms {:?}\r\nRetired: {} | Repair fee: {} gold", state.revision, state.charges, state.remaining_ms, state.retired, state.fee_gold);
            tr!("Timed item updated")
        }
    }.into();
}

impl Outbox {
    pub(in crate::play) fn timed_repair_retry(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) -> Option<FeatureCommand> {
        let mut intent = wire::decode_timed_item_intent(&command.payload).ok()?;
        if intent.action != wire::TimedAction::Repair {
            return None;
        }
        let state = wire::decode_timed_item_result_with_refusal_revision(&result.payload).ok()?;
        if state.disposition != wire::TimedDisposition::Stale
            || state.revision == 0
            || state.revision == intent.expected_revision
        {
            return None;
        }

        let mut mailbox = lock(&self.0);
        let properties = &mailbox.properties;
        let panel = &properties.timed_item;
        if !panel.open
            || !panel.pending
            || properties.timed_item_deferred.is_some()
            || super::input::repair_npc(&mailbox) != intent.npc
            || super::input::preferred_repair_target(&mailbox, &panel.fields[0]) != Some(intent.target)
        {
            return None;
        }

        intent.expected_revision = state.revision;
        let payload = wire::encode_timed_item_intent(intent).ok()?;
        mailbox.properties.timed_item.fields[1] = state.revision.to_string();
        Some(FeatureCommand {
            payload,
            ..command.clone()
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
mod revision_tests {
    use super::*;
    #[test]
    fn confirmed_revision_drives_next_action() -> Result<(), Box<dyn std::error::Error>> {
        let mut panel = Panel::default();
        panel.fields[0] = "7".into();
        panel.fields[1] = "0".into();
        for revision in [2, 3] {
            let request = command(&panel, Intent::Inspect, None)?;
            panel.pending = true;
            panel.pending_kind = request.kind;
            apply(&mut panel, &request, &GatedCommandResult {
                command_id: 1, server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_timed_item_result(wire::TimedItemResult {
                    disposition: wire::TimedDisposition::Ok, revision,
                    charges: Some(8), remaining_ms: None, retired: false, fee_gold: 0,
                }).map_err(|e| format!("{e:?}"))?,
            });
            let next = command(&panel, Intent::Use, None)?;
            assert_eq!(wire::decode_timed_item_intent(&next.payload).map_err(|e| format!("{e:?}"))?.expected_revision, revision);
        }
        Ok(())
    }
}
