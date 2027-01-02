use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::boss_rewards::{Intent, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    pub fn boss_rewards_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn boss_rewards_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::boss_rewards::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.boss_rewards.open = true;
        // The window lists the bosses whose rewards wait for the player.
        mailbox.boss_encounter.rewards_wished = mailbox.boss_encounter.selected;
        tick(&mut mailbox, &self.commands);
        true
    }
}
/// Reads the reward list for the open window as soon as no other boss request waits.
pub(in crate::play) fn tick(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    let bosses = &mut mailbox.boss_encounter;
    if !bosses.pending && std::mem::take(&mut bosses.rewards_wished) {
        crate::play::feature_0117_boss_encounter::input::enqueue(
            mailbox,
            commands,
            oteryn_client_ui::boss_encounter::Intent::Rewards,
        );
    }
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if let Some(command) = request(&mut mailbox.boss_rewards, intent)
        && commands.send(PlayCommand::BossRewards(command)).is_err()
    {
        mailbox.boss_rewards.pending = false;
        mailbox.boss_rewards.feedback = Some(tr!("The session has ended"));
    }
}
