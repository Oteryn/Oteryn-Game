//! Optional recipe projection consumed by the existing shrine panel.
use crate::imbue::{ImbuePanel, imbuement};
use oteryn_client_runtime::{
    imbuement_details as wire,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
pub fn request(panel: &mut ImbuePanel) -> Option<FeatureCommand> {
    if !panel.selected
        || !panel.details_selected
        || panel.pending
        || panel.details_pending.is_some()
        || panel.details_attempted
        || panel.window.is_none()
    {
        return None;
    }
    let item = panel.item?;
    panel.details_attempted = true;
    panel.details_pending = Some(item);
    panel.details_feedback = None;
    let (capability, kind) = if panel.affordability_selected {
        (
            wire::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
            wire::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY,
        )
    } else {
        (
            wire::CAPABILITY_IMBUEMENT_DETAILS_V1,
            wire::COMMAND_TYPE_IMBUEMENT_DETAILS,
        )
    };
    Some(FeatureCommand {
        capability,
        kind,
        payload: wire::encode_query(item),
    })
}
pub fn apply(panel: &mut ImbuePanel, command: &FeatureCommand, result: &GatedCommandResult) {
    let affordability = match (command.capability, command.kind) {
        (wire::CAPABILITY_IMBUEMENT_DETAILS_V1, wire::COMMAND_TYPE_IMBUEMENT_DETAILS) => false,
        (
            wire::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
            wire::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY,
        ) => true,
        (wire::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1, wire::COMMAND_TYPE_IMBUEMENT_PROTECTION) => {
            apply_protection(panel, command, result);
            return;
        }
        _ => return,
    };
    let Ok(item) = wire::decode_query(&command.payload) else {
        return;
    };
    if panel.details_pending != Some(item) || panel.item != Some(item) {
        return;
    }
    panel.details_pending = None;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.details_feedback = Some(tr!("The server refused material details; refresh to retry"));
        return;
    }
    let projection = if affordability {
        wire::AffordabilityReply::decode(&result.payload)
            .map(|reply| (reply.details, reply.affordable))
    } else {
        wire::decode_reply(&result.payload).map(|reply| (reply, Vec::new()))
    };
    let Ok((reply, affordable)) = projection else {
        panel.details_feedback = Some(tr!("Invalid material details; refresh the shrine"));
        return;
    };
    let Some(window) = &panel.window else {
        return;
    };
    if reply.item != item
        || reply.quotes.len() != window.offers.len()
        || window.offers.iter().any(|offer| {
            !reply.quotes.iter().any(|quote| {
                quote.family == offer.family
                    && quote.tier == offer.tier
                    && quote.gold == offer.gold
                    && quote.requires_premium == offer.requires_premium
            })
        })
    {
        panel.details_feedback = Some(tr!(
            "Material details no longer match this item; refresh it"
        ));
        return;
    }
    panel.details = Some(reply);
    panel.details_affordable = affordable;
    panel.details_feedback = None;
}

pub fn gold_affordable(panel: &ImbuePanel, offer_index: usize) -> Option<bool> {
    let offer = panel.window.as_ref()?.offers.get(offer_index)?;
    let details = panel
        .details
        .as_ref()
        .filter(|details| Some(details.item) == panel.item)?;
    let quote = details.quotes.iter().position(|quote| {
        quote.family == offer.family && quote.tier == offer.tier && quote.recipe_available
    })?;
    panel.details_affordable.get(quote).copied()
}

/// Protection uses the Apply request shape, but it has its own refusal-only command.
pub fn request_protection(panel: &mut ImbuePanel) -> Option<FeatureCommand> {
    if !panel.can_request_protection() {
        return None;
    }
    let item = panel.item?;
    let payload = imbuement::encode_imbuement_request(&imbuement::ImbuementRequest {
        item,
        action: imbuement::ImbuementAction::Apply {
            slot: panel.slot,
            imbuement: u8::try_from(panel.offer).ok()?,
        },
    })
    .ok()?;
    panel.pending = true;
    panel.protection_pending = Some(item);
    panel.feedback = None;
    Some(FeatureCommand {
        capability: wire::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
        kind: wire::COMMAND_TYPE_IMBUEMENT_PROTECTION,
        payload,
    })
}

fn apply_protection(panel: &mut ImbuePanel, command: &FeatureCommand, result: &GatedCommandResult) {
    let Ok(request) = imbuement::decode_imbuement_request(&command.payload) else {
        return;
    };
    if panel.protection_pending != Some(request.item) {
        return;
    }
    panel.protection_pending = None;
    panel.pending = false;
    if panel.item == Some(request.item) {
        panel.feedback = Some(
            if matches!(
                result.status,
                CommandStatus::Rejected | CommandStatus::DuplicateReplay
            ) && result.payload == wire::IMBUEMENT_PROTECTION_REFUSAL.as_bytes()
            {
                wire::IMBUEMENT_PROTECTION_REFUSAL
            } else {
                tr!("The server refused the imbuement request")
            },
        );
    }
}
