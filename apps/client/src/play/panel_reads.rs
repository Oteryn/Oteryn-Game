//! Hold first-open reads until the normal session FIFO accepts commands.
use crate::combat_input::PlayCommand;
use crate::play::mailbox::Mailbox;
use tokio::sync::mpsc::{UnboundedSender, WeakUnboundedSender};

type Read = fn(&mut Mailbox, &UnboundedSender<PlayCommand>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum PanelRead {
    Achievements,
    Atlas,
    ChannelSwitch,
    Highscores,
    HouseOwnership,
    Party,
    Proficiency,
    Returner,
    Spellbook,
    SpellCatalogue,
    Stash,
}

impl PanelRead {
    fn is_open(self, mailbox: &Mailbox) -> bool {
        match self {
            Self::Achievements => mailbox.achievements.open,
            Self::Atlas => mailbox.properties.cyclopedia_map.geometry.open,
            Self::ChannelSwitch => mailbox.channel_switch.open,
            Self::Highscores => mailbox.highscores.open,
            Self::HouseOwnership => mailbox.properties.house.ownership.open,
            Self::Party => mailbox.party.open,
            Self::Proficiency => mailbox.weapon_proficiency.open,
            Self::Returner => mailbox.daily_reward.returner_open,
            Self::Spellbook => mailbox.spellbook_details.open,
            Self::SpellCatalogue => mailbox.spell_catalog.open || mailbox.spellbook_details.open,
            Self::Stash => mailbox.stash.open,
        }
    }
}

#[derive(Debug)]
pub(in crate::play) struct PendingPanelRead {
    panel: PanelRead,
    commands: WeakUnboundedSender<PlayCommand>,
    submit: Read,
}

impl Mailbox {
    pub(in crate::play) fn request_panel_read(
        &mut self,
        panel: PanelRead,
        commands: &UnboundedSender<PlayCommand>,
        submit: Read,
    ) {
        if !self.scope_initialize {
            submit(self, commands);
        } else if !self.scope_pending && !self.logout_pending() && !commands.is_closed() {
            // Reopening a panel replaces its pending read and puts it at the latest FIFO position.
            self.cancel_panel_read(panel);
            self.pending_panel_reads.push(PendingPanelRead {
                panel,
                commands: commands.downgrade(),
                submit,
            });
        }
    }

    pub(in crate::play) fn cancel_panel_read(&mut self, panel: PanelRead) {
        self.pending_panel_reads
            .retain(|entry| entry.panel != panel);
    }

    pub(in crate::play) fn panel_read_pending(&self, panel: PanelRead) -> bool {
        self.pending_panel_reads
            .iter()
            .any(|entry| entry.panel == panel)
    }

    pub(in crate::play) fn drain_panel_reads(&mut self) {
        if self.pending_panel_reads.is_empty()
            || self.scope_pending
            || self.scope_initialize
            || self.activity_reset_commands
            || self.death_reset_commands
            || self.logout_pending()
        {
            return;
        }
        for entry in std::mem::take(&mut self.pending_panel_reads) {
            if entry.panel.is_open(self)
                && let Some(commands) = entry.commands.upgrade()
            {
                (entry.submit)(self, &commands);
            }
        }
    }
}
