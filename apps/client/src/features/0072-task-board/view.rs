use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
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
        lock(&self.mailbox).task_board.clone()
    }
    pub fn open_task_board(&self) {
        self.open_task_board_tab(false);
    }
    pub fn open_task_board_tab(&self, weekly: bool) {
        self.task_board_full_request(oteryn_client_ui::task_board::FullIntent::Refresh);
        let mut mailbox = lock(&self.mailbox);
        oteryn_client_ui::market::details::cancel_open_book(&mut mailbox.market);
        mailbox.task_board.open_weekly = weekly;
        mailbox.task_board.open = true;
    }
}

impl PlayLink {
    pub fn open_soulseals(&self) {
        self.task_board_full_request(oteryn_client_ui::task_board::FullIntent::Refresh);
        self.soulseal_catalogue_request(0);
        lock(&self.mailbox).task_board.soulseals_open = true;
    }
}

impl Mailbox {
    pub(in crate::play) fn close_task_board(&mut self) {
        self.task_board.open = false;
        self.task_board.weekly_market_feedback = None;
        oteryn_client_ui::market::details::cancel_open_book(&mut self.market);
    }
}
