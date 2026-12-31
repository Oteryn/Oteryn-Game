use crate::play::{Outbox, mailbox::lock};

#[path = "../0667-highscores-loyalty-v2/protocol.rs"]
mod loyalty_v2;

impl Outbox {
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn highscores_result(&self, response: &ServerMechanicResponse) {
        self.settle_fixture_feature(|command| matches!(command.capability, 9 | 507 | oteryn_session::highscores_catalogue::CAPABILITY_BATTLEYE), response);
    }

    pub(in crate::play) fn highscores_initialize(
        &self,
        selected: bool,
        loyalty: bool,
        loyalty_v2: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.highscores.selected = selected;
        mailbox.highscores.loyalty_selected = loyalty || loyalty_v2;
        mailbox.highscores.loyalty_v2_selected = loyalty_v2;
    }
    pub(in crate::play) fn highscores_catalogue_initialize(&self, selected: bool, battleye: bool) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.highscores;
        panel.catalogue_selected = selected;
        panel.catalogue_pending = false;
        panel.catalogue_loaded = false;
        panel.catalogue.clear();
        panel.battleye_selected = selected && battleye;
        panel.battleye.clear();
        if selected {
            panel.reply = None;
        } else {
            panel.world_type = None;
        }
    }
}

use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeRequest, ExchangeSlot, Release, unsent::Fate,
    },
};
use oteryn_client_runtime::{
    raw_feature::FeatureCommand,
    server_mechanic::{ServerMechanicCommand, ServerMechanicResponse},
};
use oteryn_client_ui::highscores::{self, HighscoresPanel};

fn refuse(panel: &mut HighscoresPanel, code: u32) {
    use oteryn_session::FoundationProtocolError as Code;
        if loyalty_v2::snapshot_expired(panel, code) {
            return;
        }
        let feedback = match code {
            code if code == Code::NotSupported.code() => {
                if panel.category == oteryn_client_ui::highscores_loyalty::LOYALTY_CATEGORY {
                    tr!("The server does not offer Loyalty highscores.")
                } else {
                    tr!("The server does not offer this highscores category.")
                }
            }
            code if code == Code::SnapshotExpired.code() => {
                tr!("The highscores snapshot expired. Refresh to start again.")
            }
            code if code == Code::PayloadLimitExceeded.code() => {
                tr!("The highscores reply is too large. Narrow your filters and retry.")
            }
            _ => tr!("The server refused the highscores query."),
        };
        oteryn_client_ui::highscores::refuse_query(panel, feedback);
}

fn apply(panel: &mut HighscoresPanel, response: &ServerMechanicResponse) {
        if oteryn_client_ui::highscores::loyalty_v2::is_active(panel) {
            oteryn_client_ui::highscores::loyalty_v2::apply_result(
                panel,
                response,
            );
        } else if panel.catalogue_selected {
            oteryn_client_ui::highscores_catalogue::apply_result(panel, response);
        } else {
            oteryn_client_ui::highscores::apply_result(panel, response);
        }
}

#[derive(Debug)]
struct HighscoresExchange {
    reservation: Option<HighscoresPanel>,
}

impl HighscoresExchange {
    fn request(
        command: ServerMechanicCommand,
        panel: HighscoresPanel,
        kind: ExchangeKind,
    ) -> ExchangeRequest {
        ExchangeRequest {
            kind,
            command: FeatureCommand {
                capability: command.capability,
                kind: command.command_type,
                payload: command.payload,
            },
            stamp: None,
            recovery: None,
            projection: Box::new(Self { reservation: Some(panel) }),
        }
    }
}

impl ExchangeProjection for HighscoresExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Highscores)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        if mailbox.highscores.pending {
            return false;
        }
        let Some(mut panel) = self.reservation.take() else {
            return false;
        };
        panel.open = mailbox.highscores.open;
        mailbox.highscores = panel;
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.highscores.selected && mailbox.highscores.pending
    }

    fn unanswered(&mut self, mailbox: &mut Mailbox) {
        highscores::refuse_query(&mut mailbox.highscores, Fate::Unknown.text());
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, _: bool) -> ExchangeReduction {
        let panel = &mut mailbox.highscores;
        match reply {
            ExchangeReply::Feature(reply) => apply(panel, &reply),
            ExchangeReply::CommandRefused { code, .. } => refuse(panel, code),
            _ => return ExchangeReduction::Applied,
        }
        let mut next = panel.clone();
        highscores::catalogue_continuation(&mut next).map_or(ExchangeReduction::Applied, |command| {
            ExchangeReduction::Continue(Self::request(command, next, ExchangeKind::ReadContinuation).into())
        })
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, _: ExchangeId, outcome: ExchangeOutcome, _: bool) {
        if !matches!(outcome, ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)) {
            let panel = &mut mailbox.highscores;
            panel.pending = false;
            panel.catalogue_pending = false;
            if outcome == ExchangeOutcome::Released(Release::QueueClosed) {
                highscores::refuse_query(panel, tr!("The session has ended"));
            } else if outcome == ExchangeOutcome::Released(Release::Unavailable) {
                highscores::refuse_query(panel, tr!("Unavailable in this session"));
            }
        }
    }
}

pub(super) fn request(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    action: highscores::Action,
) {
    let mut panel = mailbox.highscores.clone();
    let command = if panel.catalogue_selected {
        oteryn_client_ui::highscores_catalogue::request(&mut panel, action)
    } else {
        highscores::request(&mut panel, action)
    };
    if let Some(command) = command {
        mailbox.register_fifo_exchange(commands, HighscoresExchange::request(command, panel, ExchangeKind::Read));
    } else {
        mailbox.highscores.feedback = panel.feedback;
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn fixture_select_highscores(&self) {
        self.highscores_initialize(true, false, false);
    }
}
