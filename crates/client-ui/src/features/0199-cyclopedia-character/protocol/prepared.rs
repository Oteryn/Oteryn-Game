//! Capture a command and the response markers it will need before entering the queue.
use super::{CyclopediaCharacterPanel, Intent, items, request, request_blessings};
use oteryn_client_runtime::{
    character_info::PageRequest,
    cyclopedia_character::{CharacterTab, gallery::owned::Query as GalleryQuery, items::Location},
    raw_feature::FeatureCommand,
};

#[derive(Debug)]
pub struct PreparedRequest {
    command: FeatureCommand,
    reply: Reply,
}

#[derive(Debug)]
enum Reply {
    Blessings {
        details: bool,
        holdings: bool,
    },
    Vocation,
    Holdings {
        offset: u16,
        filters: Option<(String, Option<Location>)>,
    },
    Character(CharacterReply),
}

#[derive(Debug)]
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
                Self::holdings_reply(&staged)?
            }
            _ => Reply::Character(Self::character_reply(&staged, intent, next_achievement)?),
        };
        Some(Self { command, reply })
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

    fn holdings_reply(staged: &CyclopediaCharacterPanel) -> Option<Reply> {
        let filters = staged.holdings_selected.then(|| {
            let (search, location) = staged.items.filter_input();
            (search.to_owned(), location)
        });
        Some(Reply::Holdings {
            offset: staged.items.pending_offset?,
            filters,
        })
    }

    pub fn holdings(
        panel: &CyclopediaCharacterPanel,
        search: &str,
        location: Option<Location>,
    ) -> Option<Self> {
        let mut staged = idle(panel);
        let command = items::filter(&mut staged, search, location)?;
        Some(Self {
            command,
            reply: Self::holdings_reply(&staged)?,
        })
    }

    pub fn inbox(panel: &CyclopediaCharacterPanel, intent: Intent) -> Option<Self> {
        if !matches!(
            intent,
            Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious
        ) {
            return None;
        }
        let mut staged = idle(panel);
        staged.items.search.clear();
        staged.items.location = None;
        let command = request(&mut staged, intent)?;
        Some(Self {
            command,
            reply: Self::holdings_reply(&staged)?,
        })
    }

    pub fn blessings(panel: &CyclopediaCharacterPanel) -> Option<Self> {
        let mut staged = idle(panel);
        let command = request_blessings(&mut staged)?;
        let reply = Reply::Blessings {
            details: staged.blessings.details_pending,
            holdings: staged.blessings.holdings_selected,
        };
        Some(Self { command, reply })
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

    pub fn matches_pending_holdings(&self, panel: &CyclopediaCharacterPanel) -> bool {
        matches!(&self.reply, Reply::Holdings { offset, filters }
            if panel.items.pending_offset == Some(*offset) && panel.items.pending_filters == *filters)
    }

    pub fn reads_blessing_holdings(&self) -> bool {
        matches!(self.reply, Reply::Blessings { holdings: true, .. })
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

    pub fn into_parts(self) -> (FeatureCommand, PendingReply) {
        let reply = PendingReply {
            command_kind: self.command.kind,
            reply: self.reply,
        };
        (self.command, reply)
    }
}

pub struct PendingReply {
    command_kind: u32,
    reply: Reply,
}

impl PendingReply {
    pub fn mark_sent(self, p: &mut CyclopediaCharacterPanel) {
        let reply = match self.reply {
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
        p.command_kind = self.command_kind;
        p.feedback = None;
        p.augments.open = false;
        p.augments.requested = None;
        p.profile_pending = false;
        p.requested_tab = None;
        p.auxiliary_pending = false;
        match reply {
            Reply::Holdings { offset, filters } => {
                p.items.pending_offset = Some(offset);
                p.items.pending_filters = filters;
                p.items.refused_request = None;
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
