use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};

/// The client id of the sleeping obelisk of the Soulpit (`content/encounters/soulpit-obelisk.json`).
pub(in crate::play) const OBELISK: u16 = 47_367;

impl PlayLink {
    pub fn task_board_set_open(&self, open: bool) {
        if open {
            self.open_task_board();
        } else {
            lock(&self.mailbox).close_task_board();
        }
    }
    #[must_use]
    pub fn task_board_panel(&self) -> oteryn_client_ui::task_board::TaskBoardPanel {
        use crate::play::activity_scope::PanelRead;
        let mailbox = lock(&self.mailbox);
        let mut panel = mailbox.task_board.clone();
        panel.pending |= mailbox.panel_read_pending(PanelRead::TaskBoard)
            || mailbox.panel_read_pending(PanelRead::Soulseals);
        panel
    }
    pub fn open_task_board(&self) {
        self.open_task_board_tab(false);
    }
    pub fn open_task_board_tab(&self, weekly: bool) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.market_shortcut.cancel();
        mailbox.task_board.open_weekly = weekly;
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::TaskBoard, &self.commands, |mailbox, commands| {
            super::input::submit_full(mailbox, commands, oteryn_client_ui::task_board::FullIntent::Refresh);
        });
    }
}

impl PlayLink {
    pub fn open_soulseals(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::Soulseals, &self.commands, |mailbox, commands| {
            super::input::submit_full(mailbox, commands, oteryn_client_ui::task_board::FullIntent::Refresh);
            super::input::soulseals::send(mailbox, commands, oteryn_client_ui::task_board::fights::FightIntent::Catalogue { after: 0 });
        });
        // The soulseals are a page of the one Task Board window.
        mailbox.task_board.open = true;
    }
}

impl Mailbox {
    pub(in crate::play) fn close_task_board(&mut self) {
        self.task_board.open = false;
        self.task_board.soulseals_open = false;
        self.task_board.weekly_market_feedback = None;
        self.market_shortcut.cancel();
    }
}
