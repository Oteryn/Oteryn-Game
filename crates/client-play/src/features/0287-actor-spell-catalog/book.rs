pub use super::preferences::SpellbookFilter;
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::spell_catalog::spellbook_details::{
    DetailedSpell, PAGE_SIZE, Page, Query,
};
#[derive(Debug, Clone, Default)]
pub struct SpellbookState {
    pub info: std::collections::BTreeMap<u32, oteryn_session::server_info::SpellInfo>,
    pub archive: super::archive::ArchiveBindings,
    pub archive_edit: u64,
    pub selected: bool,
    pub open: bool,
    pub native_open: bool,
    pub pending: Option<Query>,
    pub filter: SpellbookFilter,
    pub learned_only: bool,
    pub page: Option<Page>,
    pub confirmed_filter: Option<SpellbookFilter>,
    pub feedback: String,
    pub edit: u64,
}
impl SpellbookState {
    fn finish(&mut self, accepted: bool, bytes: &[u8]) -> bool {
        let Some(query) = self.pending.take() else {
            return false;
        };
        let Some(page) = accepted
            .then(|| Page::decode(bytes))
            .flatten()
            .filter(|p| p.page == query.page && p.entries.iter().all(|e| query.matches(e)))
        else {
            self.feedback =
                "The spellbook query failed; the last confirmed page is retained.".into();
            return false;
        };
        self.page = Some(page);
        self.confirmed_filter = Some(SpellbookFilter {
            search: query.search,
            vocation: query.vocation,
            premium: query.premium,
            min_level: query.min_level,
            max_level: query.max_level,
            group: query.group,
        });
        self.feedback.clear();
        true
    }
    pub fn visible_entries(&self) -> impl Iterator<Item = (usize, &DetailedSpell)> + Clone {
        self.page
            .iter()
            .flat_map(|page| page.entries.iter().enumerate())
            .filter(|(_, entry)| !self.learned_only || entry.spell.learned)
    }

    pub(crate) fn learned_page_caption(&self, page: &Page) -> String {
        format!(
            "{} learned on this page · Page {} / {}",
            self.visible_entries().count(),
            page.page + 1,
            usize::from(page.total).div_ceil(PAGE_SIZE).max(1)
        )
    }

    pub fn text(&self, row: usize) -> String {
        let Some(page) = &self.page else {
            return if self.pending.is_some() {
                "Loading spellbook…".into()
            } else {
                self.feedback.clone()
            };
        };
        let mut text = if self.learned_only {
            format!("{}\r\n{}", self.learned_page_caption(page), self.feedback)
        } else {
            format!(
                "{} matching spells. Page {} of {}.\r\n{}",
                page.total,
                page.page + 1,
                usize::from(page.total).div_ceil(PAGE_SIZE).max(1),
                self.feedback
            )
        };
        if self.pending.is_some() {
            text.push_str("\r\nLoading; showing the previous confirmed page.");
        }
        if self.confirmed_filter.as_ref() != Some(&self.filter) {
            text.push_str("\r\nThe displayed page belongs to the previous confirmed filters.");
        }
        if let Some((_, entry)) = self.visible_entries().find(|(index, _)| *index == row) {
            use std::fmt::Write;
            let spell = &entry.spell;
            if let Some(info) = self.info.get(&spell.cast_index) {
                text.push_str(&oteryn_client_ui::server_info::spell_text(info));
            }
            let _ = write!(
                text,
                "\r\n\r\n{} / {}\r\nLevel {} · Mana {}{} · Soul {} · Rune magic level {}\r\nPremium required: {} · Learned: {} · Eligible now: {}\r\nRecovery categories: {}\r\nVocations: {}\r\nEligibility does not promise a legal target or an expired cooldown.",
                spell.name,
                spell.words,
                spell.level,
                spell.mana,
                if spell.mana_percent { "%" } else { "" },
                spell.soul,
                entry.magic_level,
                entry.premium,
                spell.learned,
                spell.available,
                spell
                    .cooldown_groups
                    .iter()
                    .map(|&group| usize::try_from(group)
                        .ok()
                        .and_then(|i| GROUPS.get(i))
                        .copied()
                        .unwrap_or("Other recovery category"))
                    .collect::<Vec<_>>()
                    .join(", "),
                (0..11)
                    .filter(|i| entry.vocations & (1 << i) != 0)
                    .map(|i| VOCATIONS[i + 1])
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        text
    }
}
pub const GROUPS: &[&str] = &[
    "Any recovery category",
    "Offense",
    "Healing",
    "Utility",
    "Special",
    "Nature bursts",
    "Crippling",
    "Focus",
    "Heavy beams",
    "Stances",
    "Finishing strikes",
    "Virtues",
];
pub const VOCATIONS: &[&str] = &[
    "Any vocation",
    "Untrained",
    "Druid",
    "Elder Druid",
    "Sorcerer",
    "Master Sorcerer",
    "Knight",
    "Elite Knight",
    "Paladin",
    "Royal Paladin",
    "Monk",
    "Exalted Monk",
];
impl PlayLink {
    pub fn spellbook_state(&self) -> SpellbookState {
        lock(&self.mailbox).spellbook_details.clone()
    }
    #[cfg(bevy_shell)]
    pub fn spellbook_toggle_learned_only(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let book = &mut mailbox.spellbook_details;
        if !book.selected {
            return false;
        }
        book.learned_only = !book.learned_only;
        true
    }
    pub fn spellbook_request(&self, filter: SpellbookFilter, page: u16) -> bool {
        request(&self.commands, &self.mailbox, filter, page)
    }
    #[cfg(bevy_shell)]
    pub fn spellbook_page(
        &self,
        filter: &SpellbookFilter,
        shown: u16,
        total: u16,
        next: bool,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
        {
            return false;
        }
        let state = &mut mailbox.spellbook_details;
        let Some(current) = &state.page else {
            return false;
        };
        if !state.open
            || &state.filter != filter
            || state.confirmed_filter.as_ref() != Some(filter)
            || current.page != shown
        {
            return false;
        }
        let target = if next {
            let pages = usize::from(total.min(current.total)).div_ceil(PAGE_SIZE);
            let target = shown.saturating_add(1);
            if usize::from(target) >= pages {
                return false;
            }
            target
        } else {
            shown.saturating_sub(1)
        };
        target != shown && request_locked(&self.commands, &mut mailbox, filter.clone(), target)
    }

    pub fn spellbook_open(&self) -> bool {
        open(&mut lock(&self.mailbox), &self.commands)
    }
    pub fn sync_spellbook_filter(&self, filter: &mut SpellbookFilter, edit: u64) -> Option<u64> {
        let mut mailbox = lock(&self.mailbox);
        let state = &mut mailbox.spellbook_details;
        if state.edit > edit {
            *filter = state.filter.clone();
            Some(state.edit)
        } else {
            if state.filter != *filter {
                state.filter = filter.clone();
            }
            state.edit = edit;
            None
        }
    }
}
pub(in crate::play) fn open(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
) -> bool {
    if !mailbox.spellbook_details.selected && !mailbox.scope_initialize {
        return false;
    }
    mailbox.spellbook_details.open = true;
    mailbox.request_panel_read(PanelRead::Spellbook, commands, |mailbox, commands| {
        request_locked(
            commands,
            mailbox,
            mailbox.spellbook_details.filter.clone(),
            0,
        );
    });
    true
}

pub(super) fn request(
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    mailbox: &crate::play::mailbox::SharedMailbox,
    filter: SpellbookFilter,
    page: u16,
) -> bool {
    request_locked(commands, &mut lock(mailbox), filter, page)
}

fn request_locked(
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    mailbox: &mut crate::play::mailbox::Mailbox,
    filter: SpellbookFilter,
    page: u16,
) -> bool {
    let query = filter.query(page);
    let Some(command) = oteryn_client_ui::spellbook_details::protocol::command(&query) else {
        return false;
    };
    mailbox
        .register_fifo_exchange(
            commands,
            ExchangeRequest {
                kind: ExchangeKind::Read,
                command,
                stamp: None,
                recovery: None,
                projection: Box::new(SpellbookExchange { filter, query }),
            },
        )
        .is_some()
}

use crate::play::activity_scope::PanelRead;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
    },
};
#[derive(Debug)]
struct SpellbookExchange {
    filter: SpellbookFilter,
    query: Query,
}

impl ExchangeProjection for SpellbookExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Spellbook)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let state = &mut mailbox.spellbook_details;
        if !state.selected || state.pending.is_some() {
            return false;
        }
        if state.filter != self.filter {
            state.filter.clone_from(&self.filter);
            state.edit = crate::play::feature_0017_attack::view::next_edit();
        }
        state.pending = Some(self.query.clone());
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let state = &mailbox.spellbook_details;
        state.pending.as_ref() == Some(&self.query)
    }

    fn retry_after_refusal(&self, mailbox: &Mailbox, _: bool) -> bool {
        mailbox.spellbook_details.filter == self.filter
    }

    fn unanswered(&mut self, mailbox: &mut Mailbox) {
        // With this line shown, the window asks again for the same search.
        mailbox.spellbook_details.feedback =
            "The spellbook query failed; the last confirmed page is retained.".into();
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        _: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            return ExchangeReduction::Applied;
        };
        let accepted = crate::play::feature_0115_mail::protocol::accepted(&reply);
        if mailbox.spellbook_details.finish(accepted, &reply.payload) {
            ExchangeReduction::ReadContinuations(
                crate::play::feature_0500_server_info::protocol::spellbook_enrichment(mailbox),
            )
        } else {
            ExchangeReduction::Applied
        }
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        if matches!(
            outcome,
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
        ) {
            return;
        }
        let panel = &mut mailbox.spellbook_details;
        if panel.pending.as_ref() == Some(&self.query) {
            panel.pending = None;
        }
        match outcome {
            ExchangeOutcome::Released(Release::QueueClosed) => {
                panel.feedback = "The session has ended".into();
            }
            ExchangeOutcome::Released(Release::Unavailable) => {
                panel.feedback =
                    "The spellbook query failed; the last confirmed page is retained.".into();
            }
            _ => {}
        }
    }
}

impl Outbox {
    pub(in crate::play) fn spellbook_details_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        let open = selected
            && mailbox.panel_read_pending(PanelRead::Spellbook)
            && mailbox.spellbook_details.open;
        mailbox.spellbook_details = SpellbookState {
            selected,
            open,
            ..Default::default()
        };
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn spellbook_details_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        if self.settle_fixture_feature(|command| command.capability == 449, result) {
            return;
        }
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        lock(&self.0)
            .spellbook_details
            .finish(accepted, &result.payload);
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use oteryn_session::{CommandStatus, GatedCommandResult};
    #[test]
    fn spellbook_routes_queries_retains_confirmed_pages_and_persists_filters()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(oteryn_session::CLIENT_SUPPORTED_CAPABILITIES.contains(&449));
        let (link, mut commands, outbox) = crate::play::play_channel();
        assert!(!link.spellbook_open());
        outbox.spellbook_details_initialize(true);
        assert!(link.spellbook_open());
        let _ = commands.try_recv()?;
        let page = Page {
            page: 0,
            total: 1,
            entries: vec![
                oteryn_client_runtime::spell_catalog::spellbook_details::DetailedSpell {
                    spell: oteryn_session::spell_catalog::SpellCatalogEntry {
                        cast_index: 19,
                        name: "Mending".into(),
                        words: "mend".into(),
                        level: 20,
                        mana: 15,
                        mana_percent: false,
                        soul: 0,
                        learned: true,
                        available: true,
                        cooldown_groups: vec![2],
                        rune_item: None,
                        needs_direction: None,
                        target_or_direction: None,
                    },
                    vocations: 1 << 9,
                    premium: true,
                    magic_level: 0,
                },
            ],
        };
        outbox.spellbook_details_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: page.encode().ok_or("encode")?,
        });
        assert_eq!(link.spellbook_state().page, Some(page.clone()));
        let details = link.spellbook_state().text(0);
        assert!(details.contains("Mending / mend"));
        assert!(details.contains("Premium required: true"));
        assert!(details.contains("Recovery categories: Healing"));
        assert!(details.contains("Vocations: Monk"));
        let filter = SpellbookFilter {
            vocation: 10,
            premium: 2,
            min_level: 20,
            max_level: 200,
            group: 2,
            search: "mend".into(),
        };
        assert!(link.spellbook_request(filter.clone(), 0));
        assert!(!link.spellbook_request(filter.clone(), 0));
        let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
            return Err("wrong command".into());
        };
        assert_eq!(command.capability, 449);
        assert_eq!(command.kind, 733);
        assert_eq!(Query::decode(&command.payload), Some(filter.query(0)));
        outbox.spellbook_details_result(&GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Rejected,
            payload: vec![],
        });
        assert_eq!(link.spellbook_state().page, Some(page));
        assert!(
            link.spellbook_state()
                .text(0)
                .contains("previous confirmed filters")
        );
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("spellbook-preferences.json");
        let mut settings = crate::play::SettingsState::new(Some(path.clone()));
        settings.sync_spellbook_filter(&link);
        assert_eq!(settings.preferences.spellbook_filter, filter);
        assert_eq!(
            crate::play::SettingsState::new(Some(path.clone()))
                .preferences
                .spellbook_filter,
            filter
        );
        std::fs::remove_file(path)?;
        outbox.logged_out();
        assert!(!link.spellbook_state().selected);
        assert!(link.spellbook_state().page.is_none());
        Ok(())
    }

    #[test]
    fn an_unanswered_search_is_told_and_can_be_repeated() -> Result<(), Box<dyn std::error::Error>>
    {
        let (link, _commands, outbox) = crate::play::play_channel();
        outbox.spellbook_details_initialize(true);
        let filter = SpellbookFilter {
            search: "mend".into(),
            ..Default::default()
        };
        assert!(link.spellbook_request(filter.clone(), 0));
        let attempt = outbox
            .fixture_take_ordered_slot(ExchangeSlot::Spellbook)
            .ok_or("query")?;
        let given_up = Err(oteryn_session::SessionError::LogoutInterrupted { sent: true });
        assert!(outbox.hold_exchange_reply(attempt.id, given_up).is_err());
        let book = link.spellbook_state();
        assert!(book.pending.is_none());
        // Enter repeats an unchanged search only while this line is shown.
        assert!(!book.feedback.is_empty(), "the player is not told");
        assert!(link.spellbook_request(filter, 0));
        Ok(())
    }
}
