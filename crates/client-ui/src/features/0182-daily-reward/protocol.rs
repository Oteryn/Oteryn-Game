use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Claim,
    RemoteClaim,
}
pub fn request(panel: &mut DailyRewardPanel, intent: Intent) -> Option<DailyRewardCommand> {
    if !panel.selected {
        panel.feedback = Some(tr!("Daily rewards are unavailable in this session"));
        return None;
    }
    if panel.pending {
        panel.feedback = Some(tr!("Waiting for the server"));
        return None;
    }
    if (intent == Intent::Claim && panel.wall.is_none_or(|wall| !wall.claim_enabled))
        || (intent == Intent::RemoteClaim && !panel.remote_claim_available())
    {
        panel.feedback = Some(tr!("The daily reward cannot be claimed now"));
        return None;
    }
    if matches!(intent, Intent::Refresh | Intent::RemoteClaim)
        && let Some(access) = &mut panel.access
    {
        access.remote_eligible = false;
    }
    panel.pending = true;
    panel.feedback = None;
    Some(match intent {
        Intent::Refresh => DailyRewardCommand::Query,
        Intent::Claim => DailyRewardCommand::Claim,
        Intent::RemoteClaim => DailyRewardCommand::RemoteClaim,
    })
}
pub fn apply_result(panel: &mut DailyRewardPanel, response: &DailyRewardResponse) -> bool {
    panel.pending = false;
    if let Some(detail) = response.reply.and_then(DailyRewardReply::claim_refusal) {
        use oteryn_client_runtime::cui3::refusal_detail::RefusalDetail;
        panel.feedback = Some(match detail {
            RefusalDetail::PendingAction => tr!("Waiting for the server"),
            RefusalDetail::NoPlayerControl => tr!("The daily reward cannot be claimed now"),
            RefusalDetail::ContentUnavailable => tr!("Daily reward content is unavailable"),
            RefusalDetail::AuthorityChanged => tr!("Daily rewards are unavailable in this session"),
            _ => tr!("Daily reward claim was refused"),
        });
        return false;
    }
    if !matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && !matches!(
        response.reply,
        Some(DailyRewardReply::Result(_) | DailyRewardReply::RemoteResult(_))
    ) {
        panel.feedback = Some(tr!("The server refused the daily reward action"));
        return false;
    }
    match response.reply {
        Some(DailyRewardReply::Wall(wall) | DailyRewardReply::RemoteWall(wall, _)) => {
            panel.wall = Some(wall);
            panel.access = match response.reply {
                Some(DailyRewardReply::RemoteWall(_, access)) => Some(access),
                _ => None,
            };
            panel.feedback = None;
            true
        }
        Some(DailyRewardReply::Result(result) | DailyRewardReply::RemoteResult(result)) => {
            let remote = matches!(response.reply, Some(DailyRewardReply::RemoteResult(_)));
            if remote && result.disposition == 1 && panel.wall.is_some_and(|wall| !wall.claimed) {
                panel.access = None;
            }
            if matches!(result.disposition, 1 | 2)
                && let Some(wall) = &mut panel.wall
            {
                let receipt = Some((wall.lane_day, wall.streak));
                if !panel.claim_receipts.contains(&receipt) {
                    panel.claim_receipts.copy_within(0..7, 1);
                    panel.claim_receipts[0] = receipt;
                }
                wall.claimed = true;
                wall.claim_enabled = false;
            }
            panel.feedback = Some(match result.disposition {
                1 => tr!("Daily reward claimed"),
                2 => tr!("Daily reward already claimed"),
                3 => tr!("Daily reward request was invalid"),
                4 if remote => tr!("The daily reward cannot be claimed now"),
                4 => tr!("Open the daily reward shrine within reach, then refresh"),
                5 => tr!("Daily reward content is unavailable"),
                6 => tr!("Daily reward content changed; refresh before claiming"),
                _ => tr!("Daily reward claim was refused"),
            });
            result.disposition == 1
        }
        None => {
            panel.feedback = Some(tr!("The server returned no daily reward state"));
            false
        }
    }
}

pub fn request_details(
    panel: &mut DailyRewardPanel,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    super::details::request_details(panel)
}

pub fn request_returner(
    panel: &mut DailyRewardPanel,
    claim: bool,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    super::returner_wire::request_returner(panel, claim)
}
