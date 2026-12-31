use crate::combat_input::PlayCommand;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
    },
};
use oteryn_client_runtime::{
    party::{CommandStatus, PartyCommand, PartyResponse, party, shared_intent, shared_response},
    party_skull,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::party::{
    Intent, apply_operation, available_roster, prepare, unavailable_roster,
};
use oteryn_client_ui::party_membership_notices::take_refresh;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
enum PartyExchange {
    Roster {
        /// A periodic poll: it leaves the feedback of the player's last action in place.
        quiet: bool,
        automatic: Option<Instant>,
        dispatched_at: Option<Instant>,
    },
    Operation(PartyCommand),
    Reconcile {
        original: PartyCommand,
        confirmed: bool,
    },
    Icons(party::PartyResult),
}

fn raw(request: &PartyCommand) -> FeatureCommand {
    FeatureCommand {
        capability: party::CAPABILITY_PARTY_V1,
        kind: request.kind,
        payload: request.payload.clone(),
    }
}

fn accepted(status: CommandStatus) -> bool {
    matches!(
        status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) -> bool {
    let command = match prepare(&mailbox.party, intent) {
        Ok(command) => command,
        Err(feedback) => {
            mailbox.party.feedback = Some(feedback);
            return false;
        }
    };
    let exchange = if command.kind == party::COMMAND_TYPE_PARTY_QUERY {
        PartyExchange::Roster {
            quiet: false,
            automatic: None,
            dispatched_at: None,
        }
    } else {
        PartyExchange::Operation(command)
    };
    mailbox
        .register_fifo_exchange(commands, exchange.request())
        .is_some()
}

/// The periodic roster query of an open party window.
pub(in crate::play) fn poll(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    if !mailbox.party.selected || mailbox.party.pending.is_some() {
        return;
    }
    mailbox.register_fifo_exchange(
        commands,
        PartyExchange::Roster {
            quiet: true,
            automatic: None,
            dispatched_at: None,
        }
        .request(),
    );
}

pub(in crate::play) fn refresh_notice(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    now: Instant,
) {
    if !mailbox.party_notice_refresh.ready(&mailbox.party, now) {
        return;
    }
    mailbox.register_fifo_exchange(
        commands,
        PartyExchange::Roster {
            quiet: false,
            automatic: Some(now),
            dispatched_at: None,
        }
        .request(),
    );
}

impl PartyExchange {
    fn request(self) -> ExchangeRequest<ExchangeCommand> {
        let (kind, command) = match &self {
            Self::Roster { .. } => (ExchangeKind::Read, raw(&PartyCommand::query()).into()),
            Self::Operation(operation) => (
                ExchangeKind::Mutation,
                if let Some(enabled) = operation.shared_setting() {
                    ExchangeCommand::Chat(shared_intent(enabled))
                } else if matches!(
                    party::decode_party_intent(&operation.payload),
                    Ok(party::PartyIntent::Revoke(_))
                ) {
                    ExchangeCommand::FeatureRequiring {
                        command: raw(operation),
                        requires: party::CAPABILITY_PARTY_REVOKE_V1,
                    }
                } else {
                    raw(operation).into()
                },
            ),
            Self::Reconcile { .. } => (
                ExchangeKind::ReadContinuation,
                raw(&PartyCommand::query()).into(),
            ),
            Self::Icons(_) => (
                ExchangeKind::ReadContinuation,
                ExchangeCommand::FeatureRequiring {
                    command: FeatureCommand {
                        capability: party_skull::CAPABILITY_PARTY_SKULL_V1,
                        kind: party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
                        payload: Vec::new(),
                    },
                    requires: party::CAPABILITY_PARTY_REVOKE_V1,
                },
            ),
        };
        ExchangeRequest {
            kind,
            command,
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        }
    }

    fn matches_icons_view(mailbox: &Mailbox, expected: &party::PartyResult) -> bool {
        mailbox.shared_frontend
            && mailbox.party.selected
            && mailbox.party.open
            && mailbox.party.is_leader()
            && mailbox.party.state.as_ref() == Some(expected)
    }

    fn apply_operation(
        mailbox: &mut Mailbox,
        command: &PartyCommand,
        response: PartyResponse,
        follow_up: bool,
        current: bool,
    ) -> ExchangeReduction {
        let mut detached = oteryn_client_ui::party::PartyPanel::default();
        let panel = if current {
            &mut mailbox.party
        } else {
            &mut detached
        };
        let confirmed = apply_operation(panel, command, &response);
        if confirmed && let Some(feedback) = panel.feedback {
            mailbox
                .connection
                .notices
                .confirm(ExchangeSlot::Party, feedback);
        }
        if current && follow_up {
            ExchangeReduction::Continue(
                Self::Reconcile {
                    original: command.clone(),
                    confirmed,
                }
                .request(),
            )
        } else {
            ExchangeReduction::Applied
        }
    }

    fn apply_roster(
        mailbox: &mut Mailbox,
        response: GatedCommandResult,
    ) -> (bool, ExchangeReduction) {
        let response = PartyResponse {
            status: response.status,
            view: accepted(response.status).then(|| response.payload.clone()),
            operation: response.payload,
        };
        let applied = mailbox.apply_party_response(&response);
        let reduction = if applied
            && mailbox.party_icon_enrichment
            && let Some(state) = mailbox
                .party
                .state
                .as_ref()
                .filter(|state| Self::matches_icons_view(mailbox, state))
        {
            ExchangeReduction::Continue(Self::Icons(state.clone()).request())
        } else {
            ExchangeReduction::Applied
        };
        (applied, reduction)
    }
}

impl ExchangeProjection for PartyExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Party)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        if let Self::Icons(state) = self {
            return Self::matches_icons_view(mailbox, state);
        }
        let panel = &mut mailbox.party;
        // A player's request supersedes a roster query in flight, whose reply is then dropped.
        if !panel.selected
            || panel.busy()
            || panel.pending.is_some() && !matches!(self, Self::Operation(_))
        {
            return false;
        }
        panel.refresh_asked = false;
        match self {
            Self::Roster {
                quiet, automatic, ..
            } => {
                if let Some(now) = automatic {
                    if !take_refresh(panel, &mut mailbox.party_notice_refresh, *now) {
                        return false;
                    }
                } else if !*quiet {
                    panel.awaiting_shared_feedback = false;
                    panel.server_feedback = None;
                    panel.feedback = None;
                }
                panel.pending = Some(PartyCommand::query());
            }
            Self::Operation(command) => {
                if panel.pending.is_some() {
                    mailbox.party_notice_refresh.cancel_query();
                }
                panel.awaiting_shared_feedback = command.shared_setting().is_some();
                panel.server_feedback = None;
                panel.feedback = None;
                panel.pending = Some(command.clone());
            }
            Self::Reconcile { original, .. } => {
                panel.pending = Some(original.clone());
            }
            Self::Icons(_) => return false,
        }
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        match self {
            Self::Roster { .. } => mailbox
                .party
                .pending
                .as_ref()
                .is_some_and(|pending| pending.kind == party::COMMAND_TYPE_PARTY_QUERY),
            Self::Operation(command)
            | Self::Reconcile {
                original: command, ..
            } => mailbox.party.pending.as_ref() == Some(command),
            Self::Icons(state) => Self::matches_icons_view(mailbox, state),
        }
    }

    fn ordered_dispatch_started(&mut self) {
        if let Self::Roster {
            automatic: Some(_),
            dispatched_at,
            ..
        } = self
        {
            *dispatched_at = Some(Instant::now());
        }
    }

    fn retry_after_refusal(&self, _: &Mailbox, sent: bool) -> bool {
        !sent
            || !matches!(
                self,
                Self::Roster {
                    automatic: Some(_),
                    ..
                }
            )
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        match (self, reply) {
            (Self::Roster { quiet, .. }, ExchangeReply::Feature(reply)) if current => {
                let quiet = *quiet && !mailbox.party.refresh_asked;
                let held = quiet.then_some(mailbox.party.feedback);
                let accepted = accepted(reply.status);
                let (applied, reduction) = Self::apply_roster(mailbox, reply);
                let refused = !accepted || !applied;
                if let Some(held) = held {
                    if refused {
                        mailbox.party.refresh_feedback = mailbox.party.feedback.map(str::to_owned);
                    }
                    mailbox.party.feedback = held;
                    if !refused {
                        available_roster(&mut mailbox.party);
                    }
                }
                reduction
            }
            (Self::Operation(command), ExchangeReply::Chat(outcome)) => Self::apply_operation(
                mailbox,
                command,
                shared_response(&outcome, None),
                true,
                current,
            ),
            (Self::Operation(command), ExchangeReply::Feature(reply)) => {
                let follow_up = accepted(reply.status);
                Self::apply_operation(
                    mailbox,
                    command,
                    PartyResponse {
                        status: reply.status,
                        operation: reply.payload,
                        view: None,
                    },
                    follow_up,
                    current,
                )
            }
            (Self::Reconcile { confirmed, .. }, ExchangeReply::Feature(reply)) if current => {
                let roster = accepted(reply.status)
                    .then(|| party::decode_party_result(&reply.payload).ok())
                    .flatten();
                if let Some(roster) = roster {
                    let shown = roster.disposition == party::PartyDisposition::Ok;
                    let answer = mailbox.party.feedback;
                    mailbox.apply_party_reconciliation(roster);
                    if !shown {
                        // The roster query failed; the answer to the action itself stays.
                        mailbox.party.feedback = answer;
                        if *confirmed {
                            unavailable_roster(&mut mailbox.party);
                        }
                    }
                } else if *confirmed {
                    unavailable_roster(&mut mailbox.party);
                }
                ExchangeReduction::Applied
            }
            (Self::Icons(_), ExchangeReply::Feature(reply)) if current => {
                if accepted(reply.status)
                    && let Ok(icons) = party_skull::decode_party_icons(&reply.payload)
                {
                    oteryn_client_ui::party::replace_outgoing_invitations(
                        &mut mailbox.party,
                        &icons,
                    );
                }
                ExchangeReduction::Applied
            }
            _ => ExchangeReduction::Applied,
        }
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        if matches!(self, Self::Icons(_))
            || !self.current(mailbox, id)
            || matches!(
                outcome,
                ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
            )
        {
            return;
        }
        mailbox.party.pending = None;
        if let ExchangeOutcome::Released(reason) = outcome {
            if let Self::Roster {
                automatic: Some(_),
                dispatched_at,
                ..
            } = self
            {
                if sent {
                    let retry_from = dispatched_at.unwrap_or_else(Instant::now);
                    if mailbox.party_notice_refresh.finish_query(false, retry_from) {
                        mailbox.party.refresh_feedback = Some(lfmt!(
                            "Automatic party refresh failed. Refresh the party window to retry. {}",
                            tr!("The server refused the party request")
                        ));
                    }
                } else {
                    mailbox.party_notice_refresh.cancel_query();
                }
            } else if let Self::Reconcile {
                confirmed: true, ..
            } = self
            {
                unavailable_roster(&mut mailbox.party);
            } else if matches!(self, Self::Operation(_)) {
                mailbox.party.awaiting_shared_feedback = false;
            }
            if matches!(
                self,
                Self::Roster {
                    automatic: Some(_),
                    ..
                }
            ) {
                return;
            }
            match reason {
                Release::QueueClosed => mailbox.party.feedback = Some(tr!("The session has ended")),
                Release::Unavailable => {
                    mailbox.party.feedback = Some(tr!("Parties are unavailable in this session"))
                }
                Release::Uncertain if matches!(self, Self::Operation(_)) => {
                    mailbox.party.feedback =
                        Some(tr!("The current party view is unavailable; refresh again"));
                }
                _ => {}
            }
        }
    }
}
