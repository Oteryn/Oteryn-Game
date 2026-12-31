//! Hold first-open reads until the normal session FIFO accepts commands.
use crate::combat_input::PlayCommand;
use crate::play::mailbox::Mailbox;
use tokio::sync::mpsc::{UnboundedSender, WeakUnboundedSender};

use std::collections::VecDeque;

type Read = fn(&mut Mailbox, &UnboundedSender<PlayCommand>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum PanelRead {
    AccountFriends,
    Achievements,
    Atlas,
    CastControl,
    ChannelSwitch,
    CharacterTitles,
    ChatPrivate,
    CoinMarket,
    Depot,
    Guild,
    Guildhall,
    Highscores,
    HirelingManagement,
    HouseFurniture,
    HouseOwnership,
    HouseRotation,
    Imbue,
    ImbueTracker,
    ItemCatalogue,
    Market,
    Party,
    Premium,
    Prey,
    Proficiency,
    Quest,
    QuestTracker,
    Returner,
    Sanctions,
    Soulseals,
    SpellCatalogue,
    Spellbook,
    Stash,
    Store,
    #[cfg(bevy_shell)]
    StoreHistory,
    TaskBoard,
    #[cfg_attr(not(bevy_shell), allow(dead_code))]
    TradeLook,
    Vip,
    #[cfg(bevy_shell)]
    VipHud,
    Wheel,
}

impl PanelRead {
    fn open_flag(self, mailbox: &mut Mailbox) -> Option<&mut bool> {
        Some(match self {
            #[cfg(bevy_shell)]
            Self::VipHud => return None,
            Self::TradeLook => return None,
            Self::AccountFriends => &mut mailbox.vip.account_open,
            Self::Achievements => &mut mailbox.achievements.open,
            Self::Atlas => &mut mailbox.properties.cyclopedia_map.geometry.open,
            Self::CastControl => &mut mailbox.cast_control.open,
            Self::ChannelSwitch => &mut mailbox.channel_switch.open,
            Self::CharacterTitles => &mut mailbox.properties.character_info.titles_open,
            Self::ChatPrivate => &mut mailbox.chat_private_open,
            Self::CoinMarket => &mut mailbox.market.coins.open,
            Self::Depot => &mut mailbox.depot.open,
            Self::Guild => &mut mailbox.guild.open,
            Self::Guildhall => &mut mailbox.properties.guildhall.open,
            Self::Highscores => &mut mailbox.highscores.open,
            Self::HirelingManagement => &mut mailbox.hireling_management.open,
            Self::HouseFurniture => &mut mailbox.properties.house_furniture_wrap.open,
            Self::HouseOwnership => &mut mailbox.properties.house.ownership.open,
            Self::HouseRotation => &mut mailbox.properties.house_furniture_rotation.open,
            Self::Imbue => &mut mailbox.imbue.open,
            Self::ImbueTracker => &mut mailbox.imbue.tracker_open,
            Self::ItemCatalogue => &mut mailbox.discovery.inspection.catalogue_open,
            Self::Market => &mut mailbox.market.open,
            Self::Party => &mut mailbox.party.open,
            Self::Premium => &mut mailbox.premium_game.open,
            Self::Prey => &mut mailbox.prey.open,
            Self::Proficiency => &mut mailbox.weapon_proficiency.open,
            Self::Quest => &mut mailbox.quest.open,
            Self::QuestTracker => &mut mailbox.quest.tracker_open,
            Self::Returner => &mut mailbox.daily_reward.returner_open,
            Self::Sanctions => &mut mailbox.sanctions.open,
            Self::Soulseals => &mut mailbox.task_board.soulseals_open,
            Self::SpellCatalogue => &mut mailbox.spell_catalog.open,
            Self::Spellbook => &mut mailbox.spellbook_details.open,
            Self::Stash => &mut mailbox.stash.open,
            Self::Store => &mut mailbox.store.open,
            #[cfg(bevy_shell)]
            Self::StoreHistory => &mut mailbox.discovery.history.open,
            Self::TaskBoard => &mut mailbox.task_board.open,
            Self::Vip => &mut mailbox.vip.open,
            Self::Wheel => &mut mailbox.wheel.open,
        })
    }

    fn is_open(self, mailbox: &mut Mailbox) -> bool {
        #[cfg(bevy_shell)]
        if self == Self::StoreHistory && !mailbox.store.open {
            return false;
        }
        self.open_flag(mailbox).is_none_or(|open| *open)
            || (self == Self::SpellCatalogue && mailbox.spellbook_details.open)
    }

    /// Whether an answer on its way makes the panel refuse another request.
    fn busy(self, mailbox: &Mailbox) -> bool {
        match self {
            Self::AccountFriends | Self::Vip => mailbox.vip.pending,
            Self::Imbue => mailbox.connection.imbue_reservation.is_some(),
            Self::TradeLook => mailbox.discovery.inspection.pending,
            #[cfg(bevy_shell)]
            Self::VipHud => mailbox.vip.pending,
            _ => false,
        }
    }

    fn open(self, mailbox: &mut Mailbox) {
        if let Some(open) = self.open_flag(mailbox) {
            *open = true;
        }
    }
}

#[derive(Debug)]
pub(in crate::play) enum PendingPanelRead {
    Panel {
        panel: PanelRead,
        commands: WeakUnboundedSender<PlayCommand>,
        submit: Read,
    },
    // The Cyclopedia queue owns the request; this marks its place among panel reads.
    Cyclopedia(u64),
}

impl Mailbox {
    pub(in crate::play) fn open_panel_read(
        &mut self,
        panel: PanelRead,
        commands: &UnboundedSender<PlayCommand>,
        submit: Read,
    ) {
        panel.open(self);
        self.request_panel_read(panel, commands, submit);
    }

    pub(in crate::play) fn request_panel_read(
        &mut self,
        panel: PanelRead,
        commands: &UnboundedSender<PlayCommand>,
        submit: Read,
    ) {
        if !self.scope_initialize
            && !self.scope_pending
            && !self.logout_pending()
            && self.pending_panel_reads.is_empty()
            && !panel.busy(self)
        {
            submit(self, commands);
        } else if !commands.is_closed() {
            // Reopening a panel replaces its pending read and puts it at the latest FIFO position.
            self.cancel_panel_read(panel);
            self.pending_panel_reads.push_back(PendingPanelRead::Panel {
                panel,
                commands: commands.downgrade(),
                submit,
            });
        }
    }

    pub(in crate::play) fn cancel_panel_read(&mut self, panel: PanelRead) {
        self.pending_panel_reads.retain(
            |entry| !matches!(entry, PendingPanelRead::Panel { panel: queued, .. } if *queued == panel),
        );
    }

    pub(in crate::play) fn panel_read_pending(&self, panel: PanelRead) -> bool {
        self.pending_panel_reads
            .iter()
            .any(|entry| matches!(entry, PendingPanelRead::Panel { panel: queued, .. } if *queued == panel))
    }

    pub(in crate::play) fn panel_open_during_init(&mut self, panel: PanelRead) -> bool {
        self.panel_read_pending(panel) && panel.is_open(self)
    }

    pub(super) fn take_open_panel_reads(&mut self) -> VecDeque<PendingPanelRead> {
        std::mem::take(&mut self.pending_panel_reads)
            .into_iter()
            .filter(|entry| match entry {
                PendingPanelRead::Panel { panel, .. } => panel.is_open(self),
                PendingPanelRead::Cyclopedia(_) => true,
            })
            .collect()
    }

    pub(super) fn restore_panel_reads(&mut self, reads: VecDeque<PendingPanelRead>) {
        for entry in &reads {
            if let PendingPanelRead::Panel { panel, .. } = entry {
                panel.open(self);
                #[cfg(bevy_shell)]
                if *panel == PanelRead::StoreHistory {
                    self.store.open = true;
                    self.store.page = oteryn_client_ui::store::StorePage::History;
                }
            }
        }
        self.pending_panel_reads = reads;
    }

    pub(in crate::play) fn queue_cyclopedia_panel_read(&mut self) -> u64 {
        self.cyclopedia_panel_read_id = self.cyclopedia_panel_read_id.wrapping_add(1);
        let id = self.cyclopedia_panel_read_id;
        self.pending_panel_reads
            .push_back(PendingPanelRead::Cyclopedia(id));
        id
    }

    pub(in crate::play) fn cyclopedia_panel_read_pending(&self, id: u64) -> bool {
        self.pending_panel_reads
            .iter()
            .any(|entry| matches!(entry, PendingPanelRead::Cyclopedia(queued) if *queued == id))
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
        let mut held = VecDeque::new();
        while !matches!(
            self.pending_panel_reads.front(),
            Some(PendingPanelRead::Cyclopedia(_)) if self.cyclopedia_active.is_some()
        ) {
            let Some(entry) = self.pending_panel_reads.pop_front() else {
                break;
            };
            if let PendingPanelRead::Panel { panel, .. } = &entry
                && panel.busy(self)
            {
                held.push_front(entry);
                continue;
            }
            match entry {
                PendingPanelRead::Panel {
                    panel,
                    commands,
                    submit,
                } => {
                    if panel.is_open(self)
                        && let Some(commands) = commands.upgrade()
                    {
                        submit(self, &commands);
                    }
                }
                PendingPanelRead::Cyclopedia(_) => {
                    crate::play::feature_0199_cyclopedia_character::input::drain_cyclopedia_intents(
                        self,
                    );
                }
            }
        }
        for entry in held {
            self.pending_panel_reads.push_front(entry);
        }
    }
}
