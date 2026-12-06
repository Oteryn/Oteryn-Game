use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::cyclopedia_character::{
    CharacterTab,
    items::{Location, filtered},
};
#[cfg(bevy_shell)]
use oteryn_client_ui::cyclopedia_character::BadgeFilter;
use oteryn_client_ui::cyclopedia_character::{Intent, request, request_blessings};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, PartialEq, Eq)]
enum Scope {
    Vocation,
    Holdings,
    Blessings,
    Gallery,
    BadgeVisibility(u8),
    Protection,
    KillCredits,
    SpellAugments,
    Character,
}

#[derive(Debug)]
enum Request {
    Character(Intent),
    Holdings {
        search: String,
        location: Option<Location>,
    },
    StoreInbox,
    Blessings,
}

impl Request {
    fn scope(&self) -> Scope {
        match self {
            Self::Character(Intent::OwnVocation) => Scope::Vocation,
            Self::Holdings { .. }
            | Self::StoreInbox
            | Self::Character(Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious) => {
                Scope::Holdings
            }
            Self::Blessings => Scope::Blessings,
            Self::Character(
                Intent::Appearances
                | Intent::GalleryNext
                | Intent::GalleryPrevious
                | Intent::GallerySource(_),
            ) => Scope::Gallery,
            Self::Character(Intent::SetBadgeVisibility { badge, .. }) => {
                Scope::BadgeVisibility(*badge)
            }
            Self::Character(Intent::Protection) => Scope::Protection,
            Self::Character(Intent::KillCredits(_)) => Scope::KillCredits,
            Self::Character(Intent::SpellAugments(_)) => Scope::SpellAugments,
            Self::Character(_) => Scope::Character,
        }
    }
}

#[derive(Debug)]
pub(in crate::play) struct PendingRequest {
    request: Request,
    target: Option<[u8; 16]>,
    tab: CharacterTab,
}

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) -> bool {
    if intent == Intent::OwnVocation {
        let panel = &mailbox.cyclopedia_character;
        if !panel.extensions.vocation || !panel.selected {
            return false;
        }
        // An identical lookup already has a reply on the way, including from the HUD.
        if panel.own_vocation_id.is_some()
            || panel.own_statistics.lookup_pending()
            || mailbox.hud_resource.statistics_pending()
        {
            return true;
        }
    }
    submit_request(mailbox, commands, Request::Character(intent))
}

fn submit_request(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    request: Request,
) -> bool {
    let panel = &mailbox.cyclopedia_character;
    if commands.is_closed() || !panel.selected {
        return false;
    }
    let entry = PendingRequest {
        request,
        target: panel.target,
        tab: panel.tab,
    };
    if panel.request_pending() {
        let scope = entry.request.scope();
        mailbox
            .cyclopedia_requests
            .retain(|pending| pending.request.scope() != scope);
        mailbox.cyclopedia_requests.push_back(entry);
        true
    } else {
        dispatch(mailbox, commands, entry)
    }
}

fn dispatch(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    entry: PendingRequest,
) -> bool {
    let current = &mailbox.cyclopedia_character;
    if commands.is_closed() || !current.selected {
        return false;
    }
    let scope = entry.request.scope();
    if !matches!(scope, Scope::Vocation | Scope::Blessings) && entry.target != current.target {
        return false;
    }
    if scope == Scope::Vocation && current.own_vocation_id.is_some() {
        return true;
    }

    // Publish pending markers and clear the previous response status only after send succeeds.
    let mut panel = current.clone();
    let command = match entry.request {
        Request::Blessings => request_blessings(&mut panel),
        Request::Holdings { search, location } => {
            oteryn_client_ui::cyclopedia_character::holdings_filter(&mut panel, &search, location)
        }
        Request::StoreInbox => {
            if !panel.items.open {
                return false;
            }
            if panel.holdings_selected {
                oteryn_client_ui::cyclopedia_character::holdings_filter(&mut panel, "", None)
            } else {
                request(&mut panel, Intent::Items)
            }
        }
        Request::Character(intent) => {
            if matches!(intent, Intent::Tab | Intent::Next | Intent::Previous) {
                panel.tab = entry.tab;
            }
            if intent == Intent::Next && panel.tab == CharacterTab::Achievements {
                oteryn_client_ui::cyclopedia_character::achievement_next_request(&mut panel)
            } else {
                request(&mut panel, intent)
            }
        }
    };
    let Some(command) = command else {
        return false;
    };
    if scope == Scope::Blessings
        && panel.blessings.holdings_selected
        && commands
            .send(PlayCommand::Feature(
                oteryn_client_ui::death_and_blessings::request_holdings(),
            ))
            .is_err()
    {
        return false;
    }
    if commands.send(PlayCommand::Feature(command)).is_err() {
        return false;
    }
    mailbox.cyclopedia_character = panel;
    true
}

pub(in crate::play) fn after_reply(mailbox: &mut Mailbox) {
    let Some(commands) = mailbox
        .cyclopedia_commands
        .as_ref()
        .and_then(|sender| sender.upgrade())
    else {
        mailbox.cyclopedia_requests.clear();
        return;
    };
    while !mailbox.cyclopedia_character.request_pending() {
        let Some(entry) = mailbox.cyclopedia_requests.pop_front() else {
            break;
        };
        dispatch(mailbox, &commands, entry);
    }

    let panel = &mailbox.cyclopedia_character;
    if panel.open && !panel.request_pending() {
        let follow_up = match panel.tab {
            CharacterTab::Misc if panel.misc_resources_due => Some(Intent::MiscResources),
            CharacterTab::Achievements
                if panel.achievements.catalog.collecting
                    && panel.achievements.has_next()
                    && panel.achievements.error.is_none() =>
            {
                Some(Intent::Next)
            }
            _ => None,
        };
        if let Some(intent) = follow_up {
            submit(mailbox, &commands, intent);
        }
    }
}

#[cfg(bevy_shell)]
pub(in crate::play) fn vocation_queued(mailbox: &Mailbox) -> bool {
    mailbox
        .cyclopedia_requests
        .iter()
        .any(|entry| entry.request.scope() == Scope::Vocation)
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_badge_filter(&self, filter: BadgeFilter) {
        lock(&self.mailbox).cyclopedia_character.badge_filter = filter;
    }

    /// True when the intent was sent, queued, or covered by a matching request.
    pub fn cyclopedia_character_request(&self, intent: Intent) -> bool {
        let mut mailbox = lock(&self.mailbox);
        submit(&mut mailbox, &self.commands, intent)
    }
    pub fn cyclopedia_character_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::cyclopedia_character::blessings_key(events) {
            lock(&self.mailbox).cyclopedia_character.blessings.open = true;
            self.blessings_request();
            return true;
        }
        if !oteryn_client_ui::cyclopedia_character::open_key(events) {
            return false;
        }
        lock(&self.mailbox).cyclopedia_character.open = true;
        true
    }
    /// Open the remote custody summary and request the buyer's Store claim entries.
    pub fn store_inbox_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.cyclopedia_character;
        panel.items.open = open;
        if !open {
            mailbox
                .cyclopedia_requests
                .retain(|entry| !matches!(entry.request, Request::StoreInbox));
            mailbox.store_inbox_query_queued = false;
            return;
        }
        panel.items.page = None;
        mailbox.store_inbox_discard_holdings_reply = panel.items.pending_offset.is_some();
        submit_request(&mut mailbox, &self.commands, Request::StoreInbox);
        mailbox.store.inbox = Default::default();
        mailbox.store.inbox_page_cursor = None;
        self.store_inbox_refresh_locked(&mut mailbox);
    }

    pub(in crate::play) fn pump_store_inbox_refresh(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.store_inbox_query_queued && !mailbox.store.pending {
            mailbox.store_inbox_query_queued = false;
            if mailbox.cyclopedia_character.items.open {
                self.store_inbox_refresh_locked(&mut mailbox);
            }
        }
    }
}

impl PlayLink {
    pub fn cyclopedia_holdings_filter(
        &self,
        search: &str,
        location: Option<Location>,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.cyclopedia_character.holdings_selected
            || mailbox.cyclopedia_character.target.is_some()
            || search.len() > filtered::MAX_SEARCH_BYTES
            || (filtered::Query {
                offset: 0,
                search: search.trim().into(),
                location,
            })
            .encode()
            .is_err()
        {
            return false;
        }
        submit_request(
            &mut mailbox,
            &self.commands,
            Request::Holdings {
                search: search.into(),
                location,
            },
        )
    }

    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_character_with_holdings_input(
        &self,
    ) -> (
        oteryn_client_ui::cyclopedia_character::CyclopediaCharacterPanel,
        (String, Option<Location>),
    ) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.cyclopedia_character.clone(),
            holdings_input(&mailbox),
        )
    }

    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_holdings_input(&self) -> (String, Option<Location>) {
        holdings_input(&lock(&self.mailbox))
    }

    pub fn blessings_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.cyclopedia_character.blessings.pending {
            submit_request(&mut mailbox, &self.commands, Request::Blessings);
        }
    }
}

#[cfg(bevy_shell)]
fn holdings_input(mailbox: &Mailbox) -> (String, Option<Location>) {
    let items = &mailbox.cyclopedia_character.items;
    if let Some(input) = mailbox
        .cyclopedia_requests
        .iter()
        .find_map(|entry| match &entry.request {
            Request::Holdings { search, location } => Some((search.clone(), *location)),
            Request::StoreInbox => Some((String::new(), None)),
            _ => None,
        })
    {
        return input;
    }
    let (search, location) = items.filter_input();
    (search.to_owned(), location)
}
