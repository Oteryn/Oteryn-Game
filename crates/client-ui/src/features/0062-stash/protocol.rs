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
    prepare_request_with_visible(panel, intent, None)
}

/// Only a whole single stack may come from an open field or container view.
/// The server verifies its current ground placement, reach and ownership.
pub fn prepare_request_with_visible(
    panel: &mut StashPanel,
    intent: Intent,
    visible: Option<oteryn_client_runtime::depot::ItemEntry>,
) -> Option<StashCommand> {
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
        let Some(item) = panel
            .carried
            .iter()
            .find(|item| item.handle == handle)
            .or_else(|| {
                visible.as_ref().filter(|item| {
                    matches!(action, stash::StashAction::Stow(_)) && item.handle == handle
                })
            })
        else {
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
            include_marketability: panel.actions_selected,
            stock_order: panel.sort == Sort::Stock,
            stock_ascending: panel.sort == Sort::Stock && panel.reverse,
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
    let message = response.reply.message();
    panel.feedback = (!message.is_empty()).then_some(message);
}

/// Refuse a stow of a carried item whose appearance is known not to stack; the server
/// stores only stackable items in the Supply Stash.
pub fn refuse_unstackable(panel: &mut StashPanel, stackable: Option<bool>) -> bool {
    if stackable != Some(false) {
        return false;
    }
    panel.feedback = Some("Only stackable items can be stowed in the Supply Stash.".into());
    true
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
