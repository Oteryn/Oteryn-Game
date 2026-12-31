//! Persisted console projections and geometry for the four existing spell-slot callers.
use super::SettingsState;
use oteryn_client_ui::chat::{CommunicationList, CommunicationLists, NameList};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConsolePreferences {
    pub guild_channel: bool,
    pub public_rooms: [bool; 8],
    pub conversations: Vec<String>,
    pub communication: CommunicationPreferences,
    pub local_channels: [bool; 3],
    pub auto_private_tabs: bool,
    pub join_leave: bool,
    pub events: bool,
    pub information: bool,
    pub levels: bool,
    pub seconds: bool,
    pub status: bool,
    pub others_status: bool,
    pub timestamps: bool,
    pub visible: [bool; 5],
    pub mode_labels: bool,
    pub dropped: bool,
    pub feedback: bool,
    pub line_limit: u16,
}
impl Default for ConsolePreferences {
    fn default() -> Self {
        Self {
            guild_channel: false,
            public_rooms: [false; 8],
            conversations: Vec::new(),
            communication: CommunicationPreferences::default(),
            local_channels: [true, true, true],
            auto_private_tabs: false,
            join_leave: true,
            events: true,
            information: true,
            levels: true,
            seconds: false,
            status: true,
            others_status: false,
            timestamps: true,
            visible: [true; 5],
            mode_labels: false,
            dropped: true,
            feedback: true,
            line_limit: 1000,
        }
    }
}

/// The order of the VIP list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VipSort {
    Name,
    #[default]
    Status,
    Icon,
}

/// How the player set up the VIP list; OTClient keeps it in `VipList` of its settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VipListPreferences {
    pub sort: VipSort,
    pub hide_offline: bool,
    pub grouped: bool,
}

/// The names and check boxes of the Ignore List window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommunicationPreferences {
    pub ignore_suspended: bool,
    pub whitelist_suspended: bool,
    pub block_private: bool,
    pub block_yells: bool,
    pub allow_vips: bool,
    pub ignored: Vec<String>,
    pub whitelist: Vec<String>,
    pub blacklist: Vec<String>,
}

impl CommunicationPreferences {
    pub(crate) fn valid(&self) -> bool {
        [&self.ignored, &self.whitelist, &self.blacklist]
            .into_iter()
            .all(|names| {
                names.len() <= 200
                    && names
                        .iter()
                        .all(|s| !s.trim().is_empty() && s.len() <= 120 && !s.contains('\0'))
            })
    }

    /// The window's lists to save, or `None` when they are the saved ones.
    pub(crate) fn changed(&self, lists: &CommunicationLists) -> Option<Self> {
        let same =
            |saved: &[String], list: &NameList| list.iter().eq(saved.iter().map(String::as_str));
        let unchanged = self.ignore_suspended == lists.ignore_suspended
            && self.whitelist_suspended == lists.whitelist_suspended
            && self.block_private == lists.block_private
            && self.block_yells == lists.block_yells
            && self.allow_vips == lists.allow_vips
            && same(&self.ignored, &lists.ignored)
            && same(&self.whitelist, &lists.whitelist)
            && same(&self.blacklist, &lists.blacklist);
        let names = |list: &NameList| list.iter().map(str::to_owned).collect();
        (!unchanged).then(|| Self {
            ignore_suspended: lists.ignore_suspended,
            whitelist_suspended: lists.whitelist_suspended,
            block_private: lists.block_private,
            block_yells: lists.block_yells,
            allow_vips: lists.allow_vips,
            ignored: names(&lists.ignored),
            whitelist: names(&lists.whitelist),
            blacklist: names(&lists.blacklist),
        })
    }

    /// Puts the saved lists into the window; the VIP names are the server's.
    pub(crate) fn restore(&self, lists: &mut CommunicationLists) {
        *lists = CommunicationLists {
            ignore_suspended: self.ignore_suspended,
            whitelist_suspended: self.whitelist_suspended,
            block_private: self.block_private,
            block_yells: self.block_yells,
            allow_vips: self.allow_vips,
            vip_names: std::mem::take(&mut lists.vip_names),
            ..CommunicationLists::default()
        };
        for (list, names) in [
            (CommunicationList::Ignore, &self.ignored),
            (CommunicationList::Whitelist, &self.whitelist),
            (CommunicationList::Blacklist, &self.blacklist),
        ] {
            for name in names {
                lists.edit(list, name, true);
            }
        }
    }
}

impl SettingsState {
    pub fn sync_presentation(&self, link: &crate::play::PlayLink) {
        let settings = &self.preferences.console;
        let presentation = oteryn_client_ui::chat::Presentation {
            visible: settings.visible,
            mode_labels: settings.mode_labels,
            dropped: settings.dropped,
            feedback: settings.feedback,
            limit: settings.line_limit,
        };
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.chat.console.presentation = presentation;
        mailbox.chat_public.console.presentation = presentation;
        mailbox.chat_private.presentation = presentation;
    }
    pub fn queue_bar_slot(&mut self, slot: usize) -> bool {
        let Some(id) = [
            "local-spell-action-bar-spell-1",
            "local-spell-action-bar-spell-2",
            "local-spell-action-bar-spell-3",
            "local-spell-action-bar-spell-4",
        ]
        .get(slot)
        .copied() else {
            return false;
        };
        if !self.preferences.action_bar.visible {
            return false;
        }
        if self.window_actions.len() >= 32 {
            return false;
        }
        self.window_actions.push_back(id);
        true
    }
}
