use crate::play::{Stepper, feature_0115_mail::protocol::accepted};
use oteryn_client_runtime::{
    house_move_out as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::house_move_out::{Intent, Panel};
use oteryn_session::{
    CommandStatus,
    property_services::house_transfer as house_scope,
    refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        split_command_refusal_detail,
    },
};

pub(in crate::play) fn initialize(session: &impl Stepper) -> Panel {
    let current_house = session
        .feature_snapshot(house_scope::STATE_DOMAIN_HOUSE_SCOPE)
        .and_then(|body| house_scope::decode_house_transfer_ack(&body).ok())
        .and_then(|scope| scope.house);
    Panel {
        selected: session.feature_selected(wire::CAPABILITY_HOUSE_MOVE_OUT_V1),
        prefer_named: current_house.is_some()
            || (session.feature_selected(CAPABILITY_REFUSAL_DETAIL_V1)
                && session.feature_selected(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)),
        fields: [current_house.unwrap_or_default(), String::new()],
        ..Default::default()
    }
}

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    let action = match intent {
        Intent::Query => 0,
        Intent::Notice => 1,
        Intent::Cancel => 2,
    };
    let request = wire::HouseMoveOutRequest {
        house: panel.fields[0].trim().into(),
        action,
        due_at_unix_ms: if action == 1 {
            panel.fields[1]
                .trim()
                .parse()
                .map_err(|_| tr!("Enter a positive Unix time in milliseconds"))?
        } else {
            0
        },
    };
    let payload = wire::encode_house_move_out_request(&request)
        .map_err(|_| tr!("Enter a valid house key and notice time"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_HOUSE_MOVE_OUT_V1,
        kind: if action == 0 {
            wire::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
        } else {
            wire::COMMAND_TYPE_HOUSE_MOVE_OUT
        },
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
    if matches!(
        result.status,
        CommandStatus::Rejected | CommandStatus::DuplicateReplay
    ) && let Ok(([], Some(reason))) = split_command_refusal_detail(&result.payload)
    {
        if matches!(
            reason,
            RefusalDetail::NotHouseOwner | RefusalDetail::AuthorityChanged
        ) {
            panel.summary.clear();
        }
        panel.feedback = oteryn_client_ui::localization::tr(reason.reference_message()).into();
        return;
    }
    if !accepted(result) {
        panel.feedback = tr!("The server refused the request").into();
        return;
    }
    let Ok(reply) = wire::decode_house_move_out_reply(&result.payload) else {
        panel.feedback = tr!("Invalid move-out reply").into();
        return;
    };
    let state = match reply.state {
        0 => tr!("No notice"),
        1 => tr!("Notice"),
        2 => tr!("Frozen"),
        3 => tr!("Drained (owner retained)"),
        _ => tr!("Cancelled"),
    };
    panel.summary = if reply.state == 0 {
        state.into()
    } else {
        lfmt!(
            "{}: due {}; delivered {}/{}",
            state,
            oteryn_client_ui::house::format_ownership_date(reply.due_at_unix_ms),
            reply.delivered,
            reply.census_count
        )
    };
    panel.feedback = tr!("Move-out status updated").into();
}
