#[path = "input/soulseals.rs"]
pub(in crate::play) mod soulseals;
use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::task_board::{Intent, TaskBoardStatus, request};
impl PlayLink {
    pub fn task_board_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::task_board::soulseals_key(events) {
            self.open_soulseals();
            return true;
        }
        if !oteryn_client_ui::task_board::open_key(events) {
            return false;
        }
        self.open_task_board();
        true
    }

    pub fn task_board_request(&self, intent: Intent) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) = request(&mut mailbox.task_board, intent)
            && self.commands.send(PlayCommand::TaskBoard(command)).is_err()
        {
            mailbox.task_board.pending = false;
            mailbox.task_board.status = TaskBoardStatus::SessionEnded;
        }
    }
}

impl PlayLink {
    pub fn task_board_full_request(&self, intent: oteryn_client_ui::task_board::FullIntent) {
        let mut mailbox = lock(&self.mailbox);
        submit_full(&mut mailbox, &self.commands, intent);
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    /// Reads the board again while its window is open.
    pub fn task_board_poll(&self) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) = oteryn_client_ui::task_board::quiet_request(&mut mailbox.task_board)
            && self.commands.send(PlayCommand::Feature(command)).is_err()
        {
            mailbox.task_board.pending = false;
            mailbox.task_board.status = TaskBoardStatus::SessionEnded;
        }
    }
}

pub(super) fn submit_full(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    intent: oteryn_client_ui::task_board::FullIntent,
) {
    let command = match intent {
        oteryn_client_ui::task_board::FullIntent::Elite(enabled) => {
            oteryn_client_ui::task_board_weekly_results::set_elite(&mut mailbox.task_board, enabled)
        }
        intent => oteryn_client_ui::task_board::full_request(&mut mailbox.task_board, intent),
    };
    if let Some(command) = command
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        mailbox.task_board.pending = false;
        mailbox.task_board.status = TaskBoardStatus::SessionEnded;
    }
}

pub(in crate::play) fn enqueue_talisman(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    intent: oteryn_client_ui::task_board::talisman::Intent,
) -> bool {
    use oteryn_client_ui::task_board::talisman;
    if mailbox.world_input_blocked() {
        return false;
    }
    let talisman::Intent::Upgrade(path) = intent;
    let Some(level) = mailbox
        .task_board
        .weekly
        .as_ref()
        .and_then(|reply| reply.talisman.get(usize::from(path)))
    else {
        mailbox.task_board.status = TaskBoardStatus::TalismanSelectionRequired;
        return false;
    };
    if level.level >= talisman::MAX_LEVEL {
        mailbox.task_board.status = TaskBoardStatus::TalismanAtMaximum;
        return false;
    }
    let Some(command) = talisman::request(&mut mailbox.task_board, intent) else {
        return false;
    };
    if commands.send(PlayCommand::Feature(command)).is_err() {
        mailbox.task_board.pending = false;
        mailbox.task_board.status = TaskBoardStatus::SessionEnded;
        return false;
    }
    true
}
impl PlayLink {
    pub fn task_board_talisman_request(
        &self,
        intent: oteryn_client_ui::task_board::talisman::Intent,
    ) -> bool {
        enqueue_talisman(&mut lock(&self.mailbox), &self.commands, intent)
    }
}

impl PlayLink {
    /// Check the committed calendar once after admission, without opening the Task Board.
    pub(in crate::play) fn poll_weekly_results(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.task_board;
        if !panel.selected || !panel.weekly_results_selected {
            return;
        }
        if !panel.weekly_checked && !panel.pending {
            panel.weekly_checked = true;
            if panel.weekly.is_none()
                && let Some(command) = oteryn_client_ui::task_board_weekly_results::request(panel)
                && self.commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.pending = false;
                panel.status = TaskBoardStatus::SessionEnded;
            }
        }
        let period = panel
            .weekly
            .as_ref()
            .and_then(|reply| reply.weekly_results.as_ref())
            .map(|results| results.period);
        if let Some(period) = period
            && panel.weekly_results_seen != Some(period)
        {
            panel.weekly_results_seen = Some(period);
            panel.weekly_results_open = true;
        }
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn task_board_action_bound(
        &self,
        expected: &oteryn_client_ui::task_board::TaskBoardPanel,
        intent: oteryn_client_ui::task_board::FullIntent,
    ) -> bool {
        use oteryn_client_ui::task_board::{FullIntent, full_request};
        let mut m = lock(&self.mailbox);
        if m.world_input_blocked()
            || !m.task_board.open
            || &m.task_board != expected
            || !matches!(
                intent,
                FullIntent::Preferred(..)
                    | FullIntent::Unwanted(..)
                    | FullIntent::UnlockList
                    | FullIntent::BuyShop(_)
                    | FullIntent::Elite(_)
                    | FullIntent::ClaimDailyBountyToken
                    | FullIntent::ReplaceOldestBountyToken
            )
        {
            return false;
        }
        let Some(command) = full_request(&mut m.task_board, intent) else {
            return false;
        };
        if self.commands.send(PlayCommand::Feature(command)).is_err() {
            m.task_board.pending = false;
            m.task_board.status = TaskBoardStatus::SessionEnded;
            return false;
        }
        true
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub fn task_board_due_results(
        &self,
    ) -> Option<oteryn_client_ui::task_board::task_board::full::WeeklyResults> {
        let mailbox = lock(&self.mailbox);
        let panel = &mailbox.task_board;
        let results = panel.weekly.as_ref()?.weekly_results.as_ref()?;
        (panel.weekly_results_open && panel.weekly_results_seen == Some(results.period))
            .then(|| results.clone())
    }

    pub fn task_board_dismiss_results(&self, period: u64) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.task_board;
        if panel.weekly_results_seen == Some(period) {
            panel.weekly_results_open = false;
        }
    }

    pub fn task_board_store(&self, expected: &oteryn_client_ui::task_board::TaskBoardPanel) {
        let mut mailbox = lock(&self.mailbox);
        if !expected.open
            || mailbox.task_board != *expected
            || mailbox.world_input_blocked()
            || mailbox.store.confirmed_purchase.is_some()
        {
            return;
        }
        if let Some(command) =
            oteryn_client_ui::store::browse_shortcut(&mut mailbox.store, "featured", "Task")
        {
            if self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_ok()
            {
                mailbox.store.open = true;
                mailbox.close_task_board();
            } else {
                mailbox.store.abandon_browse();
                mailbox.task_board.status = TaskBoardStatus::SessionEnded;
            }
        }
    }
}
