use super::*;
use oteryn_client_runtime::stash::ItemHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Filter,
    /// The next page below the ones read so far.
    Next,
    Stow(ItemHandle),
    StowQuantity {
        handle: ItemHandle,
        amount: u32,
    },
    StowMatching(ItemHandle),
    StowContents(ItemHandle),
    Withdraw {
        row: usize,
        amount: u32,
    },
}

pub fn request(panel: &mut StashPanel, intent: Intent) -> Option<StashCommand> {
    let command = prepare_request(panel, intent)?;
    panel.pending = true;
    panel.feedback = None;
    Some(command)
}

/// The search as the server reads it. An item without a known name shows as `Item 3028`; the
/// server knows only its key, `oteryn:item.tibia.i3028`.
pub fn search_text(query: &str) -> String {
    let query = query.trim();
    query
        .split_once(' ')
        .filter(|(word, _)| word.eq_ignore_ascii_case("item"))
        .map(|(_, number)| number.trim())
        .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or_else(|| query.to_owned(), |number| format!("tibia.i{number}"))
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
        Intent::Refresh => (0, stash::StashAction::Browse),
        Intent::Next if panel.stale => (0, stash::StashAction::Browse),
        Intent::Next if panel.has_more => (panel.page + 1, stash::StashAction::Browse),
        Intent::Stow(handle) => (0, stash::StashAction::Stow(handle)),
        Intent::StowQuantity { handle, amount } => {
            (0, stash::StashAction::StowQuantity { handle, amount })
        }
        Intent::StowMatching(handle) => (0, stash::StashAction::StowMatching(handle)),
        Intent::StowContents(handle) => (0, stash::StashAction::StowContents(handle)),
        Intent::Withdraw { row, amount } => {
            let row = panel.rows.get(row)?.handle;
            (
                panel.page_of(row),
                stash::StashAction::Withdraw { row, amount },
            )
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
            search: search_text(&panel.query),
            category: panel.category.trim().into(),
            trader: panel.trader.trim().into(),
            include_marketability: panel.actions_selected,
            stock_order: panel.sort == Sort::Stock,
            stock_ascending: panel.sort == Sort::Stock && panel.reverse,
        }),
    ) else {
        panel.feedback = Some(
            tr!("Each filter must contain at most 128 UTF-8 bytes and no control characters")
                .into(),
        );
        return None;
    };
    panel.asks = match intent {
        Intent::Next => Asks::More,
        Intent::Withdraw { .. } => Asks::Change,
        _ => Asks::List,
    };
    panel.stale &= panel.asks == Asks::Change;
    Some(command)
}

pub fn apply_result(panel: &mut StashPanel, response: &StashResponse) {
    panel.pending = false;
    if response.status == oteryn_client_runtime::stash::CommandStatus::Rejected {
        panel.end_request();
        panel.feedback = Some(tr!("Stash request refused. Try again.").into());
        return;
    }
    panel.server_filtered = true;
    place_page(panel, &response.reply);
    panel.row = panel.row.filter(|row| *row < panel.rows.len());
    let message = said(&response.reply);
    // The next page comes without the player, so it takes no message away.
    if panel.asks != Asks::More || !message.is_empty() {
        panel.feedback = (!message.is_empty()).then_some(message);
    }
    if panel.asks == Asks::More {
        panel.asks = Asks::List;
    }
}

/// Puts a page of the server into the one list that the window scrolls.
fn place_page(panel: &mut StashPanel, reply: &stash::StashReply) {
    let page = reply.page as usize;
    let listed = matches!(
        reply.outcome,
        stash::StashOutcome::Opened | stash::StashOutcome::Committed
    );
    if panel.asks == Asks::List
        || page > panel.starts.len()
        || (reply.rows.is_empty() && !listed)
        || panel.rows.len() < panel.starts.last().copied().unwrap_or(0)
    {
        panel.starts = vec![0; page + 1];
        panel.rows.clone_from(&reply.rows);
        panel.page = reply.page;
        panel.has_more = reply.has_more;
        return;
    }
    let start = panel.starts.get(page).copied().unwrap_or(panel.rows.len());
    let end = panel.starts.get(page + 1).copied();
    let old = &panel.rows[start..end.unwrap_or(panel.rows.len())];
    let same = old.len() == reply.rows.len()
        && old
            .iter()
            .zip(&reply.rows)
            .all(|(old, new)| old.definition_key == new.definition_key);
    if panel.asks == Asks::Change && same && reply.has_more && end.is_some() {
        panel.rows[start..start + reply.rows.len()].clone_from_slice(&reply.rows);
        return;
    }
    // A row that left or moved shifts the later pages: they are read again when needed. From the
    // end, or by quantity, it shifts the earlier ones.
    panel.stale |= panel.asks == Asks::Change
        && !same
        && page > 0
        && (panel.reverse || panel.sort == Sort::Stock);
    panel.rows.truncate(start);
    panel.rows.extend_from_slice(&reply.rows);
    panel.starts.truncate(page);
    panel.starts.push(start);
    panel.page = reply.page;
    panel.has_more = reply.has_more;
}

/// The answer of the server in the player's language.
fn said(reply: &stash::StashReply) -> String {
    use stash::StashOutcome as Outcome;
    match reply.outcome {
        Outcome::Committed if reply.stowed_quantity > 0 => stowed(reply.stowed_quantity),
        Outcome::Opened | Outcome::Committed => String::new(),
        Outcome::NoLocker | Outcome::Rejected => tr!("You can't use stash right now.").into(),
        Outcome::Unsupported => tr!("This item cannot be stowed here.").into(),
        Outcome::NoRoom => tr!("There is not enough room.").into(),
        Outcome::NoBackpack => tr!("You need a backpack to retrieve items.").into(),
        Outcome::Overweight => tr!("This object is too heavy for you to carry.").into(),
        Outcome::PremiumRequired => tr!("You need a premium account to stow items.").into(),
        Outcome::AmountLimit => {
            tr!("You can only withdraw up to 20 stacks at a time from the stash.").into()
        }
        Outcome::Insufficient => tr!("You do not have enough items in your stash.").into(),
        Outcome::Stale => tr!("Your stash has changed. Please open it again.").into(),
    }
}

pub fn stowed(quantity: u32) -> String {
    if quantity == 1 {
        tr!("Stowed 1 object.").into()
    } else {
        lfmt!("Stowed {} objects.", quantity)
    }
}

/// Refuse a stow of a carried item whose appearance is known not to stack; the server
/// stores only stackable items in the Supply Stash.
pub fn refuse_unstackable(panel: &mut StashPanel, stackable: Option<bool>) -> bool {
    if stackable != Some(false) {
        return false;
    }
    panel.feedback = Some(tr!("Only stackable items can be stowed in the Supply Stash.").into());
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
