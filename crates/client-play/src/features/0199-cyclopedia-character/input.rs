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
pub(in crate::play) struct Openings {
    revisions: [u64; 6],
    #[cfg(bevy_shell)]
    initial_read: Option<Opening>,
}

impl Openings {
    pub(in crate::play) fn begin(&mut self, window: Window) {
        let id = &mut self.revisions[window as usize];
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
            id: mailbox.cyclopedia_openings.revisions[self as usize],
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
    panel_order: Option<u64>,
    pub(super) opening: Option<Opening>,
    #[cfg(bevy_shell)]
    pub(super) feedback_tab: Option<FeedbackTab>,
    #[cfg(bevy_shell)]
    is_gallery: bool,
}

#[derive(Debug)]
pub(in crate::play) enum QueuedRequest {
    Captured(PreparedRequest),
    FromCurrentCapabilities(Intent),
}

impl QueuedRequest {
    fn captured(&self) -> Option<&PreparedRequest> {
        match self {
            Self::Captured(prepared) => Some(prepared),
            Self::FromCurrentCapabilities(_) => None,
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
        199 if command.kind
            == oteryn_session::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
            && command.payload.first()
                == Some(&oteryn_session::cyclopedia_character::guide::SELECTOR) =>
        {
            false
        }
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

/// A changed badge that waits behind another request was never sent, and is not sent late.
pub(in crate::play) fn drop_queued_changes(mailbox: &mut Mailbox, text: &'static str) {
    let queued = mailbox.cyclopedia_requests.len();
    mailbox
        .cyclopedia_requests
        .retain(|entry| !matches!(entry.context.kind, Kind::BadgeVisibility(_)));
    if mailbox.cyclopedia_requests.len() < queued {
        mailbox.cyclopedia_character.feedback = Some(text);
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
            QueuedRequest::FromCurrentCapabilities(intent),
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
    let mut entry = PendingRequest {
        context: RequestContext {
            kind,
            target: panel.target,
            panel_order: None,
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
                && entry
                    .prepared
                    .captured()
                    .is_some_and(|prepared| prepared.command() == active.entry.prepared.command())
        }) {
            return true;
        }
        if entry.context.opening.is_some()
            && (mailbox.scope_initialize
                || mailbox.scope_pending
                || matches!(&entry.prepared, QueuedRequest::FromCurrentCapabilities(_)))
        {
            entry.context.panel_order = Some(mailbox.queue_cyclopedia_panel_read());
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
        QueuedRequest::FromCurrentCapabilities(intent) if entry.context.target == panel.target => {
            let Some(prepared) = PreparedRequest::character(panel, intent) else {
                return false;
            };
            let kind = Kind::for_request(&prepared, intent.into());
            (kind, prepared)
        }
        QueuedRequest::FromCurrentCapabilities(_) => return false,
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
            .register_fifo_exchange(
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
        if mailbox.cyclopedia_requests.front().is_some_and(|entry| {
            entry
                .context
                .panel_order
                .is_some_and(|id| mailbox.cyclopedia_panel_read_pending(id))
        }) {
            break;
        }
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

/// The first page of the kill credits waits for its turn; it is neither sent nor pending yet.
pub(in crate::play) fn kill_credits_queued(mailbox: &Mailbox) -> bool {
    use oteryn_client_ui::combat_occurrences::Page;
    mailbox
        .cyclopedia_requests
        .iter()
        .any(|entry| entry.context.kind == Kind::KillCredits(Page::First))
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

#[path = "input/controls.rs"]
mod controls;

#[cfg(any(test, feature = "test-support"))]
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
