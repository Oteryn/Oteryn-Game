use oteryn_client_runtime::{player_report as wire, raw_feature::FeatureCommand};
use oteryn_client_ui::player_report::{Intent, Panel};

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    let number = |index: usize| {
        panel.fields[index]
            .trim()
            .parse::<u8>()
            .map_err(|_| tr!("Enter a valid category, reason or report type"))
    };
    let mut request = wire::PlayerReportRequest {
        kind: wire::KIND_BUG,
        category: 0,
        reason: 0,
        action: 0,
        target: String::new(),
        comment: panel.fields[4].clone(),
        map_x: 0,
        map_y: 0,
        map_floor: 0,
    };
    match intent {
        Intent::ContinueConversation | Intent::CloseConversation => {
            return conversation(panel, intent);
        }
        Intent::Bug => {
            request.category = number(0)?;
            if request.category == wire::BUG_CATEGORY_MAP {
                let coordinates: Vec<_> = panel.fields[3].split(',').map(str::trim).collect();
                let [x, y, floor] = coordinates.as_slice() else {
                    return Err(tr!("Enter map position as x,y,floor").into());
                };
                request.map_x = x.parse().map_err(|_| tr!("Invalid map x coordinate"))?;
                request.map_y = y.parse().map_err(|_| tr!("Invalid map y coordinate"))?;
                request.map_floor = floor.parse().map_err(|_| tr!("Invalid map floor"))?;
                if request.map_floor > 15 {
                    return Err(tr!("Map floor must be 0-15").into());
                }
            }
        }
        Intent::Violation => {
            request.kind = wire::KIND_RULE_VIOLATION;
            request.reason = number(0)?;
            request.action = number(1)?;
            request.target = panel.fields[2].trim().to_owned();
        }
    }
    if intent == Intent::Violation && panel.named_selected {
        wire::validate_named_rule_violation(&request).map_err(|_| tr!("Invalid report fields"))?;
        let payload = wire::encode_named_rule_violation(
            &request,
            panel.suggestion.unwrap_or(wire::SanctionSuggestion::None),
        )
        .map_err(|_| tr!("Invalid report fields"))?;
        return Ok(FeatureCommand {
            capability: wire::CAPABILITY_RULE_VIOLATION_V1,
            kind: wire::COMMAND_TYPE_NAMED_RULE_VIOLATION,
            payload,
        });
    }
    wire::validate_player_report(&request).map_err(|_| tr!("Invalid report fields"))?;
    let payload = wire::encode_player_report_request(&request)
        .map_err(|_| tr!("Comment must fit 1,024 characters; target must fit 29 characters"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_PLAYER_REPORT_V1,
        kind: wire::COMMAND_TYPE_PLAYER_REPORT,
        payload,
    })
}

fn conversation(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    if !panel.named_selected {
        return Err(tr!("Unavailable in this session").into());
    }
    let mut payload = vec![2];
    if intent == Intent::ContinueConversation {
        if panel.conversation_message.len() > wire::MAX_COMMENT_BYTES {
            return Err(tr!("Invalid report fields").into());
        }
        payload[0] = 1;
        payload.extend_from_slice(panel.conversation_message.as_bytes());
    }
    wire::validate_report_conversation(&payload).map_err(|_| tr!("Invalid report fields"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_RULE_VIOLATION_V1,
        kind: wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION,
        payload,
    })
}
