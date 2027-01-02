use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    pub(in crate::play) fn task_board_weekly_results_initialize(&self, selected: bool) {
        lock(&self.0).task_board.weekly_results_selected = selected;
    }

    pub(in crate::play) fn task_board_daily_bounty_initialize(
        &self,
        selected: bool,
        claimed_selected: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.task_board.daily_bounty_selected = selected;
        mailbox.task_board.daily_bounty_claimed_selected = claimed_selected;
    }

    pub(in crate::play) fn task_board_markers_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.task_board.markers_selected = selected;
        mailbox.task_board.markers = Default::default();
    }

    pub(in crate::play) fn task_board_initialize(&self, selected: bool) {
        let mut m = lock(&self.0);
        m.task_board.selected = selected;
        m.task_board.creatures = None;
        m.task_board.fights = Default::default();
    }
    pub(in crate::play) fn task_board_result(
        &self,
        command: &oteryn_client_runtime::task_board::TaskBoardCommand,
        response: &oteryn_client_runtime::task_board::TaskBoardResponse,
    ) {
        let mut mailbox = lock(&self.0);
        oteryn_client_ui::task_board::apply_result(&mut mailbox.task_board, response);
        let confirmed = matches!(
            response.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        ) && response.reply.as_ref().is_some_and(|reply| !reply.refused);
        publish_progress(&mut mailbox, confirmed, command.0.action == 3);
    }
}

impl crate::play::Outbox {
    pub(in crate::play) fn task_board_feature_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        use oteryn_client_runtime::task_board::task_board::full;
        let request = full::decode_request(&command.payload);
        if let Ok(query) = &request
            && query.action == full::catalogue::ACTION
        {
            oteryn_client_ui::task_board::apply_creature_page(
                &mut lock(&self.0).task_board,
                query,
                result,
            );
            return;
        }
        let talisman = request.is_ok_and(|request| matches!(request.action, 17 | 18));
        self.apply_task_board_full_result(result, talisman);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn task_board_full_result(
        &self,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        self.apply_task_board_full_result(result, false);
    }

    fn apply_task_board_full_result(
        &self,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
        talisman: bool,
    ) {
        let mut mailbox = lock(&self.0);
        let confirmed =
            oteryn_client_ui::task_board::apply_full_result(&mut mailbox.task_board, result);
        publish_progress(&mut mailbox, confirmed, talisman);
    }
}

fn publish_progress(mailbox: &mut crate::play::mailbox::Mailbox, confirmed: bool, talisman: bool) {
    if confirmed && talisman {
        mailbox.connection.notices.confirm(
            crate::play::mailbox::logout::ExchangeSlot::TaskBoard,
            tr!("Bounty Talisman updated."),
        );
    }
    crate::play::feature_0010_analyser::protocol::task_progress(mailbox, confirmed);
}

impl crate::play::Outbox {
    pub(in crate::play) fn soulseal_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        oteryn_client_ui::task_board::fights::apply(&mut lock(&self.0).task_board, command, result);
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_task_board_fixture(&self, panel: oteryn_client_ui::task_board::TaskBoardPanel) {
        lock(&self.0).task_board = panel;
    }
    pub fn bevy_task_board_full_result(
        &self,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        self.task_board_full_result(result);
    }
}
