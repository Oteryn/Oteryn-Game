use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::cyclopedia_character::{
    CharacterTab,
    achievements::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1 as ACHIEVEMENT_FILTER_CAPABILITY,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER as ACHIEVEMENT_FILTER_COMMAND,
    },
    items::Location,
};
#[cfg(bevy_shell)]
use oteryn_client_ui::cyclopedia_character::{BadgeFilter, FeedbackTab};
use oteryn_client_ui::cyclopedia_character::{CyclopediaCharacterPanel, Intent, PreparedRequest};
use oteryn_input_actions::NormalizedInputEvent;
use std::mem::{Discriminant, discriminant};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Vocation,
    HoldingsFilter,
    FilteredAchievements,
    LegacyAchievements,
    StoreInbox(Discriminant<Intent>),
    Blessings,
    HistoryPage {
        tab: CharacterTab,
        forward: bool,
    },
    BadgeVisibility(u8),
    KillCredits(oteryn_client_ui::combat_occurrences::Page),
    SpellAugments(Discriminant<oteryn_client_ui::cyclopedia_character::AugmentIntent>),
    #[cfg(bevy_shell)]
    OutfitGalleryPage(Discriminant<Intent>),
    Character(Discriminant<Intent>),
}

impl Kind {
    fn for_request(prepared: &PreparedRequest, fallback: Self) -> Self {
        if prepared.command().kind == ACHIEVEMENT_FILTER_COMMAND {
            Self::FilteredAchievements
        } else if prepared.is_legacy_achievement_read() {
            Self::LegacyAchievements
        } else {
            fallback
        }
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum Window {
    Character,
    Inbox,
    Blessings,
    #[cfg(bevy_shell)]
    Outfit,
    #[cfg(bevy_shell)]
    Catalogue,
    #[cfg(bevy_shell)]
    Market,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) struct Opening {
    pub(super) window: Window,
    id: u64,
}

#[derive(Debug, Default)]
pub(in crate::play) struct Openings([u64; 6]);

impl Openings {
    pub(in crate::play) fn begin(&mut self, window: Window) {
        let id = &mut self.0[window as usize];
        *id = id.wrapping_add(1);
    }
}

impl Window {
    pub(in crate::play) fn opening(self, mailbox: &Mailbox) -> Option<Opening> {
        let open = match self {
            Self::Character => mailbox.cyclopedia_character.open,
            Self::Inbox => mailbox.cyclopedia_character.inbox_items.open,
            Self::Blessings => mailbox.cyclopedia_character.blessings.open,
            #[cfg(bevy_shell)]
            Self::Outfit => mailbox.properties.appearance.open,
            #[cfg(bevy_shell)]
            Self::Catalogue => mailbox.discovery.inspection.catalogue_open,
            #[cfg(bevy_shell)]
            Self::Market => mailbox.market.open,
        };
        open.then_some(Opening {
            window: self,
            id: mailbox.cyclopedia_openings.0[self as usize],
        })
    }
}

impl Opening {
    pub(in crate::play) fn is_current(self, mailbox: &Mailbox) -> bool {
        self.window.opening(mailbox) == Some(self)
    }
}

#[derive(Debug)]
pub(in crate::play) struct PendingRequest<P = QueuedRequest> {
    pub(super) context: RequestContext,
    pub(super) prepared: P,
}

#[derive(Debug)]
pub(super) struct RequestContext {
    pub(super) kind: Kind,
    target: Option<[u8; 16]>,
    pub(super) opening: Option<Opening>,
    #[cfg(bevy_shell)]
    pub(super) feedback_tab: Option<FeedbackTab>,
    #[cfg(bevy_shell)]
    is_gallery: bool,
}

#[derive(Debug)]
pub(in crate::play) enum QueuedRequest {
    Captured(PreparedRequest),
    AchievementRefresh(Intent),
}

impl QueuedRequest {
    fn captured(&self) -> Option<&PreparedRequest> {
        match self {
            Self::Captured(prepared) => Some(prepared),
            Self::AchievementRefresh(_) => None,
        }
    }
}

impl RequestContext {
    pub(super) fn is_current(&self, mailbox: &Mailbox) -> bool {
        self.target == mailbox.cyclopedia_character.target
            && self
                .opening
                .is_none_or(|opening| opening.is_current(mailbox))
    }

    pub(super) fn uses_window_queue(&self) -> bool {
        self.opening.is_some_and(|opening| match opening.window {
            Window::Character | Window::Inbox => true,
            #[cfg(bevy_shell)]
            Window::Outfit => self.is_gallery,
            _ => false,
        })
    }

    #[cfg(bevy_shell)]
    fn resets_outfit_gallery(&self) -> bool {
        self.opening
            .is_some_and(|opening| opening.window == Window::Outfit)
            && !matches!(self.kind, Kind::OutfitGalleryPage(_))
            && self.is_gallery
    }

    pub(super) fn supersedes(&self, previous: &Self) -> bool {
        if self.target != previous.target || self.opening != previous.opening {
            return false;
        }
        #[cfg(bevy_shell)]
        if self.resets_outfit_gallery() && previous.is_gallery {
            return true;
        }
        self.kind == previous.kind
    }
}

#[derive(Debug)]
pub(in crate::play) struct ActiveRequest {
    pub(super) id: u64,
    pub(super) entry: PendingRequest<PreparedRequest>,
    pub(super) statistics: Option<u64>,
    pub(super) started: bool,
    pub(super) holdings_started: bool,
}

impl ActiveRequest {
    fn matches_page(&self, opening: Opening, prepared: &PreparedRequest) -> bool {
        self.entry.context.opening == Some(opening)
            && self.entry.prepared.command() == prepared.command()
    }
}

#[derive(Clone, Copy)]
pub(in crate::play) enum ReplyFor {
    Primary(u64),
    BlessingHoldings(u64),
}

pub(in crate::play) fn is_cyclopedia_command(
    command: &oteryn_client_runtime::raw_feature::FeatureCommand,
) -> bool {
    use oteryn_session::death_protection::{
        COMMAND_TYPE_DEATH_OCCURRENCE, COMMAND_TYPE_DEATH_REPORT_QUERY,
    };
    match command.capability {
        199 | ACHIEVEMENT_FILTER_CAPABILITY => true,
        584 => command.kind != COMMAND_TYPE_DEATH_REPORT_QUERY,
        595 => command.kind != COMMAND_TYPE_DEATH_OCCURRENCE,
        _ => false,
    }
}

pub(in crate::play) fn retire_scope(mailbox: &mut Mailbox) {
    let Some(active) = mailbox.cyclopedia_active.take() else {
        return;
    };
    let entry = active.entry;
    let replay = if entry.context.uses_window_queue() {
        if entry
            .context
            .opening
            .is_some_and(|opening| !opening.is_current(mailbox))
            || mailbox
                .cyclopedia_requests
                .iter()
                .any(|queued| queued.context.supersedes(&entry.context))
        {
            return;
        }
        // A handoff interrupts the read. Retain its captured input while the opening lives.
        !active.started || !matches!(entry.context.kind, Kind::BadgeVisibility(_))
    } else {
        !active.started || entry.context.kind == Kind::Vocation
    };
    if replay {
        mailbox.cyclopedia_requests.push_front(PendingRequest {
            context: entry.context,
            prepared: QueuedRequest::Captured(entry.prepared),
        });
    }
}

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) -> bool {
    submit_from(mailbox, commands, intent, Window::Character)
}

fn submit_from(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
    window: Window,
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
    // The Journal's lookup supplies actor state and can finish after the Journal closes.
    let opening = if intent == Intent::OwnVocation {
        None
    } else {
        window.opening(mailbox)
    };
    if mailbox.scope_initialize
        && window == Window::Character
        && matches!(
            intent,
            Intent::Achievements | Intent::SelectTab(CharacterTab::Achievements)
        )
    {
        return enqueue_request(
            mailbox,
            commands,
            Kind::FilteredAchievements,
            opening,
            QueuedRequest::AchievementRefresh(intent),
        );
    }
    let Some(prepared) = PreparedRequest::character(panel, intent) else {
        return false;
    };
    submit_request(mailbox, commands, intent.into(), opening, prepared)
}

fn submit_request(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    kind: Kind,
    opening: Option<Opening>,
    prepared: PreparedRequest,
) -> bool {
    enqueue_request(
        mailbox,
        commands,
        Kind::for_request(&prepared, kind),
        opening,
        QueuedRequest::Captured(prepared),
    )
}

fn enqueue_request(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    kind: Kind,
    opening: Option<Opening>,
    prepared: QueuedRequest,
) -> bool {
    let panel = &mailbox.cyclopedia_character;
    let entry = PendingRequest {
        context: RequestContext {
            kind,
            target: panel.target,
            opening,
            #[cfg(bevy_shell)]
            feedback_tab: opening
                .filter(|opening| opening.window == Window::Character)
                .and(mailbox.cyclopedia_visible_tab),
            #[cfg(bevy_shell)]
            is_gallery: prepared
                .captured()
                .is_some_and(|prepared| prepared.gallery_query().is_some()),
        },
        prepared,
    };
    // After presentation the opening survives, but its destination capabilities have not
    // been published. Dispatch checks the captured format and character once they are known.
    let awaiting_achievement_format = mailbox.scope_initialize
        && entry.context.kind == Kind::FilteredAchievements
        && entry.context.uses_window_queue();
    if commands.is_closed()
        || entry.prepared.captured().is_some_and(|prepared| {
            !(awaiting_achievement_format
                || (entry.context.uses_window_queue() && prepared.is_item_summary()))
                && !prepared.supported_by(panel)
        })
    {
        return false;
    }
    mailbox.cyclopedia_commands = Some(commands.downgrade());
    let achievement = matches!(
        entry.context.kind,
        Kind::FilteredAchievements | Kind::LegacyAchievements
    );
    if (entry.context.uses_window_queue()
        && (!achievement || !mailbox.cyclopedia_requests.is_empty()))
        || mailbox.cyclopedia_active.is_some()
        || mailbox.scope_pending
        || mailbox.scope_initialize
        || mailbox.activity_reset_commands
    {
        mailbox
            .cyclopedia_requests
            .retain(|previous| !entry.context.supersedes(&previous.context));
        // The active read can also satisfy the latest selection after intervening queued reads.
        if matches!(
            entry.context.kind,
            Kind::FilteredAchievements | Kind::LegacyAchievements
        ) && mailbox.cyclopedia_active.as_ref().is_some_and(|active| {
                entry.context.supersedes(&active.entry.context)
                    && active.entry.prepared.supported_by(panel)
                    && entry.prepared.captured().is_some_and(|prepared| {
                        prepared.command() == active.entry.prepared.command()
                    })
            })
        {
            return true;
        }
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
    if entry
        .context
        .opening
        .is_some_and(|opening| !opening.is_current(mailbox))
    {
        return false;
    }
    let panel = &mut mailbox.cyclopedia_character;
    let (kind, prepared) = match entry.prepared {
        QueuedRequest::Captured(prepared) => (entry.context.kind, prepared),
        QueuedRequest::AchievementRefresh(intent) if entry.context.target == panel.target => {
            let Some(prepared) = PreparedRequest::character(panel, intent) else {
                return false;
            };
            let kind = Kind::for_request(&prepared, intent.into());
            (kind, prepared)
        }
        QueuedRequest::AchievementRefresh(_) => return false,
    };
    let mut entry = PendingRequest {
        context: RequestContext {
            kind,
            ..entry.context
        },
        prepared,
    };
    let window_request = entry.context.uses_window_queue();
    if window_request && entry.context.target == panel.target {
        entry.prepared.bind_holdings_format(panel);
    }
    if entry.context.opening.is_some()
        && entry.context.target == panel.target
        && !entry.prepared.bind_gallery_format(panel)
    {
        let message = "Appearance source filtering is unavailable in this session.";
        panel.feedback = Some(message);
        #[cfg(bevy_shell)]
        {
            panel.feedback_tab = entry.context.feedback_tab;
            if entry.context.feedback_tab.is_none() {
                use crate::play::feature_local_text_messages::view::NoticeKind;
                mailbox.window_notice(NoticeKind::System, message.into());
            }
        }
        return false;
    }
    if !entry.prepared.supported_by(panel)
        || (!matches!(entry.context.kind, Kind::Vocation | Kind::Blessings)
            && entry.context.target != panel.target)
        || (entry.context.kind == Kind::Vocation && panel.own_vocation_id.is_some())
    {
        return false;
    }
    if matches!(
        entry.context.kind,
        Kind::FilteredAchievements | Kind::LegacyAchievements
    ) {
        use crate::play::mailbox::logout::ExchangeKind;
        return mailbox
            .register_exchange(
                commands,
                super::protocol::character_achievement_exchange(entry, ExchangeKind::Read),
            )
            .is_some();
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
    if commands
        .send(PlayCommand::Feature(entry.prepared.command().clone()))
        .is_err()
    {
        return false;
    }
    entry.prepared.mark_pending(panel);
    let statistics = panel.own_statistics.pending_id();
    if statistics.is_some() {
        mailbox.hud_resource.clear_vocation_refusal();
    }
    mailbox.cyclopedia_request_id = mailbox.cyclopedia_request_id.wrapping_add(1);
    mailbox.cyclopedia_active = Some(ActiveRequest {
        id: mailbox.cyclopedia_request_id,
        statistics,
        entry,
        started: false,
        holdings_started: false,
    });
    true
}

pub(in crate::play) fn drain_cyclopedia_intents(mailbox: &mut Mailbox) {
    if mailbox.scope_pending || mailbox.scope_initialize || mailbox.activity_reset_commands {
        return;
    }
    let Some(commands) = mailbox
        .cyclopedia_commands
        .as_ref()
        .and_then(|sender| sender.upgrade())
    else {
        return;
    };
    crate::play::resource_hud::replay_stamina(mailbox, &commands);
    let mut follow_up_checked = false;
    while mailbox.cyclopedia_active.is_none() {
        if let Some(entry) = mailbox.cyclopedia_requests.pop_front() {
            dispatch(mailbox, &commands, entry);
            continue;
        }
        if std::mem::replace(&mut follow_up_checked, true) {
            break;
        }
        let Some(intent) = reply_follow_up(mailbox) else {
            break;
        };
        submit(mailbox, &commands, intent);
    }
}

pub(super) fn reply_follow_up(mailbox: &Mailbox) -> Option<Intent> {
    let panel = &mailbox.cyclopedia_character;
    let tab = panel.tab;
    if !panel.open {
        return None;
    }
    #[cfg(bevy_shell)]
    if mailbox.shared_frontend
        && mailbox.cyclopedia_visible_tab != Some(FeedbackTab::Character(tab))
    {
        return None;
    }
    match tab {
        CharacterTab::Misc if panel.misc_resources_due => Some(Intent::MiscResources),
        CharacterTab::Achievements
            if panel.achievement_completion.is_none()
                && panel.achievements.catalog.collecting
                && panel.achievements.has_next()
                && panel.achievements.error.is_none() =>
        {
            Some(Intent::Next)
        }
        _ => None,
    }
}

#[cfg(bevy_shell)]
pub(in crate::play) fn vocation_queued(mailbox: &Mailbox) -> bool {
    mailbox
        .cyclopedia_requests
        .iter()
        .any(|entry| entry.context.kind == Kind::Vocation)
}

fn submit_inbox(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
    displayed: Option<&CyclopediaCharacterPanel>,
) {
    let panel = &mailbox.cyclopedia_character;
    let Some(opening) = Window::Inbox.opening(mailbox) else {
        return;
    };
    if panel.target.is_some() {
        return;
    }
    let Some(prepared) = PreparedRequest::inbox(displayed.unwrap_or(panel), intent) else {
        return;
    };
    // Repeated paging on the same displayed page can select the exact page already in flight.
    if matches!(intent, Intent::ItemsNext | Intent::ItemsPrevious)
        && mailbox
            .cyclopedia_active
            .as_ref()
            .is_some_and(|active| active.matches_page(opening, &prepared))
    {
        return;
    }
    submit_request(
        mailbox,
        commands,
        Kind::StoreInbox(discriminant(&intent)),
        Some(opening),
        prepared,
    );
}

pub(in crate::play) fn refresh_inbox_summary_after_claim(mailbox: &mut Mailbox) {
    let Some(opening) = Window::Inbox.opening(mailbox) else {
        return;
    };
    let panel = &mailbox.cyclopedia_character;
    if !panel.selected || panel.target.is_some() {
        return;
    }
    // A queued read for this opening will already run after the claim receipt.
    if mailbox
        .cyclopedia_requests
        .iter()
        .any(|entry| entry.context.opening == Some(opening) && entry.context.target == panel.target)
    {
        return;
    }
    let summary = &panel.inbox_items;
    let pending_offset = mailbox
        .cyclopedia_active
        .as_ref()
        .filter(|active| active.entry.context.opening == Some(opening))
        .and(summary.pending_offset);
    let offset = pending_offset
        .or_else(|| summary.page.as_ref().map(|page| page.offset))
        .unwrap_or(0);
    if let Some(commands) = mailbox
        .cyclopedia_commands
        .as_ref()
        .and_then(|sender| sender.upgrade())
        && let Some(prepared) = PreparedRequest::refresh_inbox_page(panel, offset)
    {
        submit_request(
            mailbox,
            &commands,
            Kind::StoreInbox(discriminant(&Intent::Items)),
            Some(opening),
            prepared,
        );
    }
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
    #[cfg(bevy_shell)]
    pub(crate) fn outfit_gallery_request(&self, intent: Intent) {
        submit_from(
            &mut lock(&self.mailbox),
            &self.commands,
            intent,
            Window::Outfit,
        );
    }

    #[cfg(bevy_shell)]
    pub(crate) fn outfit_gallery(
        &self,
    ) -> (oteryn_client_ui::cyclopedia_character::Gallery, Option<u64>) {
        let mailbox = lock(&self.mailbox);
        let opening = Window::Outfit.opening(&mailbox).map(|opening| opening.id);
        (mailbox.cyclopedia_character.gallery.clone(), opening)
    }

    #[cfg(bevy_shell)]
    pub(crate) fn outfit_gallery_page(
        &self,
        displayed_opening: u64,
        displayed: &oteryn_client_ui::cyclopedia_character::Gallery,
        intent: Intent,
    ) {
        use oteryn_client_runtime::cyclopedia_character::gallery::PAGE_SIZE;

        let mut mailbox = lock(&self.mailbox);
        let live = &mailbox.cyclopedia_character;
        let Some(opening) = Window::Outfit.opening(&mailbox) else {
            return;
        };
        let Some(page) = displayed.page.as_ref() else {
            return;
        };
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || opening.id != displayed_opening
            || live.gallery.owned_selected != displayed.owned_selected
            || live.gallery.outfit_source != displayed.outfit_source
            || live
                .gallery
                .page
                .as_ref()
                .is_none_or(|current| current.offset != page.offset)
            || (intent == Intent::GalleryNext
                && usize::from(page.offset) + PAGE_SIZE >= usize::from(page.total))
        {
            return;
        }
        let Some(prepared) = PreparedRequest::character(live, intent) else {
            return;
        };
        if mailbox.cyclopedia_active.as_ref().is_some_and(|active| {
            active.entry.context.opening == Some(opening)
                && active.entry.prepared.command() == prepared.command()
        }) {
            return;
        }
        submit_request(
            &mut mailbox,
            &self.commands,
            Kind::OutfitGalleryPage(discriminant(&intent)),
            Some(opening),
            prepared,
        );
    }

    #[cfg(bevy_shell)]
    pub(crate) fn catalogue_character_request(&self, intent: Intent) -> bool {
        submit_from(
            &mut lock(&self.mailbox),
            &self.commands,
            intent,
            Window::Catalogue,
        )
    }

    #[cfg(bevy_shell)]
    pub(crate) fn market_character_request(&self, intent: Intent) -> bool {
        submit_from(
            &mut lock(&self.mailbox),
            &self.commands,
            intent,
            Window::Market,
        )
    }

    pub(crate) fn blessings_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        if open && !mailbox.cyclopedia_character.blessings.open {
            mailbox.cyclopedia_openings.begin(Window::Blessings);
        }
        mailbox.cyclopedia_character.blessings.open = open;
    }

    pub fn cyclopedia_character_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::cyclopedia_character::blessings_key(events) {
            self.blessings_set_open(true);
            self.blessings_request();
            return true;
        }
        if !oteryn_client_ui::cyclopedia_character::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.cyclopedia_character.open {
            mailbox.cyclopedia_openings.begin(Window::Character);
            mailbox.cyclopedia_character.open = true;
        }
        true
    }
    /// Open the remote custody summary and request the buyer's Store claim entries.
    pub fn store_inbox_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        if open && !mailbox.cyclopedia_character.inbox_items.open {
            mailbox.cyclopedia_openings.begin(Window::Inbox);
        }
        let panel = &mut mailbox.cyclopedia_character;
        panel.inbox_items.open = open;
        if !open {
            mailbox
                .cyclopedia_requests
                .retain(|entry| !matches!(entry.context.kind, Kind::StoreInbox(_)));
            mailbox.store_inbox_query_queued = false;
            return;
        }
        panel.inbox_items.page = None;
        panel.inbox_items.refused_request = None;
        panel.inbox_items.filtered_unavailable = false;
        submit_inbox(&mut mailbox, &self.commands, Intent::Items, None);
        #[cfg(bevy_shell)]
        {
            mailbox.store_inbox_list_revision = mailbox.store_inbox_list_revision.wrapping_add(1);
        }
        mailbox.store.inbox = Default::default();
        mailbox.store.inbox_page_cursor = None;
        self.store_inbox_refresh_locked(&mut mailbox);
    }

    pub(in crate::play) fn pump_store_inbox_refresh(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.store_inbox_query_queued
            && mailbox.store.selected
            && !mailbox.store.pending
            && !mailbox.scope_pending
            && !mailbox.scope_initialize
            && !mailbox.activity_reset_commands
        {
            mailbox.store_inbox_query_queued = false;
            if mailbox.cyclopedia_character.inbox_items.open {
                self.store_inbox_refresh_locked(&mut mailbox);
            }
        }
    }
}

impl PlayLink {
    pub fn cyclopedia_holdings_filter(&self, search: &str, location: Option<Location>) -> bool {
        self.submit_holdings(search, location, None)
    }

    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_submit_holdings(
        &self,
        search: &str,
        location: Option<Location>,
        edit_generation: u64,
    ) -> bool {
        self.submit_holdings(search, location, Some(edit_generation))
    }

    fn submit_holdings(
        &self,
        search: &str,
        location: Option<Location>,
        edit_generation: Option<u64>,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let opening = Window::Character.opening(&mailbox);
        let Some(prepared) = PreparedRequest::holdings(
            &mailbox.cyclopedia_character,
            search,
            location,
            edit_generation,
        ) else {
            return false;
        };
        submit_request(
            &mut mailbox,
            &self.commands,
            Kind::HoldingsFilter,
            opening,
            prepared,
        )
    }

    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_page_request(
        &self,
        intent: Intent,
        displayed: &CyclopediaCharacterPanel,
    ) {
        use oteryn_client_ui::{combat_occurrences::Page, cyclopedia_character::AugmentIntent};

        let mut mailbox = lock(&self.mailbox);
        if displayed.target != mailbox.cyclopedia_character.target {
            return;
        }
        let Some(opening) = Window::Character.opening(&mailbox) else {
            return;
        };
        if matches!(intent, Intent::ItemsNext | Intent::ItemsPrevious) {
            let (search, location) = holdings_input(&mailbox);
            if search != displayed.items.search || location != displayed.items.location {
                return;
            }
        }
        if matches!(intent, Intent::GalleryNext | Intent::GalleryPrevious) {
            let source = mailbox
                .cyclopedia_requests
                .iter()
                .rev()
                .filter(|entry| entry.context.opening == Some(opening))
                .filter_map(|entry| entry.prepared.captured())
                .chain(
                    mailbox
                        .cyclopedia_active
                        .iter()
                        .filter(|active| active.entry.context.opening == Some(opening))
                        .map(|active| &active.entry.prepared),
                )
                .find_map(PreparedRequest::gallery_query)
                .map_or(
                    mailbox.cyclopedia_character.gallery.outfit_source,
                    |query| query.outfit_source,
                );
            if source != displayed.gallery.outfit_source {
                return;
            }
        }
        let Some(prepared) = PreparedRequest::character(displayed, intent) else {
            return;
        };
        if matches!(
            intent,
            Intent::ItemsNext
                | Intent::ItemsPrevious
                | Intent::GalleryNext
                | Intent::GalleryPrevious
                | Intent::HistoryPage { .. }
                | Intent::SpellAugments(AugmentIntent::Next | AugmentIntent::Previous)
                | Intent::KillCredits(Page::Next | Page::Previous)
        ) && mailbox
            .cyclopedia_active
            .as_ref()
            .is_some_and(|active| active.matches_page(opening, &prepared))
        {
            return;
        }
        submit_request(
            &mut mailbox,
            &self.commands,
            intent.into(),
            Some(opening),
            prepared,
        );
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_summary_request(
        &self,
        intent: Intent,
        displayed: Option<&CyclopediaCharacterPanel>,
    ) {
        submit_inbox(&mut lock(&self.mailbox), &self.commands, intent, displayed);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_visible_tab(&self, tab: FeedbackTab) {
        lock(&self.mailbox).cyclopedia_visible_tab = Some(tab);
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
            let opening = Window::Blessings.opening(&mailbox);
            submit_request(
                &mut mailbox,
                &self.commands,
                Kind::Blessings,
                opening,
                prepared,
            );
        }
    }
}

#[cfg(bevy_shell)]
fn holdings_input(mailbox: &Mailbox) -> (String, Option<Location>) {
    let items = &mailbox.cyclopedia_character.items;
    let input = Window::Character.opening(mailbox).and_then(|opening| {
        mailbox
            .cyclopedia_requests
            .iter()
            .rev()
            .filter(|entry| {
                entry.context.kind == Kind::HoldingsFilter && entry.context.opening == Some(opening)
            })
            .filter_map(|entry| entry.prepared.captured())
            .chain(
                mailbox
                    .cyclopedia_active
                    .iter()
                    .filter(|active| {
                        active.entry.context.kind == Kind::HoldingsFilter
                            && active.entry.context.opening == Some(opening)
                    })
                    .map(|active| &active.entry.prepared),
            )
            .find_map(PreparedRequest::holdings_input)
    });
    let (search, location) = input.unwrap_or((&items.search, items.location));
    (search.to_owned(), location)
}

#[cfg(test)]
pub(in crate::play) fn queued_model_tabs(mailbox: &Mailbox) -> Vec<u8> {
    let Some(opening) = Window::Character.opening(mailbox) else {
        return Vec::new();
    };
    mailbox
        .cyclopedia_requests
        .iter()
        .filter(|entry| entry.context.opening == Some(opening))
        .filter_map(|entry| entry.prepared.captured())
        .filter_map(|prepared| prepared.command().payload.first().copied())
        .collect()
}
