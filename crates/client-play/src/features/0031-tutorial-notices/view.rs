use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    /// Changes presentation visibility without changing the retained server notices.
    pub fn notices_set_open(&self, open: bool) {
        let mut m = lock(&self.mailbox);
        let query = open && !m.notices.open;
        m.notices.open = open;
        drop(m);
        if query {
            self.guide_request(0);
        }
    }

    #[must_use]
    pub fn notices_panel(&self) -> oteryn_client_ui::tutorial_notices::NoticePanel {
        lock(&self.mailbox).notices.clone()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "guide_tests.rs"]
mod guide_tests;

/// The native compendium presenter for live notices and the two player-guide tabs.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn compendium_text(
    panel: &oteryn_client_ui::tutorial_notices::NoticePanel,
    tab: usize,
) -> Option<String> {
    if !panel.open {
        return None;
    }
    if tab == 0 {
        return Some(oteryn_client_ui::tutorial_notices::panel_text(panel));
    }
    let mut guide = oteryn_client_ui::guide::Guide::default();
    guide.select(match tab {
        1 => oteryn_client_ui::guide::Page::Basics,
        2 => oteryn_client_ui::guide::Page::Recommendations,
        _ => return None,
    });
    Some(guide.text())
}

/// Read the same bounded package bulletin used by the sign-in news browser.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn compendium_updates(directory: &std::path::Path) -> String {
    crate::bulletin::Browser::load(directory)
        .map(|browser| browser.news())
        .unwrap_or_else(|error| format!("Updates unavailable: {error}"))
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn compendium_page_text(
    panel: &oteryn_client_ui::tutorial_notices::NoticePanel,
    tab: usize,
    updates: &str,
) -> Option<String> {
    if tab <= 2 {
        return compendium_text(panel, tab);
    }
    if !panel.open {
        return None;
    }
    if tab == 3 {
        return Some(format!("Updates\r\n\r\n{updates}"));
    }
    let mut guide = oteryn_client_ui::guide::Guide::default();
    guide.select(match tab {
        4 => oteryn_client_ui::guide::Page::Features,
        5 => oteryn_client_ui::guide::Page::Help,
        _ => return None,
    });
    Some(guide.text())
}
