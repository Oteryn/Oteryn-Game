#[path = "protocol/blessings.rs"]
mod blessings;
pub use blessings::{BlessingsPanel, apply_blessing_holdings, request_blessings};
#[path = "protocol/decode.rs"]
mod decode;
pub(super) use blessings::{
    apply_holdings_reply as apply_bound_blessing_holdings, apply_reply as apply_bound_blessings,
};
use decode::{decode_badges, decode_general, decode_history, decode_store, decode_tab};
#[path = "protocol/stamina.rs"]
mod stamina;
use super::CyclopediaCharacterPanel;
use oteryn_client_runtime::{
    CommandStatus,
    cyclopedia_character::{self, TabRequest},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Protection,
    Items,
    ItemsNext,
    ItemsPrevious,
    KillCredits(crate::combat_occurrences::Page),
    Appearances,
    /// Reads the shown gallery page again, keeping its source filter.
    GalleryRefresh,
    GalleryNext,
    GalleryPrevious,
    GallerySource(Option<cyclopedia_character::gallery::owned::Source>),
    Achievements,
    AchievementPage {
        completion: cyclopedia_character::achievements::Completion,
        page: u8,
    },
    Badges,
    SetBadgeVisibility {
        badge: u8,
        public: bool,
    },
    ProfileBadges,
    ProfileInspection,
    SpellAugments(super::AugmentIntent),
    MiscResources,
    OwnVocation,
    Tab,
    SelectTab(cyclopedia_character::CharacterTab),
    HistoryPage {
        tab: cyclopedia_character::CharacterTab,
        offset: u16,
        forward: bool,
    },
    Next,
    Previous,
}
pub fn request(p: &mut CyclopediaCharacterPanel, intent: Intent) -> Option<FeatureCommand> {
    if !p.selected || p.request_pending() {
        return None;
    }
    if intent == Intent::OwnVocation {
        if !p.extensions.vocation {
            return None;
        }
        let payload = tab_payload(
            cyclopedia_character::CharacterTab::GeneralStats,
            0,
            p.limit,
            None,
        )?;
        p.pending = true;
        p.own_statistics.begin_cyclopedia(true);
        return Some(FeatureCommand {
            capability: 199,
            kind: 388,
            payload,
        });
    }
    if let Intent::SpellAugments(intent) = intent {
        return super::augment_request(p, intent);
    }
    p.augments.open = false;
    p.augments.requested = None;
    p.profile_pending = false;
    if let Intent::KillCredits(page) = intent {
        let command =
            crate::combat_occurrences::request_kill_credits(&mut p.kill_credits, page, p.limit)?;
        p.pending = true;
        p.command_kind = command.kind;
        p.feedback = None;
        return Some(command);
    }
    if matches!(intent, Intent::Protection) {
        return super::protection::request(p);
    }
    if matches!(
        intent,
        Intent::Items | Intent::ItemsNext | Intent::ItemsPrevious
    ) {
        return super::items::request(p, intent);
    }
    if matches!(
        intent,
        Intent::Appearances
            | Intent::GalleryRefresh
            | Intent::GalleryNext
            | Intent::GalleryPrevious
            | Intent::GallerySource(_)
    ) {
        return super::gallery::request(p, intent);
    }
    if let Intent::AchievementPage { completion, page } = intent {
        return super::achievement_filter::request(p, completion, page);
    }
    if matches!(
        intent,
        Intent::Achievements | Intent::SelectTab(cyclopedia_character::CharacterTab::Achievements)
    ) {
        p.tab = cyclopedia_character::CharacterTab::Achievements;
        return super::achievements::request(p, crate::account_achievements::Intent::Refresh);
    }
    if matches!(intent, Intent::ProfileBadges | Intent::ProfileInspection) {
        p.badges_open = matches!(intent, Intent::ProfileBadges);
        p.tab = cyclopedia_character::CharacterTab::Inspection;
        p.profile_pending = true;
        p.pending = true;
        p.command_kind = 388;
        p.feedback = None;
        return Some(FeatureCommand {
            capability: 199,
            kind: 388,
            payload: cyclopedia_character::profile::request(p.target),
        });
    }
    p.badges_open = false;
    let auxiliary = matches!(intent, Intent::MiscResources);
    if auxiliary && (p.tab != cyclopedia_character::CharacterTab::Misc || !p.misc_resources_due) {
        return None;
    }
    if !auxiliary {
        p.misc_resources_due = false;
        if matches!(intent, Intent::Tab | Intent::SelectTab(_) | Intent::Badges) {
            p.misc_general = None;
        }
    }
    match intent {
        Intent::SelectTab(tab) => {
            p.tab = tab;
            p.offset = 0;
        }
        Intent::HistoryPage { tab, offset, .. } => {
            p.tab = tab;
            p.offset = offset;
        }
        Intent::Next => p.offset = p.offset.saturating_add(u16::from(p.limit)),
        Intent::Previous => p.offset = p.offset.saturating_sub(u16::from(p.limit)),
        _ => {}
    }
    let (kind, payload) = match intent {
        Intent::OwnVocation
        | Intent::ProfileBadges
        | Intent::ProfileInspection
        | Intent::SpellAugments(_)
        | Intent::Protection
        | Intent::Items
        | Intent::ItemsNext
        | Intent::ItemsPrevious
        | Intent::KillCredits(_)
        | Intent::Appearances
        | Intent::GalleryRefresh
        | Intent::GalleryNext
        | Intent::GalleryPrevious
        | Intent::GallerySource(_)
        | Intent::Achievements
        | Intent::AchievementPage { .. } => return None,
        Intent::Badges => (
            387,
            cyclopedia_character::badge_visibility::Request::Query(p.target).encode(),
        ),
        Intent::SetBadgeVisibility { badge, public } => {
            if p.target.is_some()
                || !p.badge_visibility_known
                || !p.badges.as_ref().is_some_and(|ids| ids.contains(&badge))
            {
                return None;
            }
            let badge = cyclopedia_character::Badge::from_id(badge)?;
            (
                387,
                cyclopedia_character::badge_visibility::Request::Set { badge, public }.encode(),
            )
        }
        Intent::Tab
        | Intent::SelectTab(_)
        | Intent::HistoryPage { .. }
        | Intent::Next
        | Intent::Previous
        | Intent::MiscResources => {
            let requested = if auxiliary {
                cyclopedia_character::CharacterTab::GeneralStats
            } else {
                p.tab
            };
            (388, tab_payload(requested, p.offset, p.limit, p.target)?)
        }
    };
    p.auxiliary_pending = auxiliary;
    if auxiliary {
        p.misc_resources_due = false;
    }
    p.requested_tab = (kind == 388).then_some(if auxiliary {
        cyclopedia_character::CharacterTab::GeneralStats
    } else {
        p.tab
    });
    if p.requested_tab == Some(cyclopedia_character::CharacterTab::GeneralStats)
        && p.target.is_none()
    {
        p.own_statistics.begin_cyclopedia(false);
    }
    p.pending = true;
    p.command_kind = kind;
    p.feedback = None;
    Some(FeatureCommand {
        capability: 199,
        kind,
        payload,
    })
}
fn tab_payload(
    tab: cyclopedia_character::CharacterTab,
    offset: u16,
    limit: u8,
    target: Option<[u8; 16]>,
) -> Option<Vec<u8>> {
    let page = oteryn_client_runtime::character_info::PageRequest::new(offset, limit)?;
    let mut bytes = vec![tab as u8];
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.push(if tab == cyclopedia_character::CharacterTab::Defence {
        limit | cyclopedia_character::combat::EXTENDED_RESISTANCES
    } else {
        limit
    });
    if let Some(target) = target {
        bytes.extend_from_slice(&target);
    }
    (cyclopedia_character::decode_tab_request(&bytes) == Ok(TabRequest { tab, page, target }))
        .then_some(bytes)
}
pub fn apply_result(p: &mut CyclopediaCharacterPanel, r: &GatedCommandResult) -> bool {
    if p.kill_credits.pending() {
        p.pending = false;
        p.feedback = crate::combat_occurrences::apply_kill_credits(&mut p.kill_credits, r).err();
        return p.feedback.is_none();
    }
    if let Some(request_id) = p.own_statistics.journal_request_id() {
        return apply_vocation_reply(p, request_id, p.extensions, p.movement_speed_selected, r);
    }
    if p.protection.awaiting {
        return super::protection::apply(p, r);
    }
    if p.items.pending_offset.is_some() {
        return super::items::apply(p, r);
    }
    if p.gallery.pending_offset.is_some() {
        return super::gallery::apply(p, r);
    }
    if p.augments.requested.is_some() {
        return super::augments::apply(p, r);
    }
    if p.blessings.pending {
        return blessings::apply(&mut p.blessings, r);
    }
    if p.achievement_pending {
        return super::achievements::apply(p, r);
    }
    if p.profile_pending {
        return apply_profile_reply(p, p.target, r);
    }
    let pending = p.pending;
    p.pending = false;
    let tab = p.requested_tab.take();
    let auxiliary = std::mem::take(&mut p.auxiliary_pending);
    let own_stats = p.own_statistics.pending_id();
    if !pending {
        return false;
    }
    apply_tab_reply(
        p,
        r,
        TabReply {
            tab,
            auxiliary,
            own_stats,
            kind: p.command_kind,
            offset: Some(p.offset),
            limit: p.limit,
            extensions: p.extensions,
            movement_speed: p.movement_speed_selected,
            own_profile: p.target.is_none(),
        },
    )
}

/// Decode a self General Stats reply using the request's negotiated extensions.
pub fn decode_statistics_reply(
    result: &GatedCommandResult,
    extensions: super::TabExtensions,
    movement_speed: bool,
) -> Option<(cyclopedia_character::GeneralStats, Option<u8>)> {
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return None;
    }
    decode_general(&result.payload, extensions, movement_speed)
        .map(|(stats, vocation, _)| (stats, vocation))
}

pub(super) fn apply_vocation_reply(
    p: &mut CyclopediaCharacterPanel,
    request_id: u64,
    extensions: super::TabExtensions,
    movement_speed: bool,
    r: &GatedCommandResult,
) -> bool {
    if !p.own_statistics.complete_cyclopedia(request_id) {
        return false;
    }
    p.pending = false;
    if matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && let Some((_, Some(id), _)) = decode_general(&r.payload, extensions, movement_speed)
    {
        p.confirm_own_statistics(Some(id));
        return true;
    }
    p.own_statistics.refuse(
        request_id,
        match r.status {
            CommandStatus::Rejected => super::OwnStatisticsRefusal::Rejected,
            CommandStatus::DuplicateOutcomeExpired => super::OwnStatisticsRefusal::Expired,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                super::OwnStatisticsRefusal::InvalidVocation
            }
        },
    );
    false
}

pub(super) fn apply_profile_reply(
    p: &mut CyclopediaCharacterPanel,
    target: Option<[u8; 16]>,
    r: &GatedCommandResult,
) -> bool {
    p.profile_pending = false;
    p.pending = false;
    p.profile = None;
    p.badges = None;
    p.result = None;
    if !matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        p.feedback = Some("The server refused the profile query");
        return false;
    }
    let Ok(profile) = cyclopedia_character::profile::Profile::decode(&r.payload) else {
        p.feedback = Some("The server returned an invalid profile");
        return false;
    };
    if target.is_some_and(|target| target != profile.character) {
        p.feedback = Some("The server returned a different profile");
        return false;
    }
    p.result = Some(format!("{} — confirmed profile", profile.name));
    p.badges = Some(profile.badges.iter().map(|badge| badge.id()).collect());
    p.profile = Some(profile);
    p.feedback = None;
    true
}

pub(super) struct TabReply {
    pub tab: Option<cyclopedia_character::CharacterTab>,
    pub auxiliary: bool,
    pub own_stats: Option<u64>,
    pub kind: u32,
    pub offset: Option<u16>,
    pub limit: u8,
    pub extensions: super::TabExtensions,
    pub movement_speed: bool,
    pub own_profile: bool,
}

pub(super) fn apply_tab_reply(
    p: &mut CyclopediaCharacterPanel,
    r: &GatedCommandResult,
    reply: TabReply,
) -> bool {
    let TabReply {
        tab,
        auxiliary,
        own_stats,
        kind,
        offset,
        limit,
        extensions,
        movement_speed,
        own_profile,
    } = reply;
    let own_stats = own_stats.is_some_and(|id| p.own_statistics.complete_cyclopedia(id));
    if !matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        p.feedback = Some(tr!("The server refused the character query"));
        return false;
    }
    if auxiliary {
        let Some((stats, vocation, _)) = decode_general(&r.payload, extensions, movement_speed)
        else {
            p.feedback = Some(tr!("The server returned invalid resource statistics"));
            return false;
        };
        p.vocation_id = vocation.or(p.vocation_id);
        if own_stats {
            p.confirm_own_statistics(vocation);
        }
        p.misc_general = Some(stats);
        p.feedback = None;
        return true;
    }
    let text = if kind == 387 {
        if r.payload.first() == Some(&cyclopedia_character::badge_visibility::PREFIX) {
            match cyclopedia_character::badge_visibility::Reply::decode(&r.payload) {
                Ok(reply) => {
                    p.badges = Some(reply.earned.iter().map(|badge| badge.id()).collect());
                    p.server_hidden_badges = reply.hidden.iter().map(|badge| badge.id()).collect();
                    p.badge_visibility_known = true;
                    Some("Server-confirmed badge visibility".into())
                }
                Err(_) => None,
            }
        } else {
            let decoded = decode_badges(&r.payload);
            if decoded.is_some() {
                p.badges = Some(r.payload[1..].to_vec());
                p.server_hidden_badges.clear();
                p.badge_visibility_known = false;
            }
            decoded
        }
    } else {
        tab.and_then(|tab| decode_tab(&r.payload, tab, limit, extensions, movement_speed))
    };
    match text {
        Some(v) => {
            let general = if tab == Some(cyclopedia_character::CharacterTab::GeneralStats) {
                let Some((stats, vocation, speed)) =
                    decode_general(&r.payload, extensions, movement_speed)
                else {
                    p.feedback = Some(tr!("The server returned invalid general statistics"));
                    return false;
                };
                p.vocation_id = vocation.or(p.vocation_id);
                if own_stats {
                    p.confirm_own_statistics(vocation);
                }
                p.movement_speed = speed.filter(|_| own_profile);
                Some(stats)
            } else {
                p.movement_speed = None;
                None
            };
            p.combat = if matches!(
                tab,
                Some(
                    cyclopedia_character::CharacterTab::Offence
                        | cyclopedia_character::CharacterTab::Defence
                        | cyclopedia_character::CharacterTab::Misc
                )
            ) {
                cyclopedia_character::combat::CombatStats::decode(&r.payload).ok()
            } else {
                None
            };
            p.store = if tab == Some(cyclopedia_character::CharacterTab::StoreSummary) {
                decode_store(&r.payload)
            } else {
                None
            };
            p.general = general;
            if tab == Some(cyclopedia_character::CharacterTab::Misc) {
                p.misc_resources_due = true;
            }
            if let Some(tab) = tab.filter(|t| {
                matches!(
                    t,
                    cyclopedia_character::CharacterTab::RecentDeaths
                        | cyclopedia_character::CharacterTab::RecentPvpKills
                )
            }) {
                let Some(rows) = decode_history(&r.payload, tab, limit, extensions) else {
                    p.feedback = Some(tr!("The server returned invalid character history"));
                    return false;
                };
                p.history = rows;
                p.history_tab = Some(tab);
                p.displayed_offset = offset;
            } else {
                p.history.clear();
                p.history_tab = None;
                p.displayed_offset = None;
            }
            p.result = Some(v);
            p.feedback = None;
            true
        }
        None => {
            p.feedback = Some(tr!("The server returned an invalid character view"));
            false
        }
    }
}
