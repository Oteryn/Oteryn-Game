use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn appearance_panel(&self) -> oteryn_client_ui::appearance::Panel {
        lock(&self.mailbox).properties.appearance.clone()
    }
    /// The look type and the colour indices the own character has on the map. A character that
    /// never chose an outfit has these alone.
    pub fn own_look(&self) -> Option<(u32, [u16; 4], u8)> {
        let mailbox = lock(&self.mailbox);
        let own = mailbox.bar_actions.own_actor.as_ref()?.entity;
        mailbox
            .appearance_state
            .iter()
            .find(|visible| visible.entity.entity == own)
            .and_then(|visible| match visible.look {
                Some(oteryn_session::Look::Outfit {
                    look_type,
                    colours,
                    addons,
                }) => Some((look_type, colours, addons)),
                _ => None,
            })
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "view/preview.rs"]
pub(in crate::play) mod gallery_preview;

#[path = "view/memorial.rs"]
pub(in crate::play) mod memorial;

#[cfg(all(any(test, feature = "test-support"), not(bevy_shell)))]
#[path = "preview.rs"]
pub(in crate::play) mod preview;

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_outfit_test_panel(&self, panel: oteryn_client_ui::appearance::Panel) {
        lock(&self.0).properties.appearance = panel;
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn outfit_preview_fixture(
        &self,
        title: oteryn_client_runtime::character_info_panel::CharacterTitle,
        page: oteryn_client_runtime::cyclopedia_character::gallery::Page,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.properties.character_info.own_titles =
            Some(oteryn_client_ui::character_info::OwnTitles {
                earned: vec![title],
                selected: Some(title),
            });
        mailbox.cyclopedia_character.gallery.page = Some(page);
    }
    /// [`Self::outfit_preview_fixture`] with every gallery entry owned from the starter source.
    pub fn owned_outfit_preview_fixture(
        &self,
        title: oteryn_client_runtime::character_info_panel::CharacterTitle,
        page: oteryn_client_runtime::cyclopedia_character::gallery::Page,
    ) {
        let entries = page.entries.len();
        self.outfit_preview_fixture(title, page);
        let mut mailbox = lock(&self.0);
        mailbox.cyclopedia_character.gallery.sources = vec![
            oteryn_client_runtime::cyclopedia_character::gallery::owned::Source::Starter
                as u8;
            entries
        ];
        mailbox.cyclopedia_character.gallery.owned_selected = true;
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_appearance_selected(&self) {
        lock(&self.0).properties.appearance.selected = true;
    }
}
