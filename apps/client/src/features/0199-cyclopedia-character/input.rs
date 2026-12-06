use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::cyclopedia_character::{CharacterTab, items::Location};
#[cfg(bevy_shell)]
use oteryn_client_ui::cyclopedia_character::BadgeFilter;
use oteryn_client_ui::cyclopedia_character::{Intent, PreparedRequest};
use oteryn_input_actions::NormalizedInputEvent;
use std::mem::{Discriminant, discriminant};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Vocation,
    HoldingsFilter,
    StoreInbox(Discriminant<Intent>),
    Blessings,
    HistoryPage { tab: CharacterTab, forward: bool },
    BadgeVisibility(u8),
    KillCredits(oteryn_client_ui::combat_occurrences::Page),
    SpellAugments(Discriminant<oteryn_client_ui::cyclopedia_character::AugmentIntent>),
    Character(Discriminant<Intent>),
}

impl From<Intent> for Kind {
    fn from(intent: Intent) -> Self {
        match intent {
            Intent::OwnVocation => Self::Vocation,
            Intent::HistoryPage { tab, forward, .. } => Self::HistoryPage { tab, forward },
            Intent::SetBadgeVisibility { badge, .. } => Self::BadgeVisibility(badge),
            Intent::KillCredits(page) => Self::KillCredits(page),
            Intent::SpellAugments(intent) => Self::SpellAugments(discriminant(&intent)),
            _ => Self::Character(discriminant(&intent)),
        }
    }
}

#[derive(Debug)]
pub(in crate::play) struct PendingRequest {
    kind: Kind,
    target: Option<[u8; 16]>,
    prepared: PreparedRequest,
}

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) -> bool {
    let panel = &mailbox.cyclopedia_character;
    if intent == Intent::OwnVocation {
        if !panel.extensions.vocation || !panel.selected || panel.own_vocation_id.is_some() {
            return false;
        }
        if mailbox.hud_resource.join_vocation_lookup() || panel.own_statistics.lookup_pending() {
            return true;
        }
    }
    let Some(prepared) = PreparedRequest::character(panel, intent) else {
        return false;
    };
    submit_request(mailbox, commands, intent.into(), prepared)
}

fn submit_request(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    kind: Kind,
    prepared: PreparedRequest,
) -> bool {
    let panel = &mailbox.cyclopedia_character;
    if commands.is_closed() || !prepared.supported_by(panel) {
        return false;
    }
    mailbox.cyclopedia_commands = Some(commands.downgrade());
    let entry = PendingRequest {
        kind,
        target: panel.target,
        prepared,
    };
    if panel.request_pending() || mailbox.scope_pending || mailbox.scope_initialize {
        mailbox
            .cyclopedia_requests
            .retain(|previous| previous.kind != entry.kind || previous.target != entry.target);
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
    let panel = &mut mailbox.cyclopedia_character;
    if !entry.prepared.supported_by(panel)
        || (!matches!(entry.kind, Kind::Vocation | Kind::Blessings) && entry.target != panel.target)
        || (entry.kind == Kind::Vocation && panel.own_vocation_id.is_some())
    {
        return false;
    }
    if entry.prepared.reads_blessing_holdings()
        && commands
            .send(PlayCommand::Feature(
                oteryn_client_ui::death_and_blessings::request_holdings(),
            ))
            .is_err()
    {
        return false;
    }
    let (command, reply) = entry.prepared.into_parts();
    if commands.send(PlayCommand::Feature(command)).is_err() {
        return false;
    }
    reply.mark_sent(panel);
    true
}

pub(in crate::play) fn after_reply(mailbox: &mut Mailbox) {
    if mailbox.scope_pending || mailbox.scope_initialize {
        return;
    }
    let Some(commands) = mailbox
        .cyclopedia_commands
        .as_ref()
        .and_then(|sender| sender.upgrade())
    else {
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
        let tab = panel.tab;
        #[cfg(bevy_shell)]
        if mailbox.shared_frontend && mailbox.cyclopedia_visible_tab != Some(tab) {
            return;
        }
        let follow_up = match tab {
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
        .any(|entry| entry.kind == Kind::Vocation)
}

fn submit_inbox(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, intent: Intent) {
    let panel = &mailbox.cyclopedia_character;
    if !panel.items.open {
        return;
    }
    let Some(prepared) = PreparedRequest::inbox(panel, intent) else {
        return;
    };
    // Repeated paging on the same displayed page can select the exact page already in flight.
    if matches!(intent, Intent::ItemsNext | Intent::ItemsPrevious)
        && mailbox.cyclopedia_requests.is_empty()
        && prepared.matches_pending_holdings(panel)
    {
        return;
    }
    submit_request(
        mailbox,
        commands,
        Kind::StoreInbox(discriminant(&intent)),
        prepared,
    );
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
                .retain(|entry| !matches!(entry.kind, Kind::StoreInbox(_)));
            mailbox.store_inbox_query_queued = false;
            return;
        }
        panel.items.page = None;
        mailbox.store_inbox_discard_holdings_reply = panel.items.pending_offset.is_some();
        submit_inbox(&mut mailbox, &self.commands, Intent::Items);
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
    pub fn cyclopedia_holdings_filter(&self, search: &str, location: Option<Location>) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let Some(prepared) =
            PreparedRequest::holdings(&mailbox.cyclopedia_character, search, location)
        else {
            return false;
        };
        submit_request(&mut mailbox, &self.commands, Kind::HoldingsFilter, prepared)
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_summary_request(&self, intent: Intent) {
        submit_inbox(&mut lock(&self.mailbox), &self.commands, intent);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_visible_tab(&self, tab: Option<CharacterTab>) {
        lock(&self.mailbox).cyclopedia_visible_tab = tab;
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
        if !mailbox.cyclopedia_character.blessings.pending
            && let Some(prepared) = PreparedRequest::blessings(&mailbox.cyclopedia_character)
        {
            submit_request(&mut mailbox, &self.commands, Kind::Blessings, prepared);
        }
    }
}

#[cfg(bevy_shell)]
fn holdings_input(mailbox: &Mailbox) -> (String, Option<Location>) {
    let items = &mailbox.cyclopedia_character.items;
    if let Some((search, location)) = mailbox
        .cyclopedia_requests
        .iter()
        .rev()
        .filter(|entry| entry.kind == Kind::HoldingsFilter)
        .find_map(|entry| entry.prepared.holdings_input())
    {
        return (search.to_owned(), location);
    }
    let (search, location) = items.filter_input();
    (search.to_owned(), location)
}
