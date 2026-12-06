//! Capture a command and the response markers it will need before entering the queue.
use super::{
    CyclopediaCharacterPanel, Intent, TabExtensions, items, protocol, request, request_blessings,
};
use oteryn_client_runtime::{
    character_info::PageRequest,
    cyclopedia_character::{
        CharacterTab,
        gallery::owned::Query as GalleryQuery,
        items::{self as item_wire, Location},
    },
    raw_feature::{FeatureCommand, GatedCommandResult},
};

#[derive(Debug)]
pub struct PreparedRequest {
    command: FeatureCommand,
    reply: Reply,
    target: Option<[u8; 16]>,
    extensions: TabExtensions,
    movement_speed: bool,
    limit: u8,
}

#[derive(Debug, Clone)]
enum Reply {
    Blessings {
        details: bool,
        holdings: bool,
    },
    Vocation,
    Holdings {
        inbox: bool,
        offset: u16,
        filters: Option<(String, Option<Location>)>,
        edit_generation: Option<u64>,
    },
    Character(CharacterReply),
}

#[derive(Debug, Clone)]
enum CharacterReply {
    Tab {
        page: Option<(CharacterTab, u16, u8)>,
        requested: Option<CharacterTab>,
        auxiliary: bool,
        clear_resources: bool,
    },
    Profile {
        badges: bool,
    },
    Protection,
    Gallery {
        offset: u16,
        owned: Option<GalleryQuery>,
    },
    Achievements {
        page: u32,
        refresh: bool,
    },
    KillCredits(PageRequest),
    Augments(oteryn_client_runtime::cyclopedia_character::offence::Query),
}

impl PreparedRequest {
    fn new(panel: &CyclopediaCharacterPanel, command: FeatureCommand, reply: Reply) -> Self {
        Self {
            command,
            reply,
            target: panel.target,
            extensions: panel.extensions,
            movement_speed: panel.movement_speed_selected,
            limit: panel.limit,
        }
    }

    /// Reply extensions come from the session that actually sends these captured bytes.
    pub fn bind_reply_format(&mut self, panel: &CyclopediaCharacterPanel) {
        self.extensions = panel.extensions;
        self.movement_speed = panel.movement_speed_selected;
    }

    pub fn command(&self) -> &FeatureCommand {
        &self.command
    }

    pub fn character(panel: &CyclopediaCharacterPanel, intent: Intent) -> Option<Self> {
        let mut staged = idle(panel);
        // Capture an item summary before capability 199 is published. Dispatch checks support.
        staged.selected |= intent == Intent::Items;
        let next_achievement = intent == Intent::Next && staged.tab == CharacterTab::Achievements;
        let command = if next_achievement {
            super::achievement_next_request(&mut staged)?
        } else {
            request(&mut staged, intent)?
        };
        let reply = match intent {
            Intent::OwnVocation => Reply::Vocation,
            Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious => {
                Self::holdings_reply(&staged, false, None)?
            }
            _ => Reply::Character(Self::character_reply(&staged, intent, next_achievement)?),
        };
        Some(Self::new(panel, command, reply))
    }

    fn character_reply(
        staged: &CyclopediaCharacterPanel,
        intent: Intent,
        next_achievement: bool,
    ) -> Option<CharacterReply> {
        Some(match intent {
            Intent::ProfileBadges | Intent::ProfileInspection => CharacterReply::Profile {
                badges: staged.badges_open,
            },
            Intent::Protection => CharacterReply::Protection,
            Intent::Appearances
            | Intent::GalleryNext
            | Intent::GalleryPrevious
            | Intent::GallerySource(_) => CharacterReply::Gallery {
                offset: staged.gallery.pending_offset?,
                owned: staged.gallery.pending_owned,
            },
            Intent::KillCredits(_) => CharacterReply::KillCredits(staged.kill_credits.pending?),
            Intent::SpellAugments(_) => CharacterReply::Augments(staged.augments.requested?),
            _ if staged.achievement_pending => CharacterReply::Achievements {
                page: staged.achievements.pending?,
                refresh: !next_achievement,
            },
            _ => {
                CharacterReply::Tab {
                    page: (staged.requested_tab.is_some() && !staged.auxiliary_pending)
                        .then_some((staged.tab, staged.offset, staged.limit)),
                    requested: staged.requested_tab,
                    auxiliary: staged.auxiliary_pending,
                    clear_resources: matches!(
                        intent,
                        Intent::Tab | Intent::SelectTab(_) | Intent::Badges
                    ),
                }
            }
        })
    }

    fn holdings_reply(
        staged: &CyclopediaCharacterPanel,
        inbox: bool,
        edit_generation: Option<u64>,
    ) -> Option<Reply> {
        let filters = staged.holdings_selected.then(|| {
            let (search, location) = staged.items.filter_input();
            (search.to_owned(), location)
        });
        Some(Reply::Holdings {
            inbox,
            offset: staged.items.pending_offset?,
            filters,
            edit_generation,
        })
    }

    pub fn holdings(
        panel: &CyclopediaCharacterPanel,
        search: &str,
        location: Option<Location>,
        edit_generation: Option<u64>,
    ) -> Option<Self> {
        let mut staged = idle(panel);
        let command = items::filter(&mut staged, search, location)?;
        Some(Self::new(
            panel,
            command,
            Self::holdings_reply(&staged, false, edit_generation)?,
        ))
    }

    pub fn inbox(panel: &CyclopediaCharacterPanel, intent: Intent) -> Option<Self> {
        if !matches!(
            intent,
            Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious
        ) {
            return None;
        }
        let mut staged = idle(panel);
        // Prepare paging against the Inbox's own confirmed summary.
        staged.items = std::mem::take(&mut staged.inbox_items);
        staged.items.search.clear();
        staged.items.location = None;
        let command = items::request(&mut staged, intent)?;
        Some(Self::new(
            panel,
            command,
            Self::holdings_reply(&staged, true, None)?,
        ))
    }

    pub fn blessings(panel: &CyclopediaCharacterPanel) -> Option<Self> {
        let mut staged = idle(panel);
        let command = request_blessings(&mut staged)?;
        let reply = Reply::Blessings {
            details: staged.blessings.details_pending,
            holdings: staged.blessings.holdings_selected,
        };
        Some(Self::new(panel, command, reply))
    }

    pub fn holdings_input(&self) -> Option<(&str, Option<Location>)> {
        match &self.reply {
            Reply::Holdings {
                filters: Some((search, location)),
                ..
            } => Some((search, *location)),
            _ => None,
        }
    }

    pub fn reads_blessing_holdings(&self) -> bool {
        matches!(self.reply, Reply::Blessings { holdings: true, .. })
    }

    pub fn is_item_summary(&self) -> bool {
        matches!(self.reply, Reply::Holdings { .. })
    }

    /// Encode the captured summary against the destination's completed selection.
    pub fn bind_holdings_format(&mut self, panel: &mut CyclopediaCharacterPanel) {
        let Reply::Holdings {
            inbox,
            offset,
            filters,
            ..
        } = &mut self.reply
        else {
            return;
        };
        match (panel.holdings_selected, filters.as_ref()) {
            (true, None) => {
                let query = item_wire::filtered::Query {
                    offset: *offset,
                    search: String::new(),
                    location: None,
                };
                if let Ok(payload) = query.encode() {
                    self.command.payload = payload;
                    *filters = Some((query.search, query.location));
                }
            }
            (false, Some((search, None))) if search.trim().is_empty() => {
                self.command.payload = item_wire::request(*offset);
                *filters = None;
            }
            (false, Some(_)) => {
                let summary = if *inbox {
                    &mut panel.inbox_items
                } else {
                    &mut panel.items
                };
                summary.filtered_unavailable = true;
            }
            _ => {}
        }
    }

    /// An activity destination can negotiate a different selection from the source.
    pub fn supported_by(&self, panel: &CyclopediaCharacterPanel) -> bool {
        panel.selected
            && match &self.reply {
                Reply::Vocation => panel.extensions.vocation,
                Reply::Blessings { details, holdings } => {
                    (!details || panel.blessings.details_selected)
                        && (!holdings || panel.blessings.holdings_selected)
                }
                Reply::Holdings { filters, .. } => filters.is_some() == panel.holdings_selected,
                Reply::Character(CharacterReply::Gallery { owned, .. }) => {
                    owned.is_some() == panel.gallery.owned_selected
                }
                Reply::Character(CharacterReply::KillCredits(_)) => panel.kill_credits.selected,
                Reply::Character(_) => true,
            }
    }

    pub fn apply_blessing_holdings(
        &self,
        panel: &mut CyclopediaCharacterPanel,
        result: &GatedCommandResult,
    ) {
        if self.reads_blessing_holdings() {
            protocol::apply_bound_blessing_holdings(&mut panel.blessings, result);
        }
    }

    /// Release the wire slot for a window that closed before its reply.
    pub fn retire(self, p: &mut CyclopediaCharacterPanel, statistics: Option<u64>) {
        if let Reply::Blessings { .. } = self.reply {
            p.blessings.pending = false;
            p.blessings.details_pending = false;
            return;
        }
        p.pending = false;
        if let Some(id) = statistics {
            p.own_statistics.complete_cyclopedia(id);
        }
        match self.reply {
            Reply::Holdings { inbox: true, .. } => p.inbox_items.cancel_request(),
            Reply::Holdings { inbox: false, .. } => p.items.cancel_request(),
            Reply::Character(CharacterReply::Tab { .. }) => {
                p.requested_tab = None;
                p.auxiliary_pending = false;
            }
            Reply::Character(CharacterReply::Profile { .. }) => p.profile_pending = false,
            Reply::Character(CharacterReply::Protection) => p.protection.awaiting = false,
            Reply::Character(CharacterReply::Gallery { .. }) => p.gallery.cancel_request(),
            Reply::Character(CharacterReply::Achievements { .. }) => {
                p.achievement_pending = false;
                p.achievements.pending = None;
            }
            Reply::Character(CharacterReply::KillCredits(_)) => p.kill_credits.cancel(),
            Reply::Character(CharacterReply::Augments(_)) => p.augments.requested = None,
            Reply::Vocation | Reply::Blessings { .. } => {}
        }
    }

    /// Resolve the dispatched intent using the response shape it captured.
    pub fn apply_reply(
        self,
        p: &mut CyclopediaCharacterPanel,
        statistics: Option<u64>,
        result: &GatedCommandResult,
        keep_gallery_on_refusal: bool,
    ) {
        match self.reply {
            Reply::Blessings { details, .. } => {
                protocol::apply_bound_blessings(&mut p.blessings, details, result);
            }
            Reply::Vocation => {
                if let Some(id) = statistics {
                    protocol::apply_vocation_reply(
                        p,
                        id,
                        self.extensions,
                        self.movement_speed,
                        result,
                    );
                }
            }
            Reply::Holdings {
                inbox,
                offset,
                filters,
                edit_generation,
            } => {
                p.pending = false;
                let summary = if inbox {
                    &mut p.inbox_items
                } else {
                    &mut p.items
                };
                if items::apply_reply(summary, offset, filters.is_some(), filters, result)
                    && let Some(generation) = edit_generation
                {
                    summary.confirmed_edit_generation = Some(generation);
                }
            }
            Reply::Character(reply) => match reply {
                CharacterReply::Tab {
                    page,
                    requested,
                    auxiliary,
                    ..
                } => {
                    p.pending = false;
                    p.requested_tab = None;
                    p.auxiliary_pending = false;
                    protocol::apply_tab_reply(
                        p,
                        result,
                        protocol::TabReply {
                            tab: requested,
                            auxiliary,
                            own_stats: statistics,
                            kind: self.command.kind,
                            offset: page.map(|(_, offset, _)| offset),
                            limit: self.limit,
                            extensions: self.extensions,
                            movement_speed: self.movement_speed,
                            own_profile: self.target.is_none(),
                        },
                    );
                }
                CharacterReply::Profile { .. } => {
                    protocol::apply_profile_reply(p, self.target, result);
                }
                CharacterReply::Protection => {
                    super::protection::apply_reply(p, result);
                }
                CharacterReply::Gallery { offset, owned } => {
                    super::gallery::apply_reply(p, offset, owned, result, keep_gallery_on_refusal);
                }
                CharacterReply::Achievements { page, .. } => {
                    super::achievements::apply_reply(p, page, self.target, result);
                }
                CharacterReply::KillCredits(page) => {
                    p.pending = false;
                    p.feedback = crate::combat_occurrences::apply_kill_credits_reply(
                        &mut p.kill_credits,
                        page,
                        result,
                    )
                    .err();
                }
                CharacterReply::Augments(query) => {
                    super::augments::apply_reply(p, query, result);
                }
            },
        }
    }

    pub fn mark_pending(&self, p: &mut CyclopediaCharacterPanel) {
        let reply = match self.reply.clone() {
            Reply::Blessings { details, .. } => {
                p.blessings.pending = true;
                p.blessings.details_pending = details;
                p.blessings.feedback = None;
                return;
            }
            Reply::Vocation => {
                p.pending = true;
                p.own_statistics.begin_cyclopedia(true);
                return;
            }
            reply => reply,
        };
        p.pending = true;
        p.command_kind = self.command.kind;
        p.feedback = None;
        p.augments.open = false;
        p.augments.requested = None;
        p.profile_pending = false;
        p.requested_tab = None;
        p.auxiliary_pending = false;
        match reply {
            Reply::Holdings {
                inbox,
                offset,
                filters,
                ..
            } => {
                let summary = if inbox {
                    &mut p.inbox_items
                } else {
                    &mut p.items
                };
                summary.pending_offset = Some(offset);
                summary.pending_filters = filters;
                summary.refused_request = None;
                summary.filtered_unavailable = false;
            }
            Reply::Character(reply) => reply.mark_sent(p),
            Reply::Vocation | Reply::Blessings { .. } => {}
        }
    }
}

impl CharacterReply {
    fn mark_sent(self, p: &mut CyclopediaCharacterPanel) {
        match self {
            Self::Tab {
                page,
                requested,
                auxiliary,
                clear_resources,
            } => {
                if let Some((tab, offset, limit)) = page {
                    p.tab = tab;
                    p.offset = offset;
                    p.limit = limit;
                }
                p.badges_open = false;
                p.requested_tab = requested;
                p.auxiliary_pending = auxiliary;
                p.misc_resources_due = false;
                if clear_resources {
                    p.misc_general = None;
                }
                if requested == Some(CharacterTab::GeneralStats) && p.target.is_none() {
                    p.own_statistics.begin_cyclopedia(false);
                }
            }
            Self::Profile { badges } => {
                p.tab = CharacterTab::Inspection;
                p.badges_open = badges;
                p.profile_pending = true;
            }
            Self::Protection => p.protection.awaiting = true,
            Self::Gallery { offset, owned } => {
                p.gallery.pending_offset = Some(offset);
                p.gallery.pending_owned = owned;
            }
            Self::Achievements { page, refresh } => {
                p.tab = CharacterTab::Achievements;
                p.achievement_pending = true;
                p.achievements.pending = Some(page);
                p.achievements.error = None;
                if refresh {
                    p.achievement_profile = None;
                    p.achievements.selected = true;
                    p.achievements.catalog.enabled = true;
                    p.achievements.catalog.begin();
                }
            }
            Self::KillCredits(page) => p.kill_credits.pending = Some(page),
            Self::Augments(query) => {
                p.tab = CharacterTab::Offence;
                p.misc_resources_due = false;
                p.augments.open = true;
                p.augments.query = query;
                p.augments.requested = Some(query);
                p.augments.page = None;
            }
        }
    }
}

fn idle(panel: &CyclopediaCharacterPanel) -> CyclopediaCharacterPanel {
    let mut staged = panel.clone();
    staged.pending = false;
    staged.blessings.pending = false;
    staged.kill_credits.cancel();
    staged.achievements.pending = None;
    staged.achievement_pending = false;
    staged
}
//! Capture a command and the response markers it will need before entering the queue.
use super::{
    CyclopediaCharacterPanel, Intent, TabExtensions, items, protocol, request, request_blessings,
};
use oteryn_client_runtime::{
    character_info::PageRequest,
    cyclopedia_character::{
        CharacterTab,
        gallery::owned::Query as GalleryQuery,
        items::{self as item_wire, Location},
    },
    raw_feature::{FeatureCommand, GatedCommandResult},
};

#[derive(Debug)]
pub struct PreparedRequest {
    command: FeatureCommand,
    reply: Reply,
    target: Option<[u8; 16]>,
    extensions: TabExtensions,
    movement_speed: bool,
    limit: u8,
}

#[derive(Debug, Clone)]
enum Reply {
    Blessings {
        details: bool,
        holdings: bool,
    },
    Vocation,
    Holdings {
        inbox: bool,
        offset: u16,
        filters: Option<(String, Option<Location>)>,
        edit_generation: Option<u64>,
    },
    Character(CharacterReply),
}

#[derive(Debug, Clone)]
enum CharacterReply {
    Tab {
        page: Option<(CharacterTab, u16, u8)>,
        requested: Option<CharacterTab>,
        auxiliary: bool,
        clear_resources: bool,
    },
    Profile {
        badges: bool,
    },
    Protection,
    Gallery {
        offset: u16,
        owned: Option<GalleryQuery>,
    },
    Achievements {
        page: u32,
        refresh: bool,
    },
    KillCredits(PageRequest),
    Augments(oteryn_client_runtime::cyclopedia_character::offence::Query),
}

impl PreparedRequest {
    fn new(panel: &CyclopediaCharacterPanel, command: FeatureCommand, reply: Reply) -> Self {
        Self {
            command,
            reply,
            target: panel.target,
            extensions: panel.extensions,
            movement_speed: panel.movement_speed_selected,
            limit: panel.limit,
        }
    }

    /// Reply extensions come from the session that actually sends these captured bytes.
    pub fn bind_reply_format(&mut self, panel: &CyclopediaCharacterPanel) {
        self.extensions = panel.extensions;
        self.movement_speed = panel.movement_speed_selected;
    }

    pub fn command(&self) -> &FeatureCommand {
        &self.command
    }

    pub fn character(panel: &CyclopediaCharacterPanel, intent: Intent) -> Option<Self> {
        let mut staged = idle(panel);
        let next_achievement = intent == Intent::Next && staged.tab == CharacterTab::Achievements;
        let command = if next_achievement {
            super::achievement_next_request(&mut staged)?
        } else {
            request(&mut staged, intent)?
        };
        let reply = match intent {
            Intent::OwnVocation => Reply::Vocation,
            Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious => {
                Self::holdings_reply(&staged, false, None)?
            }
            _ => Reply::Character(Self::character_reply(&staged, intent, next_achievement)?),
        };
        Some(Self::new(panel, command, reply))
    }

    fn character_reply(
        staged: &CyclopediaCharacterPanel,
        intent: Intent,
        next_achievement: bool,
    ) -> Option<CharacterReply> {
        Some(match intent {
            Intent::ProfileBadges | Intent::ProfileInspection => CharacterReply::Profile {
                badges: staged.badges_open,
            },
            Intent::Protection => CharacterReply::Protection,
            Intent::Appearances
            | Intent::GalleryNext
            | Intent::GalleryPrevious
            | Intent::GallerySource(_) => CharacterReply::Gallery {
                offset: staged.gallery.pending_offset?,
                owned: staged.gallery.pending_owned,
            },
            Intent::KillCredits(_) => CharacterReply::KillCredits(staged.kill_credits.pending?),
            Intent::SpellAugments(_) => CharacterReply::Augments(staged.augments.requested?),
            _ if staged.achievement_pending => CharacterReply::Achievements {
                page: staged.achievements.pending?,
                refresh: !next_achievement,
            },
            _ => {
                CharacterReply::Tab {
                    page: (staged.requested_tab.is_some() && !staged.auxiliary_pending)
                        .then_some((staged.tab, staged.offset, staged.limit)),
                    requested: staged.requested_tab,
                    auxiliary: staged.auxiliary_pending,
                    clear_resources: matches!(
                        intent,
                        Intent::Tab | Intent::SelectTab(_) | Intent::Badges
                    ),
                }
            }
        })
    }

    fn holdings_reply(
        staged: &CyclopediaCharacterPanel,
        inbox: bool,
        edit_generation: Option<u64>,
    ) -> Option<Reply> {
        let filters = staged.holdings_selected.then(|| {
            let (search, location) = staged.items.filter_input();
            (search.to_owned(), location)
        });
        Some(Reply::Holdings {
            inbox,
            offset: staged.items.pending_offset?,
            filters,
            edit_generation,
        })
    }

    pub fn holdings(
        panel: &CyclopediaCharacterPanel,
        search: &str,
        location: Option<Location>,
        edit_generation: Option<u64>,
    ) -> Option<Self> {
        let mut staged = idle(panel);
        let command = items::filter(&mut staged, search, location)?;
        Some(Self::new(
            panel,
            command,
            Self::holdings_reply(&staged, false, edit_generation)?,
        ))
    }

    pub fn inbox(panel: &CyclopediaCharacterPanel, intent: Intent) -> Option<Self> {
        if !matches!(
            intent,
            Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious
        ) {
            return None;
        }
        let mut staged = idle(panel);
        // Prepare paging against the Inbox's own confirmed summary.
        staged.items = std::mem::take(&mut staged.inbox_items);
        staged.items.search.clear();
        staged.items.location = None;
        let command = request(&mut staged, intent)?;
        Some(Self::new(
            panel,
            command,
            Self::holdings_reply(&staged, true, None)?,
        ))
    }

    pub fn blessings(panel: &CyclopediaCharacterPanel) -> Option<Self> {
        let mut staged = idle(panel);
        let command = request_blessings(&mut staged)?;
        let reply = Reply::Blessings {
            details: staged.blessings.details_pending,
            holdings: staged.blessings.holdings_selected,
        };
        Some(Self::new(panel, command, reply))
    }

    pub fn holdings_input(&self) -> Option<(&str, Option<Location>)> {
        match &self.reply {
            Reply::Holdings {
                filters: Some((search, location)),
                ..
            } => Some((search, *location)),
            _ => None,
        }
    }

    pub fn reads_blessing_holdings(&self) -> bool {
        matches!(self.reply, Reply::Blessings { holdings: true, .. })
    }

    pub fn is_item_summary(&self) -> bool {
        matches!(self.reply, Reply::Holdings { .. })
    }

    /// Encode the captured summary against the destination's completed selection.
    pub fn bind_holdings_format(&mut self, panel: &mut CyclopediaCharacterPanel) {
        let Reply::Holdings {
            inbox,
            offset,
            filters,
            ..
        } = &mut self.reply
        else {
            return;
        };
        match (panel.holdings_selected, filters.as_ref()) {
            (true, None) => {
                let query = item_wire::filtered::Query {
                    offset: *offset,
                    search: String::new(),
                    location: None,
                };
                if let Ok(payload) = query.encode() {
                    self.command.payload = payload;
                    *filters = Some((query.search, query.location));
                }
            }
            (false, Some((search, None))) if search.trim().is_empty() => {
                self.command.payload = item_wire::request(*offset);
                *filters = None;
            }
            (false, Some(_)) => {
                let summary = if *inbox {
                    &mut panel.inbox_items
                } else {
                    &mut panel.items
                };
                summary.filtered_unavailable = true;
            }
            _ => {}
        }
    }

    /// An activity destination can negotiate a different selection from the source.
    pub fn supported_by(&self, panel: &CyclopediaCharacterPanel) -> bool {
        panel.selected
            && match &self.reply {
                Reply::Vocation => panel.extensions.vocation,
                Reply::Blessings { details, holdings } => {
                    (!details || panel.blessings.details_selected)
                        && (!holdings || panel.blessings.holdings_selected)
                }
                Reply::Holdings { filters, .. } => filters.is_some() == panel.holdings_selected,
                Reply::Character(CharacterReply::Gallery { owned, .. }) => {
                    owned.is_some() == panel.gallery.owned_selected
                }
                Reply::Character(CharacterReply::KillCredits(_)) => panel.kill_credits.selected,
                Reply::Character(_) => true,
            }
    }

    pub fn apply_blessing_holdings(
        &self,
        panel: &mut CyclopediaCharacterPanel,
        result: &GatedCommandResult,
    ) {
        if self.reads_blessing_holdings() {
            protocol::apply_bound_blessing_holdings(&mut panel.blessings, result);
        }
    }

    /// Release the wire slot for a window that closed before its reply.
    pub fn retire(self, p: &mut CyclopediaCharacterPanel, statistics: Option<u64>) {
        if let Reply::Blessings { .. } = self.reply {
            p.blessings.pending = false;
            p.blessings.details_pending = false;
            return;
        }
        p.pending = false;
        if let Some(id) = statistics {
            p.own_statistics.complete_cyclopedia(id);
        }
        match self.reply {
            Reply::Holdings { inbox: true, .. } => p.inbox_items.cancel_request(),
            Reply::Holdings { inbox: false, .. } => p.items.cancel_request(),
            Reply::Character(CharacterReply::Tab { .. }) => {
                p.requested_tab = None;
                p.auxiliary_pending = false;
            }
            Reply::Character(CharacterReply::Profile { .. }) => p.profile_pending = false,
            Reply::Character(CharacterReply::Protection) => p.protection.awaiting = false,
            Reply::Character(CharacterReply::Gallery { .. }) => p.gallery.cancel_request(),
            Reply::Character(CharacterReply::Achievements { .. }) => {
                p.achievement_pending = false;
                p.achievements.pending = None;
            }
            Reply::Character(CharacterReply::KillCredits(_)) => p.kill_credits.cancel(),
            Reply::Character(CharacterReply::Augments(_)) => p.augments.requested = None,
            Reply::Vocation | Reply::Blessings { .. } => {}
        }
    }

    /// Resolve the dispatched intent using the response shape it captured.
    pub fn apply_reply(
        self,
        p: &mut CyclopediaCharacterPanel,
        statistics: Option<u64>,
        result: &GatedCommandResult,
        keep_gallery_on_refusal: bool,
    ) {
        match self.reply {
            Reply::Blessings { details, .. } => {
                protocol::apply_bound_blessings(&mut p.blessings, details, result);
            }
            Reply::Vocation => {
                if let Some(id) = statistics {
                    protocol::apply_vocation_reply(
                        p,
                        id,
                        self.extensions,
                        self.movement_speed,
                        result,
                    );
                }
            }
            Reply::Holdings {
                inbox,
                offset,
                filters,
                edit_generation,
            } => {
                p.pending = false;
                let summary = if inbox {
                    &mut p.inbox_items
                } else {
                    &mut p.items
                };
                if items::apply_reply(summary, offset, filters.is_some(), filters, result)
                    && let Some(generation) = edit_generation
                {
                    summary.confirmed_edit_generation = Some(generation);
                }
            }
            Reply::Character(reply) => match reply {
                CharacterReply::Tab {
                    page,
                    requested,
                    auxiliary,
                    ..
                } => {
                    p.pending = false;
                    p.requested_tab = None;
                    p.auxiliary_pending = false;
                    protocol::apply_tab_reply(
                        p,
                        result,
                        protocol::TabReply {
                            tab: requested,
                            auxiliary,
                            own_stats: statistics,
                            kind: self.command.kind,
                            offset: page.map(|(_, offset, _)| offset),
                            limit: self.limit,
                            extensions: self.extensions,
                            movement_speed: self.movement_speed,
                            own_profile: self.target.is_none(),
                        },
                    );
                }
                CharacterReply::Profile { .. } => {
                    protocol::apply_profile_reply(p, self.target, result);
                }
                CharacterReply::Protection => {
                    super::protection::apply_reply(p, result);
                }
                CharacterReply::Gallery { offset, owned } => {
                    super::gallery::apply_reply(p, offset, owned, result, keep_gallery_on_refusal);
                }
                CharacterReply::Achievements { page, .. } => {
                    super::achievements::apply_reply(p, page, self.target, result);
                }
                CharacterReply::KillCredits(page) => {
                    p.pending = false;
                    p.feedback = crate::combat_occurrences::apply_kill_credits_reply(
                        &mut p.kill_credits,
                        page,
                        result,
                    )
                    .err();
                }
                CharacterReply::Augments(query) => {
                    super::augments::apply_reply(p, query, result);
                }
            },
        }
    }

    pub fn mark_pending(&self, p: &mut CyclopediaCharacterPanel) {
        let reply = match self.reply.clone() {
            Reply::Blessings { details, .. } => {
                p.blessings.pending = true;
                p.blessings.details_pending = details;
                p.blessings.feedback = None;
                return;
            }
            Reply::Vocation => {
                p.pending = true;
                p.own_statistics.begin_cyclopedia(true);
                return;
            }
            reply => reply,
        };
        p.pending = true;
        p.command_kind = self.command.kind;
        p.feedback = None;
        p.augments.open = false;
        p.augments.requested = None;
        p.profile_pending = false;
        p.requested_tab = None;
        p.auxiliary_pending = false;
        match reply {
            Reply::Holdings {
                inbox,
                offset,
                filters,
                ..
            } => {
                let summary = if inbox {
                    &mut p.inbox_items
                } else {
                    &mut p.items
                };
                summary.pending_offset = Some(offset);
                summary.pending_filters = filters;
                summary.refused_request = None;
                summary.filtered_unavailable = false;
            }
            Reply::Character(reply) => reply.mark_sent(p),
            Reply::Vocation | Reply::Blessings { .. } => {}
        }
    }
}

impl CharacterReply {
    fn mark_sent(self, p: &mut CyclopediaCharacterPanel) {
        match self {
            Self::Tab {
                page,
                requested,
                auxiliary,
                clear_resources,
            } => {
                if let Some((tab, offset, limit)) = page {
                    p.tab = tab;
                    p.offset = offset;
                    p.limit = limit;
                }
                p.badges_open = false;
                p.requested_tab = requested;
                p.auxiliary_pending = auxiliary;
                p.misc_resources_due = false;
                if clear_resources {
                    p.misc_general = None;
                }
                if requested == Some(CharacterTab::GeneralStats) && p.target.is_none() {
                    p.own_statistics.begin_cyclopedia(false);
                }
            }
            Self::Profile { badges } => {
                p.tab = CharacterTab::Inspection;
                p.badges_open = badges;
                p.profile_pending = true;
            }
            Self::Protection => p.protection.awaiting = true,
            Self::Gallery { offset, owned } => {
                p.gallery.pending_offset = Some(offset);
                p.gallery.pending_owned = owned;
            }
            Self::Achievements { page, refresh } => {
                p.tab = CharacterTab::Achievements;
                p.achievement_pending = true;
                p.achievements.pending = Some(page);
                p.achievements.error = None;
                if refresh {
                    p.achievement_profile = None;
                    p.achievements.selected = true;
                    p.achievements.catalog.enabled = true;
                    p.achievements.catalog.begin();
                }
            }
            Self::KillCredits(page) => p.kill_credits.pending = Some(page),
            Self::Augments(query) => {
                p.tab = CharacterTab::Offence;
                p.misc_resources_due = false;
                p.augments.open = true;
                p.augments.query = query;
                p.augments.requested = Some(query);
                p.augments.page = None;
            }
        }
    }
}

fn idle(panel: &CyclopediaCharacterPanel) -> CyclopediaCharacterPanel {
    let mut staged = panel.clone();
    staged.pending = false;
    staged.blessings.pending = false;
    staged.kill_credits.cancel();
    staged.achievements.pending = None;
    staged.achievement_pending = false;
    staged
}
