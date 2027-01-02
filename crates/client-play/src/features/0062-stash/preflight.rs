use super::Stepper;
use oteryn_client_runtime::stash::{StashCommand, StashResponse, stash};
use oteryn_client_ui::stash::{Sort, StashPanel};
use oteryn_session::{CommandStatus, SessionError};

/// The read of the page that holds the row.
pub(super) fn browse(panel: &StashPanel, row: [u8; 16]) -> Option<StashCommand> {
    let shown = panel.page_of(row);
    let page = if panel.reverse && panel.sort != Sort::Stock {
        panel.last_server_page.unwrap_or(0).saturating_sub(shown)
    } else {
        shown
    };
    StashCommand::filtered(
        stash::StashIntent {
            page,
            action: stash::StashAction::Browse,
        },
        Some(stash::StashFilter {
            search: oteryn_client_ui::stash::search_text(&panel.query),
            category: panel.category.trim().into(),
            trader: panel.trader.trim().into(),
            include_marketability: panel.actions_selected,
            stock_order: panel.sort == Sort::Stock,
            stock_ascending: panel.sort == Sort::Stock && panel.reverse,
        }),
    )
}

pub(super) async fn reopen(
    session: &mut impl Stepper,
    browse: &StashCommand,
    handle: [u8; 16],
) -> Result<(StashResponse, bool, bool), SessionError> {
    let response = session.stash(browse).await?;
    let opened = matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && response.reply.outcome == stash::StashOutcome::Opened
        && response.reply.page == browse.intent.page;
    let valid = opened
        && response
            .reply
            .rows
            .iter()
            .any(|row| row.handle == handle && !row.migration_required);
    Ok((response, opened, valid))
}
