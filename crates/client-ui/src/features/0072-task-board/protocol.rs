use super::{DailyBountyClaim, TaskBoardPanel, TaskBoardStatus, task_board};
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};

/// Crystal protocolgame.cpp:3437-3588, mapped by task_board_v1.md to Oteryn actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FullIntent {
    Refresh,
    Creatures(u16, String),
    Elite(bool),
    StartWeekly(u8),
    Deliver(u8),
    OpenBounty,
    SelectBounty(u8),
    ClaimBounty,
    ClaimDailyBountyToken,
    ReplaceOldestBountyToken,
    BountyDifficulty(u8),
    Reroll,
    Preferred(u8, String),
    Unwanted(u8, String),
    UnlockList,
    BuyShop(u16),
    /// Damage, life leech, loot, Bestiary (zero-based, task_board_v1.md).
    UpgradeTalisman(u8),
}

pub fn full_request(panel: &mut TaskBoardPanel, intent: FullIntent) -> Option<FeatureCommand> {
    let elite = matches!(intent, FullIntent::Elite(_));
    if elite
        && panel
            .weekly
            .as_ref()
            .is_some_and(|board| board.bounty.state >= 2)
    {
        return None;
    }
    let daily = matches!(intent, FullIntent::ClaimDailyBountyToken);
    let replace = matches!(intent, FullIntent::ReplaceOldestBountyToken);
    if (elite && !panel.weekly_results_selected)
        || (replace && !panel.can_replace_oldest_bounty_token())
        || (daily && panel.daily_bounty_claim() != DailyBountyClaim::Available)
    {
        return None;
    }
    let (action, selection, race) = match intent {
        FullIntent::Elite(enabled) => (19, u16::from(enabled), String::new()),
        FullIntent::Creatures(page, search) => (task_board::full::catalogue::ACTION, page, search),
        FullIntent::Refresh => (4, 0, String::new()),
        FullIntent::StartWeekly(v) => (5, u16::from(v), String::new()),
        FullIntent::Deliver(v) => (6, u16::from(v), String::new()),
        FullIntent::OpenBounty => (7, 0, String::new()),
        FullIntent::SelectBounty(v) => (8, u16::from(v), String::new()),
        FullIntent::ClaimBounty => (9, 0, String::new()),
        FullIntent::ReplaceOldestBountyToken => (
            task_board::full::ACTION_REPLACE_OLDEST_BOUNTY_TOKEN,
            0,
            String::new(),
        ),
        FullIntent::ClaimDailyBountyToken => (
            task_board::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN,
            0,
            String::new(),
        ),
        FullIntent::BountyDifficulty(v) => (10, u16::from(v), String::new()),
        FullIntent::Reroll => (11, 0, String::new()),
        FullIntent::Preferred(v, race) => (13, u16::from(v), race),
        FullIntent::Unwanted(v, race) => (14, u16::from(v), race),
        FullIntent::UnlockList => (15, 0, String::new()),
        FullIntent::BuyShop(v) => (16, v, String::new()),
        FullIntent::UpgradeTalisman(v) => (18, u16::from(v), String::new()),
    };
    let mut result = command(
        panel,
        task_board::full::Request {
            action,
            selection,
            race,
        },
    )?;
    if elite {
        result.capability = task_board::full::CAPABILITY_WEEKLY_RESULTS_V1;
        result.kind = task_board::full::COMMAND_ELITE_BOUNTY;
    } else if daily || replace {
        result.capability = task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1;
        result.kind = task_board::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN;
    }
    Some(result)
}

pub(super) fn command(
    panel: &mut TaskBoardPanel,
    request: task_board::full::Request,
) -> Option<FeatureCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let payload = task_board::full::encode_request(&request).ok()?;
    panel.pending = true;
    panel.quiet = false;
    panel.status = TaskBoardStatus::Idle;
    Some(FeatureCommand {
        capability: task_board::CAPABILITY_TASK_BOARD_V1,
        kind: task_board::COMMAND_TYPE_TASK_BOARD,
        payload,
    })
}

pub fn apply_creature_page(
    panel: &mut TaskBoardPanel,
    request: &task_board::full::Request,
    result: &GatedCommandResult,
) {
    panel.pending = false;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.status = TaskBoardStatus::Refused {
            command_id: Some(result.command_id),
            code: None,
        };
        return;
    }
    if let Ok(page) = task_board::full::catalogue::Page::decode(&result.payload)
        && page.page == request.selection
        && page.search == request.race
    {
        panel.creatures = Some(page);
        panel.status = TaskBoardStatus::Idle;
    } else {
        panel.status = TaskBoardStatus::InvalidReply(result.command_id);
    }
}

/// Reads the board again for an open window: what the last answer said stays readable.
pub fn quiet_request(panel: &mut TaskBoardPanel) -> Option<FeatureCommand> {
    let status = panel.status;
    let command = full_request(panel, FullIntent::Refresh)?;
    panel.status = status;
    panel.quiet = true;
    Some(command)
}

pub fn apply_full_result(panel: &mut TaskBoardPanel, result: &GatedCommandResult) -> bool {
    panel.pending = false;
    let said = std::mem::take(&mut panel.quiet).then_some(panel.status);
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.status = said.unwrap_or(TaskBoardStatus::Refused {
            command_id: Some(result.command_id),
            code: None,
        });
        return false;
    }
    let decoded = task_board::full::decode_reply_with_extensions(
        &result.payload,
        panel.markers_selected,
        panel.daily_bounty_claimed_selected,
    );
    match decoded {
        Ok((reply, markers)) => {
            let confirmed = reply.refusal == 0;
            super::apply_weekly_result(panel, reply, Some(result.command_id));
            if let Some(said) = said.filter(|_| confirmed) {
                panel.status = said;
            }
            panel.markers = markers;
            confirmed
        }
        Err(_) => {
            panel.status = TaskBoardStatus::InvalidReply(result.command_id);
            false
        }
    }
}
