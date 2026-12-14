#[cfg(bevy_shell)]
mod bevy;
use crate::play::{PlayLink, mailbox::lock};
#[cfg(bevy_shell)]
pub(crate) use bevy::{ForgeControl, forge_action_enabled, forge_retry_enabled};
impl PlayLink {
    #[must_use]
    pub fn item_forge_panel(&self) -> oteryn_client_ui::item_forge::ItemForgePanel {
        lock(&self.mailbox).item_forge.clone()
    }
}
#[cfg(test)]
#[path = "native.rs"]
pub(in crate::play) mod native;
