use crate::{
    play::{Outbox, PlayLink, mailbox::lock},
};
use oteryn_client_ui::server_info::{self, Query, QuestTitleRefresh};
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
    },
};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};

#[derive(Debug)]
struct InfoExchange {
    query: Query,
    revision: Option<u64>,
    budget_before: Option<(Option<u64>, QuestTitleRefresh)>,
    spellbook_page: Option<oteryn_client_runtime::spell_catalog::spellbook_details::Page>,
}

impl InfoExchange {
    fn request(
        query: Query,
        revision: Option<u64>,
        kind: ExchangeKind,
    ) -> Option<ExchangeRequest> {
        let command = FeatureCommand {
            capability: server_info::CAPABILITY_SERVER_INFO_V1,
            kind: server_info::COMMAND_TYPE_SERVER_INFO_QUERY,
            payload: query.encode()?,
        };
        Some(ExchangeRequest {
            kind,
            command,
            stamp: None,
            recovery: None,
            projection: Box::new(Self { query, revision, budget_before: None, spellbook_page: None }),
        })
    }
}

impl ExchangeProjection for InfoExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::ServerInfo)
    }
    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        if let Some(revision) = self.revision {
            let retry = mailbox.quest_info_revision == Some(revision);
            if retry && mailbox.server_info.quest_title_refresh != QuestTitleRefresh::FirstAttempt {
                return false;
            }
            if server_info::request(&mut mailbox.server_info, self.query.clone()).is_none() {
                return false;
            }
            self.budget_before = Some((mailbox.quest_info_revision, mailbox.server_info.quest_title_refresh));
            mailbox.quest_info_revision = Some(revision);
            mailbox.server_info.quest_title_refresh = if retry {
                QuestTitleRefresh::RetryAttempt
            } else {
                QuestTitleRefresh::FirstAttempt
            };
            true
        } else {
            server_info::request(&mut mailbox.server_info, self.query.clone()).is_some()
        }
    }
    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.server_info.pending.contains(&self.query)
            && self.spellbook_page.as_ref().is_none_or(|page| mailbox.spellbook_details.page.as_ref() == Some(page))
            && self.revision.is_none_or(|revision| mailbox.quest.state.revision == Some(revision))
    }
    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}
    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, current: bool) -> ExchangeReduction {
        if current && let ExchangeReply::Feature(result) = reply {
            mailbox.apply_server_info(&self.query, &result);
        }
        ExchangeReduction::Applied
    }
    fn resolved(&mut self, mailbox: &mut Mailbox, _: ExchangeId, outcome: ExchangeOutcome, _: bool) {
        if matches!(outcome, ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)) {
            return;
        }
        mailbox.server_info.pending.retain(|pending| pending != &self.query);
        if outcome == ExchangeOutcome::Released(Release::QueueClosed)
            && let Some((revision, budget)) = self.budget_before
        {
            mailbox.quest_info_revision = revision;
            mailbox.server_info.quest_title_refresh = budget;
        }
    }
}

pub(in crate::play) fn spellbook_enrichment(mailbox: &Mailbox) -> Vec<ExchangeRequest<crate::play::mailbox::logout::ExchangeCommand>> {
    let Some(page) = mailbox.spellbook_details.page.as_ref() else { return Vec::new() };
    let ids: Vec<_> = page.entries.iter().map(|entry| entry.spell.cast_index)
        .filter(|id| !mailbox.spellbook_details.info.contains_key(id))
        .collect();
    ids.chunks(16)
        .filter_map(|ids| {
            let query = Query::Spells(ids.to_vec());
            let mut request = InfoExchange::request(query.clone(), None, ExchangeKind::ReadContinuation)?;
            request.projection = Box::new(InfoExchange {
                query,
                revision: None,
                budget_before: None,
                spellbook_page: Some(page.clone()),
            });
            Some(request.into())
        })
        .collect()
}

impl Mailbox {
    fn apply_server_info(&mut self, query: &Query, result: &GatedCommandResult) {
        if let Some(reply) = server_info::apply_result(&mut self.server_info, query, result) {
            server_info::protocol::observe(reply, &mut self.quest, &mut self.spell_catalog);
            self.spellbook_details.info.clone_from(&self.spell_catalog.info);
        }
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn server_info_feedback(
        &self,
        spells: bool,
        selected_spell: Option<u32>,
    ) -> Option<&'static str> {
        let mailbox = lock(&self.mailbox);
        let panel = &mailbox.server_info;
        if spells {
            selected_spell.map_or_else(
                || panel.spell_feedback.values().next().copied(),
                |id| panel.spell_feedback.get(&id).copied(),
            )
        } else {
            panel.quest_feedback
        }
    }

    pub fn server_info_request(&self, query: Query) {
        request(&mut lock(&self.mailbox), &self.commands, query);
    }
}

fn request(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    query: Query,
) {
    if let Some(request) = InfoExchange::request(query, None, ExchangeKind::Read) {
        mailbox.register_fifo_exchange(commands, request);
    }
}

pub(in crate::play) fn request_catalog(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
) {
    let ids: Vec<_> = mailbox
        .spell_catalog
        .catalog
        .entries()
        .iter()
        .map(|spell| spell.cast_index)
        .collect();
    for chunk in ids.chunks(16) {
        request(mailbox, commands, Query::Spells(chunk.to_vec()));
    }
}
impl Outbox {
    pub(in crate::play) fn register_server_info_quest_observation(&self) -> Option<ExchangeId> {
        let mut mailbox = lock(&self.0);
        let revision = mailbox.quest.state.revision?;
        let request = InfoExchange::request(Query::Quests, Some(revision), ExchangeKind::AdmissionRead)?;
        mailbox.register_exchange_locked(true, request)
    }

    pub(in crate::play) fn register_initial_server_info(&self) -> Vec<ExchangeId> {
        let mut mailbox = lock(&self.0);
        let ids: Vec<_> = mailbox.spell_catalog.catalog.entries().iter()
            .map(|spell| spell.cast_index)
            .collect();
        ids.chunks(16)
            .filter_map(|ids| InfoExchange::request(Query::Spells(ids.to_vec()), None, ExchangeKind::AdmissionRead))
            .filter_map(|request| mailbox.register_exchange_locked(true, request))
            .collect()
    }

    /// Server-pushed quest revisions also need their titles, without a user query.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn server_info_quest_observation_command(
        &self,
    ) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
        let mut m = lock(&self.0);
        let revision = m.quest.state.revision?;
        // The mailbox revision scopes the attempt budget and is cleared on activity changes.
        let is_retry = m.quest_info_revision == Some(revision);
        if is_retry && m.server_info.quest_title_refresh != QuestTitleRefresh::FirstAttempt {
            return None;
        }
        // A pending query blocks another attempt until the reply releases it.
        let command = server_info::request(&mut m.server_info, Query::Quests)?;
        m.quest_info_revision = Some(revision);
        m.server_info.quest_title_refresh = if is_retry {
            QuestTitleRefresh::RetryAttempt
        } else {
            QuestTitleRefresh::FirstAttempt
        };
        Some(command)
    }
    pub(in crate::play) fn register_explicit_quest_info(&self) {
        if let Some(request) = InfoExchange::request(Query::Quests, None, ExchangeKind::ReadContinuation) {
            self.register_worker_exchange(request);
        }
    }

    pub(in crate::play) fn server_info_initialize(&self, selected: bool) {
        let mut m = lock(&self.0);
        m.server_info = server_info::Panel {
            selected,
            ..Default::default()
        };
        m.quest_info_revision = None;
        m.quest.titles.clear();
        m.spell_catalog.info.clear();
        m.spellbook_details.info.clear();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn server_info_result(
        &self,
        query: &Query,
        result: &oteryn_session::GatedCommandResult,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        if self.settle_fixture_feature(
            |command| command.capability == server_info::CAPABILITY_SERVER_INFO_V1
                && Query::decode(&command.payload).as_ref() == Some(query),
            result,
        ) {
            return;
        }
        lock(&self.0).apply_server_info(query, result);
    }

}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_server_info_quest_observation_command(
        &self,
    ) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
        self.server_info_quest_observation_command()
    }
    pub fn bevy_server_info_initialize(&self) {
        self.server_info_initialize(true);
    }
    pub fn bevy_server_info_result(
        &self,
        query: &Query,
        result: &oteryn_session::GatedCommandResult,
    ) {
        self.server_info_result(query, result);
    }
}
