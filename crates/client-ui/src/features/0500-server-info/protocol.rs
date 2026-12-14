use super::Panel;
use super::{
    CAPABILITY_SERVER_INFO_V1, COMMAND_TYPE_SERVER_INFO_QUERY, Query, QuestTitleRefresh, Reply,
};
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};
pub fn request(panel: &mut Panel, query: Query) -> Option<FeatureCommand> {
    if !panel.selected || panel.pending.contains(&query) {
        return None;
    }
    let payload = query.encode()?;
    panel.pending.push(query);
    Some(FeatureCommand {
        capability: CAPABILITY_SERVER_INFO_V1,
        kind: COMMAND_TYPE_SERVER_INFO_QUERY,
        payload,
    })
}
pub fn apply_result(
    panel: &mut Panel,
    query: &Query,
    result: &GatedCommandResult,
) -> Option<Reply> {
    let index = panel.pending.iter().position(|q| q == query)?;
    panel.pending.remove(index);
    if !panel.selected {
        return None;
    }
    let reply = match result.status {
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
            Reply::decode(&result.payload).filter(|reply| reply.matches(query))
        }
        CommandStatus::Rejected | CommandStatus::DuplicateOutcomeExpired => None,
    };
    match query {
        Query::Quests => {
            panel.quest_feedback = if reply.is_some() {
                panel.quest_title_refresh = QuestTitleRefresh::Complete;
                None
            } else {
                Some(crate::localization::tr(match result.status {
                    CommandStatus::Rejected => "The server refused the quest title request.",
                    CommandStatus::DuplicateOutcomeExpired => "The quest title reply has expired.",
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                        "The server sent an invalid quest title reply."
                    }
                }))
            };
        }
        Query::Spells(ids) => {
            if reply.is_some() {
                for id in ids {
                    panel.spell_feedback.remove(id);
                }
            } else {
                let feedback = crate::localization::tr(match result.status {
                    CommandStatus::Rejected => "The server refused the spell information request.",
                    CommandStatus::DuplicateOutcomeExpired => {
                        "The spell information reply has expired."
                    }
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                        "The server sent an invalid spell information reply."
                    }
                });
                panel
                    .spell_feedback
                    .extend(ids.iter().map(|&id| (id, feedback)));
            }
        }
    }
    reply
}

pub fn observe(
    reply: Reply,
    quest: &mut crate::quest_log::QuestPanel,
    spells: &mut crate::spell_catalog::Panel,
) {
    match reply {
        Reply::Quests(rows) => quest.titles = rows.into_iter().collect(),
        Reply::Spells(rows) => {
            for row in rows {
                spells.info.insert(row.cast_index, row);
            }
        }
    }
}
