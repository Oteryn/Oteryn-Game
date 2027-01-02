use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    pub(in crate::play) fn analyser_boss_rewards_result(
        &self,
        response: &oteryn_client_runtime::boss_rewards::BossRewardsResponse,
    ) {
        let mut guard = lock(&self.0);
        let mailbox = &mut *guard;
        oteryn_client_ui::analyser::bosses::observe(
            &mut mailbox.analyser,
            &mailbox.boss_encounter,
            response,
        );
    }
    pub(in crate::play) fn analyser_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_session::GatedCommandResult,
    ) {
        use oteryn_session::{
            analyser_catalogue::COMMAND_TYPE_ANALYSER_NPC_PRICES, analyser_party::*,
        };
        match command.kind {
            734 => self.analyser_catalogue_result(result),
            COMMAND_TYPE_ANALYSER_PARTY_QUERY => {
                oteryn_client_ui::analyser::party::result(&mut lock(&self.0).analyser, result)
            }
            COMMAND_TYPE_ANALYSER_PARTY_RESET
            | COMMAND_TYPE_ANALYSER_PARTY_INTERVAL
            | COMMAND_TYPE_ANALYSER_PARTY_VALUATION => {
                oteryn_client_ui::analyser::party::interval_result(
                    &mut lock(&self.0).analyser,
                    result,
                )
            }
            COMMAND_TYPE_ANALYSER_NPC_PRICES => {
                oteryn_client_ui::analyser::protocol::npc_prices_result(
                    &mut lock(&self.0).analyser,
                    result,
                );
            }
            _ => {}
        }
    }

    pub(in crate::play) async fn exchange_party_hunt_reset(
        &self,
        session: &mut impl crate::play::Stepper,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        use crate::play::mailbox::outcome_notices::{Attempt, Receipt};
        use oteryn_session::{
            CommandStatus, ResumeReceipt, SessionError, analyser_party::HuntInterval,
        };

        let kind = ResumeReceipt::PartyHuntReset;
        let Some(key) = session
            .receipt_resume_available(kind)
            .then(|| session.next_receipt_key())
            .flatten()
        else {
            return session.feature(command).await;
        };
        let progress = lock(&self.0).receipt_progress();
        let mut attempt = Attempt::new(&self.0, Receipt::PartyHuntReset, key, progress.clone());
        let error = match session.feature_exchange(command, None, &progress).await {
            Ok(reply)
                if reply.status == CommandStatus::Rejected
                    || reply.status == CommandStatus::Accepted
                        && HuntInterval::decode(&reply.payload).is_ok() =>
            {
                attempt.settle();
                return Ok(reply);
            }
            Ok(_) => SessionError::SessionUnusable,
            Err(error) => error,
        };
        // The receipt lookup replaces this transport, which a given-up answer leaves usable.
        if !matches!(error, SessionError::LogoutInterrupted { .. })
            && progress.command_id() == Some(key.original_command_id.get())
            && let Ok(Some(reply)) = session.recover_receipt(kind, key).await
        {
            use oteryn_session::refusal_detail::{
                CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1,
            };
            let detail = (session.feature_selected(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
                && session.feature_selected(CAPABILITY_REFUSAL_DETAIL_V1))
                .then(|| oteryn_client_ui::analyser::protocol::refusal_feedback(reply.status, &reply.payload))
                .flatten();
            let message = if let Some(detail) = detail {
                Some(detail)
            } else if reply.payload.is_empty() {
                Some(tr!("The party hunt reset did not complete."))
            } else if HuntInterval::decode(&reply.payload).is_ok() {
                self.analyser_result(command, &reply);
                Some(tr!("Party hunt reset confirmed."))
            } else {
                None
            };
            if let Some(message) = message {
                let mut mailbox = lock(&self.0);
                attempt.settle_in(&mut mailbox);
                Receipt::report(&mut mailbox, message);
            }
        }
        Err(error)
    }

    pub fn analyser_catalogue_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        oteryn_client_ui::analyser::protocol::catalogue_result(&mut lock(&self.0).analyser, result);
    }

    pub(in crate::play) fn analyser_initialize_for_session(
        &self,
        session: &impl crate::play::Stepper,
    ) {
        use oteryn_session::{
            analyser_catalogue::CAPABILITY_ANALYSER_NPC_PRICES_V1,
            analyser_party::{
                CAPABILITY_ANALYSER_PARTY_INTERVAL_V1, CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
            },
        };
        self.analyser_initialize_with(
            session.feature_selected(10),
            oteryn_client_ui::analyser::Capabilities {
                party_interval: session.feature_selected(CAPABILITY_ANALYSER_PARTY_INTERVAL_V1),
                party_valuation: session.feature_selected(CAPABILITY_ANALYSER_PARTY_VALUATION_V1),
                npc_prices: session.feature_selected(CAPABILITY_ANALYSER_NPC_PRICES_V1),
            },
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn analyser_initialize(&self, selected: bool) {
        self.analyser_initialize_with(selected, Default::default());
    }

    fn analyser_initialize_with(
        &self,
        selected: bool,
        capabilities: oteryn_client_ui::analyser::Capabilities,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.analyser = oteryn_client_ui::analyser::Panel {
            selected,
            capabilities,
            ..mailbox.analyser.take_preferences()
        };
        #[cfg(bevy_shell)]
        mailbox.bind_analyser_dismissals();
    }
}

pub(in crate::play) fn reduce(
    mailbox: &mut crate::play::mailbox::Mailbox,
    events: &[oteryn_session::SessionEvent],
) {
    use oteryn_session::SessionEvent;
    for event in events {
        match event {
            SessionEvent::AnalyserFacts(delta) => {
                for fact in &delta.value {
                    mailbox.combat_capture.observe(
                        fact,
                        &mut mailbox.capture_player_hits,
                        None,
                    );
                }
                oteryn_client_ui::analyser::protocol::apply(&mut mailbox.analyser, &delta.value)
            }
            SessionEvent::AnalyserAttributedFacts(delta) => {
                for fact in &delta.value {
                    mailbox.combat_capture.observe(
                        &fact.fact,
                        &mut mailbox.capture_player_hits,
                        fact.attacker,
                    );
                }
                oteryn_client_ui::analyser::protocol::apply(
                    &mut mailbox.analyser,
                    &oteryn_client_ui::analyser_hit_attribution::plain_facts(&delta.value),
                );
                let attacking = mailbox
                    .battle
                    .combat
                    .is_some_and(|combat| combat.target.is_some());
                if oteryn_client_ui::analyser_hit_attribution::own_hit_flash(
                    &delta.value,
                    attacking,
                ) {
                    mailbox.pushed.own_hit_flash = true;
                }
                mailbox.pushed.mark_attackers(
                    oteryn_client_ui::analyser_hit_attribution::attackers(&delta.value),
                );
            }
            SessionEvent::ServerMessage(delta) => {
                if let oteryn_session::ServerMessage::PartyLoot(loot) = &delta.value
                    && (loot.tracker.is_some() || loot.dropped_tracker_fragments != 0)
                {
                    let (race, items) = loot
                        .tracker
                        .as_ref()
                        .map_or((None, &[][..]), |tracker| (tracker.race, tracker.items.as_slice()));
                    oteryn_client_ui::analyser::protocol::party_loot_tracker(
                        &mut mailbox.analyser, race, items, loot.dropped_tracker_fragments,
                    );
                }
            }
            SessionEvent::GatedSnapshotReplaced(delta) if delta.value.domain_id == 15 => {
                // oteryn-choice: recovery cannot replay facts. Start a fresh measurement interval.
                oteryn_client_ui::analyser::protocol::recover(&mut mailbox.analyser);
            }
            _ => {}
        }
        // The current drop can qualify for automatic tracking during reduction.
        mailbox.observe_capture_event(event);
    }
}

/// Task progress is copied only from confirmed task replies, never inferred from session kills.
pub(in crate::play) fn task_progress(mailbox: &mut crate::play::mailbox::Mailbox, confirmed: bool) {
    if confirmed
        && let Some(rows) = oteryn_client_ui::analyser::kills::task_rows(&mailbox.task_board)
    {
        mailbox.analyser.task_progress = Some(rows);
        mailbox.analyser.task_feedback = None;
    } else {
        mailbox.analyser.task_feedback = Some(tr!(
            "Hunting tasks not updated; previous confirmation retained"
        ));
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_n07c.rs"]
mod e2e_n07c;
