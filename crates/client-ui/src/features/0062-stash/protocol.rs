use super::*;
use oteryn_client_runtime::stash::ItemHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Filter,
    Previous,
    Next,
    Stow(ItemHandle),
    StowQuantity { handle: ItemHandle, amount: u32 },
    StowMatching(ItemHandle),
    StowContents(ItemHandle),
    Withdraw { row: usize, amount: u32 },
}

pub fn request(panel: &mut StashPanel, intent: Intent) -> Option<StashCommand> {
    let command = prepare_request(panel, intent)?;
    panel.pending = true;
    panel.feedback = None;
    Some(command)
}

pub fn prepare_request(panel: &mut StashPanel, intent: Intent) -> Option<StashCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let (page, action) = match intent {
        Intent::Filter => (0, stash::StashAction::Browse),
        Intent::Refresh => (panel.page, stash::StashAction::Browse),
        Intent::Previous if panel.page > 0 => (panel.page - 1, stash::StashAction::Browse),
        Intent::Next if panel.has_more => (panel.page + 1, stash::StashAction::Browse),
        Intent::Stow(handle) => (panel.page, stash::StashAction::Stow(handle)),
        Intent::StowQuantity { handle, amount } => (
            panel.page,
            stash::StashAction::StowQuantity { handle, amount },
        ),
        Intent::StowMatching(handle) => (panel.page, stash::StashAction::StowMatching(handle)),
        Intent::StowContents(handle) => (panel.page, stash::StashAction::StowContents(handle)),
        Intent::Withdraw { row, amount } => {
            let row = panel.rows.get(row)?.handle;
            (panel.page, stash::StashAction::Withdraw { row, amount })
        }
        _ => return None,
    };
    if action.needs_stash_actions() && !panel.actions_selected {
        return None;
    }
    if let Some(handle) = action.stow_handle() {
        let Some(item) = panel.carried.iter().find(|item| item.handle == handle) else {
            panel.feedback = Some(tr!("The item changed; select a carried item again").into());
            return None;
        };
        if let stash::StashAction::StowQuantity { amount, .. } = action
            && !(1..=item.count.get().min(100)).contains(&amount)
        {
            return None;
        }
    }
    let Some(command) = StashCommand::filtered(
        stash::StashIntent { page, action },
        Some(stash::StashFilter {
            search: panel.query.trim().into(),
            category: panel.category.trim().into(),
            trader: panel.trader.trim().into(),
            stock_order: panel.sort == Sort::Stock,
        }),
    ) else {
        panel.feedback = Some(
            "Each filter must contain at most 128 UTF-8 bytes and no control characters".into(),
        );
        return None;
    };
    Some(command)
}

pub fn apply_result(panel: &mut StashPanel, response: &StashResponse) {
    panel.pending = false;
    if response.status == oteryn_client_runtime::stash::CommandStatus::Rejected {
        panel.feedback = Some("Stash request refused. Try again.".into());
        return;
    }
    panel.server_filtered = true;
    panel.page = response.reply.page;
    panel.has_more = response.reply.has_more;
    panel.rows.clone_from(&response.reply.rows);
    panel.row = panel.row.filter(|row| *row < panel.rows.len());
    let message = if response.reply.outcome == stash::StashOutcome::AmountLimit {
        crate::localization::tr("The requested amount exceeds the stash limit.").into()
    } else {
        response.reply.message()
    };
    panel.feedback = (!message.is_empty()).then_some(message);
}

/// Resolve a click only while the displayed carried list still matches live items.
pub fn carried_intent(
    panel: &StashPanel,
    displayed: &[oteryn_client_runtime::depot::ItemEntry],
    row: usize,
) -> Option<Intent> {
    if displayed != panel.carried {
        return None;
    }
    panel.carried.get(row).map(|item| Intent::Stow(item.handle))
}

#[cfg(test)]
mod audit_lane02 {
    use super::*;

    #[test]
    fn stash_stow_limit_reports_the_stash_limit() -> Result<(), &'static str> {
        let handle = ItemHandle::MIN;
        let mut panel = StashPanel {
            selected: true,
            carried: vec![oteryn_client_runtime::depot::ItemEntry {
                handle,
                item_definition_ref: std::num::NonZeroU32::MIN,
                appearance_id: 0,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            }],
            ..Default::default()
        };
        let command = request(&mut panel, Intent::Stow(handle)).ok_or("stow command")?;
        assert_eq!(command.intent.action, stash::StashAction::Stow(handle));
        apply_result(
            &mut panel,
            &StashResponse {
                status: oteryn_client_runtime::stash::CommandStatus::Accepted,
                reply: stash::StashReply {
                    outcome: stash::StashOutcome::AmountLimit,
                    stowed_quantity: 0,
                    transaction: None,
                    page: 0,
                    has_more: false,
                    rows: vec![],
                },
            },
        );
        assert_eq!(
            panel.feedback.as_deref(),
            Some("The requested amount exceeds the stash limit.")
        );
        Ok(())
    }
}
