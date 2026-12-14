use crate::combat_input::PlayCommand;
use crate::play::{
    activity_scope::PanelRead,
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::account_achievements::{AchievementFilter, AchievementSort, Intent};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

use super::protocol::{AccountRead, submit};

impl PlayLink {
    pub fn achievements_browse(
        &self,
        search: &str,
        filter: AchievementFilter,
        sort: AchievementSort,
    ) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.achievements.selected {
            mailbox
                .achievements
                .catalog
                .set_options(search, filter, sort);
        }
    }

    pub fn achievements_request(&self, intent: Intent) {
        submit_intent(&mut lock(&self.mailbox), &self.commands, intent);
    }

    pub fn achievements_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::account_achievements::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.achievements.open = true;
        mailbox.request_panel_read(PanelRead::Achievements, &self.commands, |mailbox, commands| {
            submit_intent(mailbox, commands, Intent::Refresh);
        });
        true
    }
}

pub(super) fn submit_intent(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    submit(mailbox, commands, AccountRead::Intent(intent));
}
