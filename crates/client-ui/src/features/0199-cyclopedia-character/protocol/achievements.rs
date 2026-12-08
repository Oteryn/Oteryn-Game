use super::{CyclopediaCharacterPanel, achievement_filter};
use crate::account_achievements::{self as browser, Intent};
use oteryn_client_runtime::{
    cyclopedia_character::achievements::{
        AchievementPage, AchievementRequest,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER as FILTER_COMMAND,
    },
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
fn command(p: &mut CyclopediaCharacterPanel, page: u32) -> Option<FeatureCommand> {
    let Ok(page) = u8::try_from(page) else {
        p.achievements.pending = None;
        p.achievements.catalog.collecting = false;
        return None;
    };
    p.pending = true;
    p.achievement_pending = true;
    p.command_kind = 388;
    p.requested_tab = None;
    p.feedback = None;
    Some(FeatureCommand {
        capability: 199,
        kind: 388,
        payload: AchievementRequest {
            page,
            target: p.target,
        }
        .encode(),
    })
}
pub fn request(p: &mut CyclopediaCharacterPanel, intent: Intent) -> Option<FeatureCommand> {
    if !p.selected || p.request_pending() {
        return None;
    }
    if let Some(completion) = p.achievement_completion {
        let page = match intent {
            Intent::Refresh => 0,
            Intent::Previous => p.achievements.page.as_ref()?.page.checked_sub(1)?,
            Intent::Next if p.achievements.has_next() => p.achievements.page.as_ref()?.page + 1,
            Intent::Next | Intent::Completion(_) => return None,
        };
        return achievement_filter::request(p, completion, u8::try_from(page).ok()?);
    }
    p.achievements.selected = p.selected;
    p.achievements.catalog.enabled = true;
    let page = browser::request(&mut p.achievements, intent)?;
    if matches!(intent, Intent::Refresh) {
        p.achievement_profile = None;
    }
    command(p, page)
}
pub fn next_request(p: &mut CyclopediaCharacterPanel) -> Option<FeatureCommand> {
    if !p.selected || p.request_pending() {
        return None;
    }
    if p.achievement_completion.is_some() {
        return request(p, Intent::Next);
    }
    let page = browser::catalog_next_request(&mut p.achievements)?;
    command(p, page)
}
pub(super) fn apply(p: &mut CyclopediaCharacterPanel, r: &GatedCommandResult) -> bool {
    if !p.pending {
        return false;
    }
    let Some(wanted) = p.achievements.pending else {
        return false;
    };
    if p.command_kind == FILTER_COMMAND {
        return p
            .achievement_requested_completion
            .is_some_and(|completion| {
                achievement_filter::apply_reply(
                    p,
                    completion,
                    wanted,
                    p.target.or(p.achievement_character),
                    r,
                )
            });
    }
    apply_reply(p, wanted, p.target, r, false)
}

pub(super) fn apply_reply(
    p: &mut CyclopediaCharacterPanel,
    wanted: u32,
    target: Option<[u8; 16]>,
    r: &GatedCommandResult,
    browse: bool,
) -> bool {
    p.pending = false;
    p.achievement_pending = false;
    let page = matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
    .then(|| AchievementPage::decode(&r.payload).ok())
    .flatten()
    .filter(|page| target.is_none_or(|target| page.character == target))
    .filter(|page| {
        p.achievement_profile
            .as_ref()
            .is_none_or(|(id, name)| *id == page.character && *name == page.name)
    });
    let Some(page) = page else {
        browser::apply_page_result(
            &mut p.achievements,
            wanted,
            &oteryn_client_runtime::account_achievements::Response::Refused,
        );
        p.feedback = Some(tr!(
            "The server refused or returned an invalid character achievement page"
        ));
        return false;
    };
    if browse && page.page.page == wanted {
        p.achievements.catalog.enabled = false;
        p.achievements.catalog.collecting = false;
    }
    p.achievement_profile = Some((page.character, page.name));
    browser::apply_page_result(
        &mut p.achievements,
        wanted,
        &oteryn_client_runtime::account_achievements::Response::Page(page.page),
    );
    p.feedback = p.achievements.error;
    p.feedback.is_none()
}
