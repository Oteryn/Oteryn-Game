use super::{CommandStatus, PickConfirmation, PreyPanel, PreyResponse, prey};
use oteryn_client_runtime::cui3::refusal_detail::{
    REFUSAL_DETAIL_FIELD, split_command_refusal_detail,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    SetTier { slot: u8, tier: u8 },
    ListReroll { slot: u8 },
    Select { slot: u8 },
    SelectAny { slot: u8, creature: String },
    BonusReroll { slot: u8 },
    SetOption { slot: u8, option: u8 },
    OfferedToday { slot: u8, after: String },
    ConfirmPickAgain(PickConfirmation),
}

pub fn request(panel: &mut PreyPanel, intent: Intent) -> Option<prey::Request> {
    if !panel.selected || panel.pending.is_some() {
        return None;
    }
    let request = match intent {
        Intent::Refresh => prey::Request::Query,
        Intent::SetTier { slot, tier } => {
            if !panel.unlocked(slot)
                || !(1..=5).contains(&tier)
                || panel
                    .slot(slot)
                    .is_none_or(|state| tier > state.allowed_tier)
            {
                return None;
            }
            prey::Request::SetTier { slot, tier }
        }
        Intent::ListReroll { slot } if panel.unlocked(slot) => prey::Request::ListReroll { slot },
        Intent::Select { slot } if panel.unlocked(slot) => {
            let index = panel.candidate[usize::from(slot - 1)]?;
            if panel.slot(slot)?.state != 1
                || usize::from(index) > panel.slot(slot)?.creatures.len()
            {
                return None;
            }
            prey::Request::Select { slot, index }
        }
        Intent::SelectAny { slot, creature } if panel.unlocked(slot) => {
            prey::Request::SelectAny { slot, creature }
        }
        Intent::BonusReroll { slot } if panel.unlocked(slot) => prey::Request::BonusReroll { slot },
        Intent::SetOption { slot, option } if panel.unlocked(slot) => {
            prey::Request::SetOption { slot, option }
        }
        Intent::OfferedToday { slot, after } if panel.unlocked(slot) => {
            prey::Request::OfferedToday { slot, after }
        }
        Intent::ConfirmPickAgain(confirmation) => {
            if panel.confirmation.as_ref() != Some(&confirmation)
                || !panel.unlocked(confirmation.slot)
                || !panel.offered_today.iter().any(|row| {
                    row.creature == confirmation.creature
                        && row.price_gold == confirmation.price_gold
                        && (row.occupied_slot == 0 || row.occupied_slot == confirmation.slot)
                })
            {
                return None;
            }
            prey::Request::PickAgain {
                slot: confirmation.slot,
                creature: confirmation.creature,
                expected_price_gold: confirmation.price_gold,
            }
        }
        _ => return None,
    };
    prey::encode_request(&request).ok()?;
    panel.confirmation = None;
    panel.feedback = None;
    panel.pending = Some(request.clone());
    panel.quiet = false;
    Some(request)
}

/// Reads the slots again for an open window: what the last answer said stays readable.
pub fn quiet_request(panel: &mut PreyPanel) -> Option<prey::Request> {
    let said = panel.feedback;
    let asked = request(panel, Intent::Refresh)?;
    panel.feedback = said;
    panel.quiet = true;
    Some(asked)
}

fn status_text(status: u8) -> Option<&'static str> {
    match status {
        0 => None,
        prey::STATUS_CONTENT_UNAVAILABLE => {
            Some(tr!("This creature’s loot is unavailable for Prey."))
        }
        prey::STATUS_NO_CANDIDATES => Some(tr!(
            "No complete list of unoffered creatures is available today. No gold was charged."
        )),
        prey::STATUS_INVALID_TIER => {
            Some(tr!("This difficulty is unavailable at your current level."))
        }
        prey::STATUS_NOT_OFFERED => Some(tr!("This creature has not been offered to you today.")),
        prey::STATUS_OCCUPIED => Some(tr!("This creature is already in another Prey slot.")),
        prey::STATUS_ALREADY_OWNED => Some(tr!("Prey List Expansion is already owned.")),
        _ => Some(tr!("The server refused this Prey action.")),
    }
}

pub fn apply_result(panel: &mut PreyPanel, response: &PreyResponse) -> bool {
    if panel.pending.as_ref() != Some(&response.request) {
        return false;
    }
    panel.pending = None;
    panel.confirmation = None;
    let said = std::mem::take(&mut panel.quiet).then_some(panel.feedback);
    let detailed_refusal = (!response.payload.is_empty()
        && response.status == CommandStatus::Rejected)
        || (response.status == CommandStatus::DuplicateReplay
            && response.payload.first() == Some(&((REFUSAL_DETAIL_FIELD as u8) << 3)));
    let accepted = !detailed_refusal
        && matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        );
    let operation = accepted
        .then(|| prey::decode_reply(&response.payload).ok())
        .flatten();
    panel.feedback = if detailed_refusal {
        Some(match split_command_refusal_detail(&response.payload) {
            Ok(([], Some(reason))) => crate::localization::tr(reason.reference_message()),
            _ => tr!("The server returned an invalid Prey reply."),
        })
    } else if accepted {
        operation.as_ref().map_or(
            Some(tr!("The server returned an invalid Prey reply.")),
            |reply| status_text(reply.status),
        )
    } else if response.status == CommandStatus::DuplicateOutcomeExpired {
        Some(tr!(
            "The server no longer has the result of this Prey action. Refresh to check its outcome."
        ))
    } else {
        Some(tr!(
            "The server refused this action; refresh the list before trying again."
        ))
    };
    if let Some(said) = said {
        panel.feedback = said;
    }
    let current = match &response.current {
        Some(bytes) => prey::decode_reply(bytes).ok(),
        None if matches!(
            response.request,
            prey::Request::Query | prey::Request::OfferedToday { .. }
        ) =>
        {
            operation.clone()
        }
        None => None,
    };
    if let (prey::Request::OfferedToday { slot, .. }, Some(reply)) = (&response.request, &operation)
        && reply.status == 0
    {
        panel.offered_slot = Some(*slot);
        panel.offered_today.clone_from(&reply.offered_today);
        panel.offered_next.clone_from(&reply.offered_next);
    } else {
        // Slot refreshes carry no reset epoch that could validate the previous offer page.
        panel.offered_slot = None;
        panel.offered_today.clear();
        panel.offered_next.clear();
    }
    if let Some(current) = current {
        for slot in &current.slots {
            let index = usize::from(slot.slot - 1);
            if panel
                .confirmed
                .as_ref()
                .and_then(|reply| reply.slots.iter().find(|old| old.slot == slot.slot))
                .is_none_or(|old| old.creatures != slot.creatures)
            {
                panel.candidate[index] = None;
            }
        }
        let applied = current.status == 0;
        panel.confirmed = Some(current);
        applied
    } else {
        if (accepted || response.status == CommandStatus::DuplicateOutcomeExpired)
            && !matches!(
                response.request,
                prey::Request::Query | prey::Request::OfferedToday { .. }
            )
        {
            // The mutation may have committed, but its receipt can describe an old replay.
            // Require a current query before enabling another action against that state.
            panel.confirmed = None;
            panel.candidate = [None; 3];
            panel.feedback.get_or_insert(tr!(
                "Current Prey state is unavailable. Refresh before sending another action."
            ));
        }
        false
    }
}
