use super::CyclopediaCharacterPanel;
use oteryn_client_runtime::{
    cyclopedia_character::{
        CharacterTab,
        achievements::{
            AchievementPage,
            CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1 as FILTER_CAPABILITY,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER as FILTER_COMMAND, Completion,
            FilteredRequest,
        },
    },
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};

pub(super) fn request(
    p: &mut CyclopediaCharacterPanel,
    completion: Completion,
    page: u8,
) -> Option<FeatureCommand> {
    if !p.selected || p.request_pending() || p.achievement_completion.is_none() {
        return None;
    }
    let character = p.target.or(p.achievement_character)?;
    let target = Some(character).filter(|target| Some(*target) != p.achievement_character);
    mark_pending(p, completion, u32::from(page));
    p.command_kind = FILTER_COMMAND;
    Some(FeatureCommand {
        capability: FILTER_CAPABILITY,
        kind: FILTER_COMMAND,
        payload: FilteredRequest {
            completion,
            page,
            target,
        }
        .encode(),
    })
}

pub(super) fn mark_pending(p: &mut CyclopediaCharacterPanel, completion: Completion, page: u32) {
    p.tab = CharacterTab::Achievements;
    p.pending = true;
    p.achievement_pending = true;
    p.achievements.pending = Some(page);
    p.achievement_requested_completion = Some(completion);
    p.feedback = None;
}

pub(super) fn apply_reply(
    p: &mut CyclopediaCharacterPanel,
    completion: Completion,
    wanted: u32,
    character: Option<[u8; 16]>,
    r: &GatedCommandResult,
) -> bool {
    if p.achievement_requested_completion != Some(completion)
        || p.achievements.pending != Some(wanted)
    {
        return false;
    }
    p.pending = false;
    p.achievement_pending = false;
    p.achievements.pending = None;
    p.achievement_requested_completion = None;
    if character != p.target.or(p.achievement_character) {
        return false;
    }
    if r.status == CommandStatus::Rejected
        || (r.status == CommandStatus::DuplicateReplay && r.payload.is_empty())
    {
        p.feedback = Some(tr!("You cannot view this character's achievements."));
        return false;
    }
    if !matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return false;
    }
    let Ok(page) = AchievementPage::decode(&r.payload) else {
        return false;
    };
    if Some(page.character) != character || page.page.page != wanted {
        return false;
    }
    p.achievement_completion = Some(completion);
    p.achievement_profile = Some((page.character, page.name));
    p.achievements.page = Some(page.page);
    p.achievements.error = None;
    p.feedback = None;
    true
}
