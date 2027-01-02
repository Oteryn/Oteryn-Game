use super::AchievementsPanel;
use oteryn_client_runtime::account_achievements::{AchievementCompletion, Response};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Previous,
    Next,
    Completion(AchievementCompletion),
}
pub fn request(p: &mut AchievementsPanel, intent: Intent) -> Option<u32> {
    if !p.selected {
        p.error = Some(tr!("Session ended"));
        return None;
    }
    if p.pending.is_some() {
        return None;
    }
    let page = match intent {
        Intent::Refresh => 0,
        Intent::Completion(mode) if p.completion.is_some() => {
            if p.completion != Some(mode) {
                p.completion = Some(mode);
                p.page = None;
                p.catalog.clear_projection();
            } else if p.page.is_some() {
                return None;
            }
            0
        }
        Intent::Previous if p.has_previous() => p.page.as_ref()?.page.checked_sub(1)?,
        Intent::Next if p.has_next() => p.page.as_ref()?.page.checked_add(1)?,
        _ => return None,
    };
    if matches!(intent, Intent::Refresh | Intent::Completion(_)) && p.catalog.enabled {
        p.catalog.begin();
    }
    p.pending = Some(page);
    p.error = None;
    Some(page)
}
pub fn apply_result(p: &mut AchievementsPanel, response: &Response) {
    let Some(wanted) = p.pending.take() else {
        return;
    };
    apply_page_result(p, wanted, response);
}

pub(crate) fn apply_page_result(p: &mut AchievementsPanel, wanted: u32, response: &Response) {
    p.pending = None;
    let error = match response {
        Response::Page(page) if page.page == wanted => {
            p.catalog.revision = p.catalog.revision.saturating_add(1);
            p.error = if p.catalog.enabled {
                p.catalog.accept(page, p.completion).err()
            } else {
                None
            };
            if p.error.is_some() {
                // Previous and Next ask the server again unless a full list is shown.
                p.catalog.enabled = false;
            }
            p.page = Some(page.clone());
            return;
        }
        Response::Page(_) => tr!("Invalid achievements page"),
        Response::Refused => tr!("The server refused the achievements query"),
        Response::PayloadLimitExceeded => "The achievements page exceeds the server's size limit",
        Response::AccountDataIntegrity => "Your account achievement data needs support",
    };
    if p.catalog.collecting {
        // A stopped collection must not keep Previous and Next disabled.
        p.catalog.enabled = false;
    }
    p.catalog.collecting = false;
    p.error = Some(error);
}

pub fn catalog_next_request(p: &mut AchievementsPanel) -> Option<u32> {
    if p.catalog.enabled
        && p.catalog.collecting
        && p.error.is_none()
        && p.pending.is_none()
        && p.has_next()
    {
        request(p, Intent::Next)
    } else {
        None
    }
}
