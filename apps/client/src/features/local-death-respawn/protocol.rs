//! Own-vitals death lifecycle with explicit acknowledgement after server respawn.
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, PlayLink, PlayView,
    mailbox::{Mailbox, lock},
};
use oteryn_renderer::BatchError;
use oteryn_session::{ActorVitals, SessionEvent};
use tokio::sync::mpsc::{UnboundedReceiver, error::TryRecvError};

pub(in crate::play) fn event_actor_vitals(event: &SessionEvent) -> Option<&ActorVitals> {
    match event {
        SessionEvent::ActorVitals(delta) | SessionEvent::GiftOfLife { vitals: delta, .. } => {
            Some(&delta.value)
        }
        _ => None,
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
    pending: bool,
    refresh: bool,
    pub(in crate::play) protection: Option<oteryn_client_ui::death_protection::DeathProtection>,
}

impl DeathState {
    pub(in crate::play) fn awaiting_acknowledgement(&self) -> bool {
        self.deaths > self.acknowledged
    }
    pub(in crate::play) fn respawned(&self) -> bool {
        self.respawned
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
        self.world_context.targeting = None;
        self.world_context.rune_targeting = false;
    }

    pub(in crate::play) fn apply_death_vitals(&mut self, vitals: ActorVitals) {
        // An absent/default vitals snapshot is not a reported death.
        if vitals.max_health > 0 {
            let dead = vitals.health == 0;
            if dead && !self.death.dead {
                self.capture_attackers.clear();
                self.death.deaths = self.death.deaths.saturating_add(1);
                self.death.receipt_before =
                    self.death.protection.as_ref().map(|value| value.occurrence);
                self.death.details_death = None;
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
    /// Acknowledge only the displayed death, after the server restored health.
    /// This is local presentation state, never a synthetic respawn request.
    pub fn acknowledge_death(&mut self, link: &PlayLink) -> bool {
        let mut mailbox = lock(&link.mailbox);
        if mailbox.death.dead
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
        mailbox.death.selected = selected;
        mailbox.death.refresh = selected;
        mailbox.death.pending = false;
    }
    pub(in crate::play) fn death_protection_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.death.pending = false;
        if matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        ) && let Some(reply) = oteryn_client_ui::death_protection::decode(&result.payload)
        {
            if mailbox.death.query_death == mailbox.death.deaths && !mailbox.death.dead {
                mailbox.death.details_death = Some(mailbox.death.deaths);
            }
            mailbox.death.protection = reply.0;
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

pub(in crate::play) fn receive_command(
    mailbox: &mut Mailbox,
    commands: &mut UnboundedReceiver<PlayCommand>,
) -> Result<PlayCommand, TryRecvError> {
    if mailbox.activity_reset_commands {
        while commands.try_recv().is_ok() {}
        mailbox.cancel_activity_requests();
        mailbox.death.pending = false;
        mailbox.death.refresh = mailbox.death.selected;
        mailbox.activity_reset_commands = false;
    }
    let blocked = mailbox.world_input_blocked();
    if mailbox.death.selected
        && mailbox.death.refresh
        && !mailbox.death.dead
        && !mailbox.death.pending
    {
        mailbox.death.refresh = false;
        mailbox.death.pending = true;
        mailbox.death.query_death = mailbox.death.deaths;
        return Ok(PlayCommand::Feature(
            oteryn_client_runtime::raw_feature::FeatureCommand {
                capability: 382,
                kind: 664,
                payload: Vec::new(),
            },
        ));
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
        let movement_control = matches!(&command, PlayCommand::ServerMechanic(request) if matches!(request.capability, 64 | 82));
        if !blocked || !(world_input || movement_control) {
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
