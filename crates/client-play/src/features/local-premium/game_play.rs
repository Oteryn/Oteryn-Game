//! Mounted inside play's Store view to keep mailbox access within its owner.
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
impl Outbox {
    pub fn premium_game_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.premium_game = crate::premium::game::Panel {
            selected,
            open: mailbox.panel_open_during_init(crate::play::activity_scope::PanelRead::Premium),
            ..Default::default()
        };
    }
    pub fn premium_game_result(&self, command: &FeatureCommand, result: &GatedCommandResult) {
        lock(&self.0).premium_game.apply(command, result);
    }
}
impl PlayLink {
    pub fn premium_overview_text(&self) -> String {
        lock(&self.mailbox).premium_game.view.status_text()
    }
    /// The last answer in words, and what the last accepted overview says now.
    #[cfg(bevy_shell)]
    pub fn premium_overview_facts(&self) -> (String, Option<crate::premium::game::Facts>) {
        let view = &lock(&self.mailbox).premium_game.view;
        (view.feedback.clone(), view.facts())
    }
    /// Whether the own account is Premium, once known; a window that shows it asks again every
    /// 30 seconds.
    #[cfg(bevy_shell)]
    pub fn premium_watch(&self) -> Option<bool> {
        let (premium, ask) = {
            let panel = &lock(&self.mailbox).premium_game;
            let ask = panel
                .started
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(30));
            (panel.view.current_premium(), ask && !panel.pending)
        };
        if ask {
            self.premium_overview_refresh();
        }
        premium
    }
    pub fn premium_overview_refresh(&self) {
        submit(&mut lock(&self.mailbox), &self.commands);
    }
    pub fn premium_overview_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(
            crate::play::activity_scope::PanelRead::Premium,
            &self.commands,
            |mailbox, commands| {
                submit(mailbox, commands);
            },
        );
    }
}

fn submit(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    if let Some(command) = mailbox.premium_game.request()
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        mailbox.premium_game.fail("The session has ended.");
    }
}

pub(in crate::play) fn premium_form(
    _link: &PlayLink,
) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: "Oteryn Premium overview",
        labels: &[],
        buttons: &["Refresh Premium status"],
        snapshot: |mailbox| {
            let p = &mailbox.premium_game;
            (p.open, p.pending, Vec::new(), p.view.status_text())
        },
        set_open: |mailbox, open| mailbox.premium_game.open = open,
        submit: |mailbox, commands, _, _| {
            submit(mailbox, commands);
        },
    }
}
