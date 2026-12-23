//! Typed personal boss reward commands sent through the admitted session.
pub use oteryn_session::{CommandStatus, boss_rewards};
use oteryn_session::{Session, SessionError, SessionStream, inspection};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BossRewardsCommand {
    Browse(boss_rewards::BrowseRequest),
    Take(boss_rewards::TakeRequest),
    CollectAll(boss_rewards::CollectAllRequest),
    /// Collect across all groups, then refresh this group if rewards remain.
    CollectAllAndRefresh([u8; 16]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BossRewardsReply {
    Browse(boss_rewards::BrowseReply),
    Collect(boss_rewards::CollectReply),
    CollectWithPage {
        collection: boss_rewards::CollectReply,
        page: boss_rewards::BrowseReply,
    },
}

impl BossRewardsReply {
    #[must_use]
    pub fn collection(&self) -> Option<&boss_rewards::CollectReply> {
        match self {
            Self::Collect(value)
            | Self::CollectWithPage {
                collection: value, ..
            } => Some(value),
            Self::Browse(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BossRewardsResponse {
    pub status: CommandStatus,
    pub reply: Option<BossRewardsReply>,
    pub item_names: BTreeMap<u32, String>,
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &BossRewardsCommand,
) -> Result<BossRewardsResponse, SessionError> {
    let (kind, payload, refresh_death) = match command {
        BossRewardsCommand::Browse(value) => (
            boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
            boss_rewards::encode_browse_request(value),
            None,
        ),
        BossRewardsCommand::Take(value) => (
            boss_rewards::COMMAND_TYPE_BOSS_REWARD_TAKE,
            boss_rewards::encode_take_request(value),
            None,
        ),
        BossRewardsCommand::CollectAll(value) => (
            boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
            boss_rewards::encode_collect_all_request(value),
            value.death,
        ),
        BossRewardsCommand::CollectAllAndRefresh(death) => (
            boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
            boss_rewards::encode_collect_all_request(&boss_rewards::CollectAllRequest {
                death: None,
            }),
            Some(*death),
        ),
    };
    let payload = payload.map_err(|_| SessionError::SessionUnusable)?;
    let result = session
        .gated_command(boss_rewards::CAPABILITY_BOSS_REWARDS_V1, kind, &payload)
        .await?;
    let reply = if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        None
    } else if kind == boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE {
        let page = boss_rewards::decode_browse_reply(&result.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        Some(BossRewardsReply::Browse(page))
    } else {
        let collection = boss_rewards::decode_collect_reply(&result.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        let reply = if collection.status == boss_rewards::BossRewardStatus::Ok
            && collection.moved > 0
            && collection.remaining > 0
            && let Some(death) = refresh_death
            && let Some(page) = refresh_page(session, death).await?
        {
            BossRewardsReply::CollectWithPage { collection, page }
        } else {
            BossRewardsReply::Collect(collection)
        };
        Some(reply)
    };
    let page =
        match &reply {
            Some(
                BossRewardsReply::Browse(page) | BossRewardsReply::CollectWithPage { page, .. },
            ) if page.status == boss_rewards::BossRewardStatus::Ok => Some(page),
            _ => None,
        };
    let item_names = if let Some(page) = page
        && session.is_selected(inspection::CAPABILITY_INSPECTION_V1)
    {
        resolve_item_names(session, page).await?
    } else {
        BTreeMap::new()
    };
    Ok(BossRewardsResponse {
        status: result.status,
        reply,
        item_names,
    })
}

async fn refresh_page<S: SessionStream>(
    session: &mut Session<S>,
    death: [u8; 16],
) -> Result<Option<boss_rewards::BrowseReply>, SessionError> {
    // Preserve the receipt when browsing is refused or stopped by a logout, and propagate
    // session failures.
    let Ok(payload) = boss_rewards::encode_browse_request(&boss_rewards::BrowseRequest {
        death,
        after_ordinal: 0,
    }) else {
        return Ok(None);
    };
    let result = match session
        .gated_command(
            boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
            &payload,
        )
        .await
    {
        Ok(result) => result,
        Err(SessionError::LogoutInterrupted { .. }) => return Ok(None),
        Err(error) => return Err(error),
    };
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return Ok(None);
    }
    let Ok(page) = boss_rewards::decode_browse_reply(&result.payload) else {
        return Ok(None);
    };
    Ok((page.death == death && page.status == boss_rewards::BossRewardStatus::Ok).then_some(page))
}

async fn resolve_item_names<S: SessionStream>(
    session: &mut Session<S>,
    page: &boss_rewards::BrowseReply,
) -> Result<BTreeMap<u32, String>, SessionError> {
    let references: BTreeSet<_> = page
        .rows
        .iter()
        .map(|row| row.definition_reference)
        .collect();
    let mut names = BTreeMap::new();
    for reference in references {
        let request = inspection::encode_request(inspection::Request::Catalogue(reference))
            .map_err(|_| SessionError::SessionUnusable)?;
        let result = match session
            .gated_command(
                inspection::CAPABILITY_INSPECTION_V1,
                inspection::COMMAND_TYPE_INSPECTION,
                &request,
            )
            .await
        {
            Ok(result) => result,
            // Publish the confirmed result with any names already resolved. The
            // next play-loop exchange will observe the unusable session.
            Err(_) if !session.is_usable() => break,
            Err(SessionError::LogoutInterrupted { .. }) => break,
            Err(error) => return Err(error),
        };
        if matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && let Ok(reply) = inspection::decode_reply(&result.payload)
            && reply.status == 1
            && let Some(item) = reply
                .items
                .into_iter()
                .find(|item| item.definition_ref == reference && !item.name.trim().is_empty())
        {
            names.insert(reference, item.name);
        }
    }
    Ok(names)
}
