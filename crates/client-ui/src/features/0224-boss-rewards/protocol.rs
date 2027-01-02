use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Browse,
    NextPage,
    Take,
    CollectGroup,
    CollectAll,
}

pub fn request(panel: &mut BossRewardsPanel, intent: Intent) -> Option<BossRewardsCommand> {
    if !panel.selected {
        panel.feedback = Some(tr!("Boss rewards are unavailable in this session"));
        return None;
    }
    if panel.pending {
        panel.feedback = Some(tr!("Waiting for the server"));
        return None;
    }
    let other_death = panel
        .browse
        .as_ref()
        .is_some_and(|page| page.death != panel.death);
    if other_death && matches!(intent, Intent::Take | Intent::CollectGroup) {
        // The rewards on the screen belong to another death than the chosen one.
        panel.feedback = Some(tr!("Browse this death first"));
        return None;
    }
    let command = match intent {
        Intent::Browse => BossRewardsCommand::Browse(boss_rewards::BrowseRequest {
            death: panel.death,
            after_ordinal: panel.after_ordinal,
        }),
        Intent::NextPage => BossRewardsCommand::Browse(boss_rewards::BrowseRequest {
            death: panel.death,
            after_ordinal: panel.next_ordinal()?,
        }),
        Intent::Take => BossRewardsCommand::Take(boss_rewards::TakeRequest {
            death: panel.death,
            ordinal: panel.selected_ordinal,
        }),
        Intent::CollectGroup => BossRewardsCommand::CollectAll(boss_rewards::CollectAllRequest {
            death: Some(panel.death),
        }),
        Intent::CollectAll => match &panel.browse {
            Some(page) => BossRewardsCommand::CollectAllAndRefresh(page.death),
            None => BossRewardsCommand::CollectAll(boss_rewards::CollectAllRequest { death: None }),
        },
    };
    let valid = match &command {
        BossRewardsCommand::Browse(v) => boss_rewards::encode_browse_request(v).is_ok(),
        BossRewardsCommand::Take(v) => boss_rewards::encode_take_request(v).is_ok(),
        BossRewardsCommand::CollectAll(v) => boss_rewards::encode_collect_all_request(v).is_ok(),
        BossRewardsCommand::CollectAllAndRefresh(_) => true,
    };
    if !valid {
        panel.feedback = Some(tr!("Enter a valid nonzero death id and reward ordinal"));
        return None;
    }
    if other_death && intent == Intent::Browse {
        // A refused answer must not leave the rewards of the death before.
        panel.browse = None;
        panel.item_names.clear();
    }
    panel.pending = true;
    panel.taking = matches!(intent, Intent::Take).then_some(panel.selected_ordinal);
    panel.collection_receipt = None;
    panel.feedback = None;
    Some(command)
}

pub fn apply_result(panel: &mut BossRewardsPanel, response: &BossRewardsResponse) -> bool {
    panel.pending = false;
    let taken = panel.taking.take();
    panel.feedback = match response.status {
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => None,
        CommandStatus::Rejected => Some(tr!("The server refused the boss reward action")),
        CommandStatus::DuplicateOutcomeExpired => Some(tr!(
            "The boss reward outcome expired. Browse again to check what remains."
        )),
    };
    if panel.feedback.is_some() {
        return false;
    }
    let Some(reply) = &response.reply else {
        panel.feedback = Some(tr!("The server returned no boss reward state"));
        return false;
    };
    let status = match reply {
        BossRewardsReply::Browse(value) => {
            panel.death = value.death;
            panel.browse = Some(value.clone());
            panel.item_names.clone_from(&response.item_names);
            value.status
        }
        BossRewardsReply::Collect(value)
        | BossRewardsReply::CollectWithPage {
            collection: value, ..
        } => {
            if value.status == boss_rewards::BossRewardStatus::Ok {
                panel.collection_receipt = Some(*value);
            }
            if let BossRewardsReply::CollectWithPage { page, .. } = reply {
                panel.death = page.death;
                panel.browse = Some(page.clone());
                panel.item_names.clone_from(&response.item_names);
            } else if let Some(ordinal) = taken.filter(|_| value.moved > 0) {
                // The reply counts only the taken reward; the others of the page remain.
                if let Some(page) = &mut panel.browse
                    && page.death == panel.death
                {
                    page.rows.retain(|row| row.ordinal != ordinal);
                    if page.rows.is_empty() {
                        panel.browse = None;
                        panel.item_names.clear();
                    }
                }
            } else if value.moved > 0 || value.remaining == 0 {
                panel.browse = None;
                panel.item_names.clear();
            }
            value.status
        }
    };
    panel.feedback = match status {
        boss_rewards::BossRewardStatus::Ok => None,
        boss_rewards::BossRewardStatus::Empty => Some(tr!("No live rewards remain")),
        boss_rewards::BossRewardStatus::Expired => Some(tr!("These rewards expired")),
        boss_rewards::BossRewardStatus::NoRoom => Some(tr!("There is no room in your backpack")),
        boss_rewards::BossRewardStatus::OutOfReach => {
            Some(tr!("Move next to a qualified reward chest"))
        }
        boss_rewards::BossRewardStatus::Busy => Some(tr!("The reward owner is busy; try again")),
        boss_rewards::BossRewardStatus::Rejected => {
            Some(tr!("The server rejected this reward identity"))
        }
        boss_rewards::BossRewardStatus::Unavailable => {
            Some(tr!("Boss rewards are temporarily unavailable"))
        }
        boss_rewards::BossRewardStatus::ContentUnavailable => {
            Some(tr!("Reward item content is unavailable"))
        }
    };
    status == boss_rewards::BossRewardStatus::Ok
}
