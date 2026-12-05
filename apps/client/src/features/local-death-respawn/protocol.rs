//! Own-vitals death lifecycle with explicit acknowledgement after server respawn.
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, PlayLink, PlayView,
    mailbox::{Mailbox, lock},
};
use oteryn_renderer::BatchError;
use oteryn_session::{
    ActorVitals, CommandStatus, GatedCommandResult, SessionEvent,
    death_protection::{DeathOccurrence, DeathOccurrenceReply, DeathType},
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

#[derive(Debug, Clone, Default)]
pub(crate) struct DeathState {
    pub(crate) dead: bool,
    deaths: u64,
    acknowledged: u64,
    respawned: bool,
    receipt_before: Option<[u8; 16]>,
    query_death: u64,
    details_death: Option<u64>,
    selected: bool,
    report_selected: bool,
    report_finished: bool,
    report_retried: bool,
    pub(super) report_failure: Option<ReplyFailure>,
    retained_report_queried: bool,
    outcome_selected: bool,
    loss_notice: Option<Arc<str>>,
    occurrence_selected: bool,
    occurrence_query: Option<([u8; 16], OccurrenceQuery)>,
    pub(super) occurrence_failure: Option<ReplyFailure>,
    report: Option<(DeathType, u64)>,
    occurrence: Option<DeathOccurrence>,
    pending: bool,
    refresh: bool,
    pub(super) protection_refused: bool,
    pub(in crate::play) protection: Option<oteryn_client_ui::death_protection::DeathProtection>,
}

impl DeathState {
    fn accept_protection(
        &mut self,
        protection: Option<oteryn_client_ui::death_protection::DeathProtection>,
        report: Option<(DeathType, u64)>,
    ) {
        self.occurrence = self.occurrence.filter(|receipt| {
            protection
                .as_ref()
                .is_some_and(|value| value.occurrence == receipt.occurrence)
        });
        if self.query_death == self.deaths && !self.dead {
            self.details_death = Some(self.deaths);
            if self.occurrence_selected
                && self.occurrence.is_none()
                && let Some(value) = &protection
                && Some(value.occurrence) != self.receipt_before
                && !self.occurrence_query.is_some_and(|(id, _)| id == value.occurrence)
            {
                self.occurrence_query = Some((value.occurrence, OccurrenceQuery::Due));
                self.occurrence_failure = None;
            }
        }
        self.protection_refused = false;
        self.protection = protection;
        self.report = report;
    }

    pub(in crate::play) fn receipt_notice(
        &self,
        receipt: &oteryn_client_ui::death_protection::DeathProtection,
    ) -> String {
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
    pub(in crate::play) fn respawned(&self) -> bool {
        self.respawned
    }
    pub(super) fn waiting_for_details(&self) -> bool {
        (self.report_selected && !self.report_finished)
            || matches!(
                self.occurrence_query,
                Some((_, OccurrenceQuery::Due | OccurrenceQuery::Pending))
            )
    }
    pub(in crate::play) fn legacy_protection_selected(&self) -> bool {
        self.selected && !self.report_selected
    }
    pub(super) fn loss_notice(&self) -> Option<&str> {
        self.loss_notice.as_deref()
    }

    pub(in crate::play) fn current_protection(
        &self,
    ) -> Option<&oteryn_client_ui::death_protection::DeathProtection> {
        self.protection.as_ref().filter(|receipt| {
            self.details_death == Some(self.deaths)
                && Some(receipt.occurrence) != self.receipt_before
        })
    }
}

impl Mailbox {
    /// Refresh on actual server vitals events, including a coalesced death/respawn.
    /// The session loop also republishes cached vitals after commands: those must
    /// not schedule another query, otherwise query responses would feed themselves.
    pub(in crate::play) fn death_protection_events(
        &mut self,
        events: &[SessionEvent],
    ) {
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
    }

    fn cancel_death_gameplay_requests(&mut self) {
        self.battle.pending = false;
        self.battle.pending_command = None;
        self.reset_live_status();
        self.item_movement.pending = false;
        self.containers.bulk = Default::default();
        self.browse_field.pending = false;
        self.world_context.pending = false;
        self.world_context.clear_targeting();
        self.world_context.rune_targeting = false;
        #[cfg(bevy_shell)]
        {
            self.item_rotate.pending = false;
            self.managed_move.active = None;
        }
        use oteryn_client_ui::quick_loot::{Action, DestinationEdit};
        if matches!(self.discovery.loot.pending, Some(Action::Managed(DestinationEdit::Distribute(_)))) {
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
                self.death.receipt_before =
                    self.death.protection.as_ref().map(|value| value.occurrence);
                self.death.details_death = None;
                self.death.protection_refused = false;
                self.death.report_finished = false;
                self.death.report_retried = false;
                self.death.report_failure = None;
                self.death.occurrence_query = None;
                self.death.occurrence_failure = None;
                self.death_reset_commands = true;
                self.cancel_death_gameplay_requests();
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
    #[cfg(feature = "bevy-shell")]
    pub(crate) fn death_sequence(&self) -> u64 {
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
        self.death = mailbox.death.clone();
        true
    }

    pub(in crate::play) fn project_death(&mut self, link: &PlayLink) -> Result<(), BatchError> {
        let (state, blocked) = {
            let mailbox = lock(&link.mailbox);
            (mailbox.death.clone(), mailbox.world_input_blocked())
        };
        if state.deaths != self.death.deaths {
            self.inputs.clear();
            self.cursor_spell = None;
            self.in_flight = false;
            self.scene.clear_target()?;
            self.target_walk_feedback = None;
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
        mailbox.death.protection = None;
        mailbox.death.protection_refused = false;
        mailbox.death.selected = selected;
        mailbox.death.refresh = selected;
        mailbox.death.pending = false;
    }
    pub(in crate::play) fn death_report_extensions(&self, report: bool, occurrence: bool, outcome: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.death.report_selected = report;
        mailbox.death.report_retried = false;
        mailbox.death.report_failure = None;
        mailbox.death.outcome_selected = report && outcome;
        mailbox.death.loss_notice = None;
        mailbox.death.retained_report_queried = false;
        mailbox.death.occurrence_selected = occurrence;
        mailbox.death.occurrence_query = None;
        mailbox.death.occurrence_failure = None;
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
            oteryn_client_ui::death_outcome::decode(payload, mailbox.death.outcome_selected)
        });
        let (reply, outcome) = match decoded {
            Ok(decoded) => decoded,
            Err(failure) => {
                mailbox.death.report_failure = Some(failure);
                mailbox.death.refresh = false;
                return;
            }
        };
        mailbox.death.report_failure = None;
        mailbox.death.loss_notice = outcome.as_ref().map(|outcome| {
            super::view::loss_notice(outcome, &mailbox.cyclopedia_character.items).into()
        });
        if let Some(report) = reply.0 {
            mailbox.death.accept_protection(
                Some(report.protection),
                Some((report.death_type, report.experience_lost)),
            );
        } else {
            mailbox.death.accept_protection(None, None);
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
            Ok(DeathOccurrenceReply(reply)) => death.occurrence = reply,
            Err(failure) => death.occurrence_failure = Some(failure),
        }
    }

    pub(in crate::play) fn death_protection_result(&self, result: &GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        let death = &mut mailbox.death;
        death.pending = false;
        if accepted(result)
            && let Some(reply) = oteryn_client_ui::death_protection::decode(&result.payload)
        {
            // A background protection refresh can return the same immutable receipt.
            let same_receipt = reply.0 == death.protection;
            let report = death.report.filter(|_| same_receipt);
            if !same_receipt {
                death.loss_notice = None;
            }
            death.accept_protection(reply.0, report);
        } else if result.status == CommandStatus::Rejected
            && death.query_death == death.deaths
            && !death.dead
        {
            death.protection_refused = true;
        }
    }
    /// Discard pending world actions on death, even if respawn arrived before the next poll.
    #[cfg(test)]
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

pub(in crate::play) fn receive_command(
    mailbox: &mut Mailbox,
    commands: &mut UnboundedReceiver<PlayCommand>,
) -> Result<PlayCommand, TryRecvError> {
    if mailbox.activity_reset_commands {
        while commands.try_recv().is_ok() {}
        mailbox.cancel_activity_requests();
        mailbox.death.pending = false;
        mailbox.death.occurrence_query = mailbox
            .death
            .occurrence_query
            .filter(|(_, query)| matches!(query, OccurrenceQuery::Finished));
        mailbox.death.refresh = mailbox.death.selected;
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
        return Ok(PlayCommand::Feature(
            oteryn_client_ui::combat_occurrences::request_death_occurrence(),
        ));
    }
    if death.selected && !death.dead && !death.pending {
        // Enrich the retained receipt before polling ordinary commands.
        // For observed deaths, wait for authoritative respawn. A failed report can
        // retry once after a refresh while the player is still viewing that death.
        let retained_report_due =
            death.deaths == 0 && !death.retained_report_queried && death.protection.is_some();
        let report_retry_due = death.refresh
            && death.awaiting_acknowledgement()
            && death.report_failure.is_some()
            && !death.report_retried;
        if death.report_selected
            && (retained_report_due || death.query_death != death.deaths || report_retry_due)
        {
            death.report_retried |= report_retry_due;
            death.retained_report_queried |= retained_report_due;
            death.refresh = false;
            death.pending = true;
            death.query_death = death.deaths;
            return Ok(PlayCommand::Feature(
                oteryn_client_ui::death_and_blessings::request_death_report(),
            ));
        }
        // Keep the admission baseline and legacy refreshes. While a report-capable
        // death screen is open, only its own report may supply details.
        if death.refresh && !(death.report_selected && death.awaiting_acknowledgement()) {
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
        let command = match commands.try_recv() {
            Ok(command) => command,
            Err(error) => {
                mailbox.death_reset_commands = false;
                return Err(error);
            }
        };
        let world_input = matches!(
            command,
            PlayCommand::Step(_)
                | PlayCommand::TargetWalk(_)
                | PlayCommand::Combat(_)
                | PlayCommand::BarCast(..)
                | PlayCommand::StopAttacking(_)
                | PlayCommand::DailyReward(_)
                | PlayCommand::Battle(_)
                | PlayCommand::MoveItem(_)
                | PlayCommand::MoveContents(_)
                | PlayCommand::MoveContainerContents(_)
                | PlayCommand::BrowseFieldMove(_)
                | PlayCommand::WorldContext(_)
                | PlayCommand::MovementSpeech(_)
        );
        use oteryn_session::{container_batch, item_rotate, quick_loot};
        let feature_input = matches!(&command, PlayCommand::Feature(request) if matches!((request.capability, request.kind),
            (item_rotate::CAPABILITY_ITEM_ROTATE_V1, item_rotate::COMMAND_TYPE_ITEM_ROTATE)
            | (container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1, container_batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE)
            | (quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1, quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE)));
        let movement_control = matches!(&command, PlayCommand::ServerMechanic(request) if matches!(request.capability, 64 | 82));
        if !blocked || !(world_input || movement_control || feature_input) {
            return Ok(command);
        }
        if matches!(command, PlayCommand::MovementSpeech(_)) {
            mailbox.chat_public.pending = false;
        }
        mailbox.cancel_death_gameplay_requests();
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
