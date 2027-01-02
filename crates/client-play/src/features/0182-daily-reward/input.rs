use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::daily_reward::{Intent, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn open_reward_store_offers(&self, search: &str) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if let Err(message) = self.open_product_offers(&mut mailbox.store, search) {
            mailbox.daily_reward.feedback = Some(message);
            return false;
        }
        true
    }

    pub fn daily_reward_close(&self) {
        lock(&self.mailbox).daily_reward.open = false;
    }

    /// Opens the window of the reward calendar; without a calendar there is nothing to open.
    #[cfg(bevy_shell)]
    pub fn reward_calendar_open(&self) {
        let panel = &mut lock(&self.mailbox).daily_reward;
        panel.calendar_open = panel.calendar.is_some();
    }

    #[cfg(bevy_shell)]
    pub fn reward_calendar_close(&self) {
        lock(&self.mailbox).daily_reward.calendar_open = false;
    }

    pub fn daily_reward_request_bound(
        &self,
        expected: &oteryn_client_ui::daily_reward::DailyRewardPanel,
        intent: Intent,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked()
            || mailbox.daily_reward != *expected
            || !expected.open
            || !expected.selected
            || expected.pending
            || (intent == Intent::Claim
                && expected
                    .wall
                    .is_none_or(|wall| wall.claimed || !wall.claim_enabled))
        {
            return false;
        }
        enqueue(&mut mailbox, &self.commands, intent);
        mailbox.daily_reward.pending
    }

    pub fn daily_reward_details_request(&self) {
        enqueue_details(&mut lock(&self.mailbox), &self.commands);
    }

    pub fn daily_reward_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn daily_reward_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::daily_reward::open_key(events) {
            return false;
        }
        self.daily_reward_request(Intent::Refresh);
        lock(&self.mailbox).daily_reward.open = true;
        true
    }
}
/// The client ids of the reward shrines, as `shrine_source_ids` of
/// `content/interactions/daily-rewards.json` lists them.
const SHRINES: [u16; 6] = [25_720, 25_721, 25_722, 25_723, 25_802, 25_803];

pub(in crate::play) fn is_reward_shrine(appearance_id: u16) -> bool {
    SHRINES.contains(&appearance_id)
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if mailbox.world_input_blocked() {
        return;
    }
    if let Some(command) = request(&mut mailbox.daily_reward, intent) {
        if intent == Intent::Refresh {
            mailbox.daily_reward.details_attempted = false;
        }
        if commands.send(PlayCommand::DailyReward(command)).is_err() {
            mailbox.daily_reward.pending = false;
            mailbox.daily_reward.feedback = Some(tr!("The session has ended"));
        }
    }
}

pub(in crate::play) fn enqueue_details(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    if mailbox.world_input_blocked() {
        return;
    }
    if let Some(command) =
        oteryn_client_ui::daily_reward::request_details(&mut mailbox.daily_reward)
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        mailbox.daily_reward.pending = false;
        mailbox.daily_reward.details_pending = false;
        mailbox.daily_reward.feedback = Some("The session has ended");
    }
}

impl PlayLink {
    pub fn returner_reward_request(&self, claim: bool) {
        enqueue_returner(&mut lock(&self.mailbox), &self.commands, claim);
    }
}
pub(in crate::play) fn enqueue_returner(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    claim: bool,
) {
    if mailbox.world_input_blocked() {
        return;
    }
    if let Some(request) =
        super::protocol::returner_exchange::ReturnerExchange::prepare(mailbox, claim, false)
    {
        mailbox.register_fifo_exchange(commands, request);
    }
}
