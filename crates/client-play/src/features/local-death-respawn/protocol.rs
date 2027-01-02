//! Own-vitals death lifecycle with explicit acknowledgement after server respawn.
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, PlayLink, PlayView,
    mailbox::{Mailbox, lock, logout::ExchangeSlot},
    session_loop::routes::FeatureRoute,
};
use oteryn_client_ui::{cyclopedia_character::ItemSummary, death_protection::DeathProtection};
use oteryn_renderer::BatchError;
use oteryn_session::{
    ActorVitals, CommandStatus, GatedCommandResult, SessionEvent,
    death_protection::{DeathOccurrence, DeathOccurrenceReply, DeathOutcome, DeathType},
};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, error::TryRecvError};

pub(in crate::play) fn event_actor_vitals(event: &SessionEvent) -> Option<&ActorVitals> {
    match event {
        SessionEvent::ActorVitals(delta) | SessionEvent::GiftOfLife { vitals: delta, .. } => {
            Some(&delta.value)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
enum OccurrenceQuery {
    Due,
    Pending,
    Finished,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum ReplyFailure {
    Refused,
    Invalid,
    Expired,
    Unanswered,
}

impl ReplyFailure {
    fn decode<T>(
        result: &GatedCommandResult,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<T, Self> {
        match result.status {
            CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                decode(&result.payload).ok_or(Self::Invalid)
            }
            CommandStatus::Rejected => Err(Self::Refused),
            CommandStatus::DuplicateOutcomeExpired => Err(Self::Expired),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) enum ObservedDeath {
    #[default]
    Unobserved,
    Unidentified,
    Committed([u8; 16]),
    Tibiadrome,
}

impl ObservedDeath {
    fn from_lethal_vitals(vitals: ActorVitals) -> Self {
        // Capability 742's negotiated decoder supplies this field on lethal deltas.
        match vitals.death_occurrence_id {
            Some(id) if id[8] & 0xc0 == 0x80 => match id[6] >> 4 {
                7 => Self::Committed(id),
                8 => Self::Tibiadrome,
                _ => Self::Unidentified,
            },
            _ => Self::Unidentified,
        }
    }

    fn accepts_receipt(self, occurrence: [u8; 16]) -> bool {
        match self {
            // Before observing a death, the latest committed receipt is history.
            Self::Unobserved => true,
            Self::Committed(expected) => occurrence == expected,
            Self::Unidentified | Self::Tibiadrome => false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DeathState {
    pub(crate) dead: bool,
    deaths: u64,
    acknowledged: u64,
    /// The death whose window the player closed; the respawn may still be on its way.
    accepted: u64,
    respawned: bool,
    pub(super) observed: ObservedDeath,
    query_death: u64,
    selected: bool,
    report_selected: bool,
    report_finished: bool,
    report_retried: bool,
    pub(super) report_failure: Option<ReplyFailure>,
    pub(super) report_unavailable: bool,
    retained_report_queried: bool,
    outcome_selected: bool,
    pub(super) mitigation: Option<(bool, Option<u8>)>,
    pub(super) losses: Option<Arc<(DeathOutcome, ItemSummary)>>,
    occurrence_selected: bool,
    occurrence_query: Option<([u8; 16], OccurrenceQuery)>,
    pub(super) occurrence_failure: Option<ReplyFailure>,
    pub(super) occurrence_unavailable: bool,
    report: Option<(DeathType, u64)>,
    occurrence: Option<DeathOccurrence>,
    pending: bool,
    refresh: bool,
    pub(super) protection_refused: bool,
    pub(in crate::play) protection: Option<DeathProtection>,
}

impl DeathState {
    fn clear_receipt(&mut self) {
        self.protection = None;
        self.report = None;
        self.losses = None;
        self.mitigation = None;
        self.occurrence = None;
        self.occurrence_query = None;
        self.occurrence_failure = None;
        self.occurrence_unavailable = false;
    }

    fn accept_protection(&mut self, protection: DeathProtection) {
        if !self.has_receipt(protection.occurrence) {
            self.clear_receipt();
        }
        if self.occurrence_selected && self.occurrence_query.is_none() {
            self.occurrence_query = Some((protection.occurrence, OccurrenceQuery::Due));
        }
        self.protection = Some(protection);
    }

    fn has_receipt(&self, occurrence: [u8; 16]) -> bool {
        self.current_protection()
            .is_some_and(|receipt| receipt.occurrence == occurrence)
    }

    pub(in crate::play) fn receipt_notice(&self, receipt: &DeathProtection) -> String {
        oteryn_client_ui::death_protection::receipt_notice(
            receipt,
            self.report,
            self.occurrence
                .filter(|value| value.occurrence == receipt.occurrence),
        )
    }

    pub(in crate::play) fn awaiting_acknowledgement(&self) -> bool {
        self.deaths > self.acknowledged
    }
    pub(super) fn accepted(&self) -> bool {
        self.accepted == self.deaths
    }
    pub(in crate::play) fn respawned(&self) -> bool {
        self.respawned
    }
    pub(super) fn waiting_for_details(&self) -> bool {
        (self.report_selected
            && matches!(self.observed, ObservedDeath::Committed(_))
            && !self.report_finished)
            || matches!(
                self.occurrence_query,
                Some((_, OccurrenceQuery::Due | OccurrenceQuery::Pending))
            )
    }
    pub(in crate::play) fn legacy_protection_selected(&self) -> bool {
        self.selected && !self.report_selected
    }
    pub(in crate::play) fn current_protection(&self) -> Option<&DeathProtection> {
        self.protection
            .as_ref()
            .filter(|receipt| self.observed.accepts_receipt(receipt.occurrence))
    }
}

impl Mailbox {
    /// Refresh on actual server vitals events, including a coalesced death/respawn.
    /// The session loop also republishes cached vitals after commands: those must
    /// not schedule another query, otherwise query responses would feed themselves.
    pub(in crate::play) fn death_protection_events(&mut self, events: &[SessionEvent]) {
        if self.death.selected
            && events
                .iter()
                .filter_map(event_actor_vitals)
                .any(|vitals| vitals.max_health > 0 && vitals.health > 0)
        {
            self.death.refresh = true;
        }
    }
    pub(in crate::play) fn world_input_blocked(&self) -> bool {
        self.death.dead
            || self.death.awaiting_acknowledgement()
            || self.death_reset_commands
            || self.scope_pending
            || self.logout_pending()
    }

    pub(in crate::play) fn cancel_world_gameplay_requests(&mut self) {
        self.battle.forget_requests();
        self.reset_live_status();
        if !self.owns_exchange_slot(ExchangeSlot::ItemMove) {
            self.item_movement.pending = false;
            self.containers.bulk = Default::default();
        }
        // How many to move is a question of the life and the place it was asked in.
        self.item_movement.dragged = None;
        self.item_movement.prompt = None;
        crate::play::feature_0230_browse_field::protocol::cancel_pending(&mut self.browse_field);
        self.world_context.pending = false;
        self.world_context.clear_targeting();
        self.world_context.rune_targeting = false;
        #[cfg(bevy_shell)]
        {
            self.item_rotate.pending = false;
            if !self.owns_exchange_slot(ExchangeSlot::ManagedMove) {
                self.managed_move.active = None;
            }
        }
        use oteryn_client_ui::quick_loot::{Action, DestinationEdit};
        if matches!(
            self.discovery.loot.pending,
            Some(Action::Managed(DestinationEdit::Distribute(_)))
        ) {
            self.discovery.loot.pending = None;
        }
    }

    pub(in crate::play) fn apply_death_vitals(&mut self, vitals: ActorVitals) {
        // An absent/default vitals snapshot is not a reported death.
        if vitals.max_health > 0 {
            let dead = vitals.health == 0;
            if dead && !self.death.dead {
                self.capture_player_hits.close_engagements();
                self.death.deaths = self.death.deaths.saturating_add(1);
                self.death.observed = ObservedDeath::from_lethal_vitals(vitals);
                self.death.clear_receipt();
                // The dying life's query no longer answers this death.
                self.death.pending = false;
                self.death.protection_refused = false;
                self.death.report_finished = false;
                self.death.report_retried = false;
                self.death.report_failure = None;
                self.death.report_unavailable = false;
                self.death_reset_commands = true;
                self.cancel_world_gameplay_requests();
                self.daily_reward.pending = false;
                self.target_walk.pending = false;
                self.target_walk.response = None;
                self.target_walk.feedback = None;
                oteryn_client_ui::target_move::cancel(&mut self.target_walk);
            }
            if self.death.dead && !dead {
                self.death.refresh = true;
            }
            self.death.dead = dead;
            self.death.respawned = !dead;
        }
        self.vitals = Some(vitals);
    }
}

impl PlayLink {
    /// The acknowledged respawn is still waiting for the session to drain old commands.
    pub(in crate::play) fn death_reset_pending(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.death_reset_commands
            && !mailbox.death.dead
            && !mailbox.death.awaiting_acknowledgement()
            && !mailbox.scope_pending
    }
}

impl PlayView {
    #[cfg(bevy_shell)]
    pub fn death_sequence(&self) -> u64 {
        self.death.deaths
    }

    /// Acknowledge only the displayed death, after respawn and its pending details.
    /// This is local presentation state, never a synthetic respawn request.
    pub fn acknowledge_death(&mut self, link: &PlayLink) -> bool {
        let mut mailbox = lock(&link.mailbox);
        if mailbox.death.dead
            || mailbox.death.waiting_for_details()
            || self.death.waiting_for_details()
            || !self.death.awaiting_acknowledgement()
            || self.death.deaths != mailbox.death.deaths
        {
            return false;
        }
        mailbox.death.acknowledged = mailbox.death.deaths;
        mailbox.connection.marks_poll.demand_refresh();
        self.death = mailbox.death.clone();
        true
    }

    /// Ok in the death window: the window closes at once and play goes on as soon as the server
    /// has brought the character back.
    #[cfg(bevy_shell)]
    pub fn accept_death(&mut self, link: &PlayLink) {
        if !self.death.awaiting_acknowledgement() {
            return;
        }
        let deaths = self.death.deaths;
        self.death.accepted = deaths;
        lock(&link.mailbox).death.accepted = deaths;
        self.acknowledge_death(link);
    }

    pub(in crate::play) fn project_death(&mut self, link: &PlayLink) -> Result<(), BatchError> {
        if self.death.awaiting_acknowledgement() && self.death.accepted() {
            self.acknowledge_death(link);
        }
        let (state, blocked) = {
            let mailbox = lock(&link.mailbox);
            (mailbox.death.clone(), mailbox.world_input_blocked())
        };
        if state.deaths != self.death.deaths {
            self.inputs.clear();
            self.steps.wanted = None;
            self.cursor_spell = None;
            self.in_flight = false;
            self.scene.clear_target()?;
            self.movement = Default::default();
            self.combat_line = None;
        }
        if blocked {
            self.in_flight = false;
        }
        self.death = state;
        self.death.dead = blocked;
        Ok(())
    }
}

impl Outbox {
    pub(in crate::play) fn death_protection_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.death.clear_receipt();
        mailbox.death.protection_refused = false;
        mailbox.death.selected = selected;
        mailbox.death.refresh = selected;
        mailbox.death.pending = false;
    }
    pub(in crate::play) fn death_report_extensions(
        &self,
        report: bool,
        occurrence: bool,
        outcome: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.death.report_selected = report;
        mailbox.death.report_retried = false;
        mailbox.death.report_failure = None;
        mailbox.death.report_unavailable = false;
        mailbox.death.outcome_selected = report && outcome;
        mailbox.death.losses = None;
        mailbox.death.mitigation = None;
        mailbox.death.retained_report_queried = false;
        mailbox.death.occurrence_selected = occurrence;
        mailbox.death.occurrence_query = None;
        mailbox.death.occurrence_failure = None;
        mailbox.death.occurrence_unavailable = false;
        mailbox.death.report = None;
        mailbox.death.occurrence = None;
    }

    pub(in crate::play) fn death_report_result(&self, result: &GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        mailbox.death.pending = false;
        if mailbox.death.query_death != mailbox.death.deaths || mailbox.death.dead {
            return;
        }
        mailbox.death.report_finished = true;
        let decoded = ReplyFailure::decode(result, |payload| {
            let (payload, mitigation) = match payload {
                [2, blessed @ 0..=1, percent @ (0..=80 | 255), rest @ ..]
                    if mailbox.death.outcome_selected && rest.first() == Some(&1) =>
                {
                    (
                        rest,
                        Some((*blessed == 1, (*percent != 255).then_some(*percent))),
                    )
                }
                _ => (payload, None),
            };
            oteryn_client_ui::death_outcome::decode(payload, mailbox.death.outcome_selected)
                .map(|(reply, outcome)| (reply, outcome, mitigation))
        });
        mailbox.death.report_unavailable = false;
        let (reply, outcome, mitigation) = match decoded {
            Ok(decoded) => decoded,
            Err(failure) => {
                mailbox.death.report_failure = Some(failure);
                mailbox.death.refresh = false;
                return;
            }
        };
        mailbox.death.report_failure = None;
        let Some(report) = reply.0 else {
            mailbox.death.report_unavailable = true;
            return;
        };
        let occurrence = report.protection.occurrence;
        let matches_death = match mailbox.death.observed {
            ObservedDeath::Unobserved => mailbox.death.has_receipt(occurrence),
            observed => observed.accepts_receipt(occurrence),
        };
        if matches_death {
            mailbox.death.accept_protection(report.protection);
            // Capture only a matching receipt for an observed death, never a retained login report.
            if !matches!(mailbox.death.observed, ObservedDeath::Unobserved)
                && matches!(report.death_type, DeathType::Pve | DeathType::Pvp)
            {
                mailbox.capture_observations.confirmed_death =
                    Some((mailbox.death.deaths, report.death_type == DeathType::Pvp));
            }
            mailbox.death.report = Some((report.death_type, report.experience_lost));
            mailbox.death.mitigation = mitigation;
            mailbox.death.losses = outcome.map(|outcome| {
                let available = &mailbox.cyclopedia_character.items.names;
                let mut items = ItemSummary::default();
                items.names.extend(outcome.items.iter().filter_map(|item| {
                    available
                        .get_key_value(&item.item_type)
                        .map(|(key, name)| (key.clone(), name.clone()))
                }));
                Arc::new((outcome, items))
            });
        }
    }

    pub(in crate::play) fn death_occurrence_result(&self, result: &GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        let death = &mut mailbox.death;
        death.pending = false;
        if death.query_death != death.deaths || death.dead {
            return;
        }
        let Some((id, OccurrenceQuery::Pending)) = death.occurrence_query else {
            return;
        };
        death.occurrence_query = Some((id, OccurrenceQuery::Finished));
        match ReplyFailure::decode(result, DeathOccurrenceReply::decode) {
            Ok(DeathOccurrenceReply(reply)) => {
                death.occurrence_unavailable = reply.is_none();
                death.occurrence = reply.filter(|value| value.occurrence == id);
            }
            Err(failure) => death.occurrence_failure = Some(failure),
        }
    }

    pub(in crate::play) fn death_protection_result(&self, result: &GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        let death = &mut mailbox.death;
        death.pending = false;
        if death.query_death != death.deaths || death.dead {
            return;
        }
        if accepted(result)
            && let Some(reply) = oteryn_client_ui::death_protection::decode(&result.payload)
        {
            death.protection_refused = false;
            match reply.0 {
                Some(receipt) if death.observed.accepts_receipt(receipt.occurrence) => {
                    death.accept_protection(receipt);
                }
                None if matches!(death.observed, ObservedDeath::Unobserved) => {
                    death.clear_receipt()
                }
                _ => {}
            }
        } else if result.status == CommandStatus::Rejected {
            death.protection_refused = true;
        }
    }
    /// Discard pending world actions on death, even if respawn arrived before the next poll.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn death_command(
        &self,
        commands: &mut UnboundedReceiver<PlayCommand>,
    ) -> Result<PlayCommand, TryRecvError> {
        let mut mailbox = lock(&self.0);
        receive_command(&mut mailbox, commands)
    }
}

fn accepted(result: &GatedCommandResult) -> bool {
    matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}

impl DeathState {
    /// The session stopped this query before its answer: the next poll asks again. A query the
    /// server left `unanswered` is not repeated by itself.
    pub(in crate::play) fn query_dropped(&mut self, route: FeatureRoute, unanswered: bool) {
        if !std::mem::take(&mut self.pending) {
            return;
        }
        if unanswered {
            match (route, &mut self.occurrence_query) {
                (FeatureRoute::DeathOccurrence, Some((_, query))) => {
                    *query = OccurrenceQuery::Finished;
                    self.occurrence_failure = Some(ReplyFailure::Unanswered);
                }
                (FeatureRoute::DeathReport, _) => {
                    self.report_finished = true;
                    self.report_failure = Some(ReplyFailure::Unanswered);
                }
                _ => {}
            }
            return;
        }
        if route == FeatureRoute::DeathOccurrence {
            if let Some((_, query @ OccurrenceQuery::Pending)) = &mut self.occurrence_query {
                *query = OccurrenceQuery::Due;
            }
            return;
        }
        self.refresh = self.selected;
        if route == FeatureRoute::DeathReport {
            self.retained_report_queried = false;
            self.report_retried = false;
        }
    }
}

impl Mailbox {
    pub(in crate::play) fn retire_death_scope(&mut self) {
        self.death.pending = false;
        self.death.occurrence_query = self
            .death
            .occurrence_query
            .filter(|(_, query)| matches!(query, OccurrenceQuery::Finished));
        self.death.refresh = self.death.selected;
    }
}

pub(in crate::play) fn receive_command(
    mailbox: &mut Mailbox,
    commands: &mut UnboundedReceiver<PlayCommand>,
) -> Result<PlayCommand, TryRecvError> {
    if mailbox.activity_reset_commands {
        while let Ok(command) = mailbox.next_command(commands) {
            if matches!(command, PlayCommand::Logout) && mailbox.logout_pending() {
                mailbox.activity_reset_commands = false;
                return Ok(command);
            }
            mailbox.settle_retired_scope(command);
        }
        mailbox.activity_reset_commands = false;
    }
    let blocked = mailbox.world_input_blocked();
    let death = &mut mailbox.death;
    if !death.dead
        && !death.pending
        && let Some((id, OccurrenceQuery::Due)) = death.occurrence_query
    {
        death.occurrence_query = Some((id, OccurrenceQuery::Pending));
        death.pending = true;
        death.query_death = death.deaths;
        return Ok(PlayCommand::Feature(
            oteryn_client_ui::combat_occurrences::request_death_occurrence(),
        ));
    }
    if death.selected && !death.dead && !death.pending {
        let committed = matches!(death.observed, ObservedDeath::Committed(_));
        // For observed deaths, wait for authoritative respawn. A failed report can
        // retry once after a refresh while the player is still viewing that death.
        let retained_report_due = matches!(death.observed, ObservedDeath::Unobserved)
            && !death.retained_report_queried
            && death.protection.is_some();
        let report_retry_due = committed
            && death.refresh
            && death.awaiting_acknowledgement()
            && death.report_failure.is_some()
            && !death.report_retried;
        if death.report_selected
            && (retained_report_due || (committed && !death.report_finished) || report_retry_due)
        {
            death.report_retried |= report_retry_due;
            death.retained_report_queried |= retained_report_due;
            death.refresh = false;
            death.pending = true;
            death.query_death = death.deaths;
            let mut query = oteryn_client_ui::death_and_blessings::request_death_report();
            if death.outcome_selected && !report_retry_due {
                query.payload.push(1);
            }
            return Ok(PlayCommand::Feature(query));
        }
        // Keep the history lookup and refreshes for a known committed death.
        if death.refresh
            && (matches!(death.observed, ObservedDeath::Unobserved)
                || (committed && !(death.report_selected && death.awaiting_acknowledgement())))
        {
            death.refresh = false;
            death.pending = true;
            death.query_death = death.deaths;
            return Ok(PlayCommand::Feature(
                oteryn_client_runtime::raw_feature::FeatureCommand {
                    capability: 382,
                    kind: 664,
                    payload: Vec::new(),
                },
            ));
        }
    }
    loop {
        let command = match mailbox.next_command(commands) {
            Ok(command) => command,
            Err(error) => {
                mailbox.death_reset_commands = false;
                return Err(error);
            }
        };
        if blocked && mailbox.discard_blocked_world_exchange(&command) {
            continue;
        }
        let world_input = matches!(
            command,
            PlayCommand::TargetWalk(_)
                | PlayCommand::Combat(_)
                | PlayCommand::BarCast(..)
                | PlayCommand::StopAttacking(_)
                | PlayCommand::DailyReward(_)
                | PlayCommand::Battle(_)
                | PlayCommand::WorldContext(_)
                | PlayCommand::MovementSpeech(_)
                | PlayCommand::ContainerView(
                    oteryn_session::container_tree::ContainerViewIntent::Open { .. }
                )
        );
        use oteryn_session::{
            actor_spell_v2, container_batch, creature_push, hotkey_equip, item_rotate, quick_loot,
            target_move,
        };
        let feature_input = matches!(&command, PlayCommand::Feature(request) if matches!((request.capability, request.kind),
            (actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2, actor_spell_v2::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2)
            | (item_rotate::CAPABILITY_ITEM_ROTATE_V1, item_rotate::COMMAND_TYPE_ITEM_ROTATE)
            | (container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1, container_batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE)
            | (container_batch::CAPABILITY_STASH_CONTAINER_V1, container_batch::COMMAND_TYPE_STASH_CONTAINER)
            | (quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1, quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE)));
        let control = matches!(&command, PlayCommand::ServerMechanic(request) if matches!(request.capability,
            target_move::CAPABILITY_TARGET_MOVE_V1
            | creature_push::CAPABILITY_CREATURE_PUSH_V1
            | hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1));
        if !blocked || !(world_input || control || feature_input) {
            return Ok(command);
        }
        mailbox.settle_unsent(command, crate::play::mailbox::logout::unsent::Fate::NotSent);
        mailbox.cancel_world_gameplay_requests();
    }
}

impl PlayLink {
    pub(crate) fn combat_capture_facts(&self) -> crate::screenshots::CombatCaptureFacts {
        lock(&self.mailbox).combat_capture
    }
    /// Live session counters for opt-in desktop captures, read under the mailbox lock.
    pub fn screenshot_facts(&self) -> crate::screenshots::Facts {
        let mailbox = lock(&self.mailbox);
        crate::screenshots::Facts {
            level: mailbox
                .skill_progress
                .complete
                .as_ref()
                .map(|value| value.level),
            deaths: mailbox.death.deaths,
            achievement: mailbox
                .achievement_notices
                .watermark
                .map(|value| value.fact_count),
        }
    }
}
