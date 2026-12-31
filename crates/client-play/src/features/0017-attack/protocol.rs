use crate::combat_input::{BarFallback, CombatCommand, CombatReport, PlayCommand};
use crate::play::PlayView;

/// Whether the server took a target or mode command.
fn accepted(report: CombatReport) -> bool {
    use oteryn_session::AttackIntentDisposition::Ok;
    matches!(
        report,
        CombatReport::Attack(Ok) | CombatReport::Stop(Ok) | CombatReport::Modes(Ok)
    )
}

impl PlayView {
    /// Shows the server's answer to a combat command.
    pub fn apply_combat(&mut self, report: CombatReport) {
        self.combat_line = report.text().map(oteryn_client_ui::localization::tr);
        self.action_line = None;
        self.logout_line = None;
    }

    /// The server's last answer to a combat command, for the live tester's report.
    #[cfg(bevy_shell)]
    pub fn combat_answer(&self) -> &'static str {
        self.combat_line.unwrap_or("no answer")
    }
}

impl crate::play::Outbox {
    pub(in crate::play) async fn battle_run<T: crate::play::Stepper>(
        &self,
        session: &mut T,
        request: PlayCommand,
    ) -> Result<(), oteryn_session::SessionError> {
        let (command, panel_command) = match request {
            PlayCommand::Battle(command) => (command, Some(command)),
            PlayCommand::Combat(command) => (command, None),
            PlayCommand::StopAttacking(target) => {
                let mut mailbox = crate::play::mailbox::lock(&self.0);
                // A stop asked for one target never ends the attack on another.
                if mailbox
                    .battle
                    .combat
                    .is_none_or(|state| state.target != Some(target))
                    && !mailbox.battle.accepted_attack(target)
                {
                    mailbox.battle.answered(CombatCommand::Stop, false);
                    return Ok(());
                }
                drop(mailbox);
                (CombatCommand::Stop, None)
            }
            _ => return Err(oteryn_session::SessionError::SessionUnusable),
        };
        let report = self.battle_execute(session, command, panel_command).await?;
        #[cfg(bevy_shell)]
        self.cast_refusal_notice(report);
        #[cfg(not(bevy_shell))]
        let _ = report;
        Ok(())
    }

    pub(in crate::play) async fn bar_cast_run<T: crate::play::Stepper>(
        &self,
        session: &mut T,
        command: CombatCommand,
        fallback: BarFallback,
    ) -> Result<Option<BarFallback>, oteryn_session::SessionError> {
        use crate::play::feature_local_spell_action_bar::view::bar_cast_current;
        if !bar_cast_current(&crate::play::mailbox::lock(&self.0), &fallback) {
            return Ok(None);
        }
        let report = self.battle_execute(session, command, None).await?;
        if matches!(
            report,
            CombatReport::Cast(oteryn_session::SpellCastDisposition::CoolingDown)
                | CombatReport::CastRefused(oteryn_session::SpellCastDisposition::CoolingDown, _)
        ) {
            // The next action of the slot goes instead, or tells the player why not.
            return Ok(Some(fallback));
        }
        #[cfg(bevy_shell)]
        self.cast_refusal_notice(report);
        Ok(None)
    }

    /// Nothing draws `spell_bar.feedback`, so the reason of a refused cast is a notice. The server
    /// names a protection zone itself.
    #[cfg(bevy_shell)]
    fn cast_refusal_notice(&self, report: CombatReport) {
        use oteryn_session::{SpellCastDisposition, SpellCastRefusalDetail};
        if matches!(
            report,
            CombatReport::Cast(SpellCastDisposition::Cast)
                | CombatReport::CastRefused(_, SpellCastRefusalDetail::ProtectionZone)
        ) {
            return;
        }
        if let Some(reason) = report.spell_feedback() {
            crate::play::mailbox::lock(&self.0).window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                oteryn_client_ui::localization::tr(reason).into(),
            );
        }
    }

    async fn battle_execute<T: crate::play::Stepper>(
        &self,
        session: &mut T,
        command: CombatCommand,
        panel_command: Option<CombatCommand>,
    ) -> Result<CombatReport, oteryn_session::SessionError> {
        let wire = crate::play::mailbox::lock(&self.0).wire_combat(command);
        #[cfg(bevy_shell)]
        let mut trace =
            crate::play_trace::actions::Trace::direct("combat", 0, 0, std::time::Instant::now());
        let report = session.combat(wire).await?;
        #[cfg(bevy_shell)]
        trace.answered();
        self.battle_result(report, session.battle_state(), panel_command);
        if panel_command.is_none() {
            let mut mailbox = crate::play::mailbox::lock(&self.0);
            mailbox.battle.answered(command, accepted(report));
        }
        #[cfg(bevy_shell)]
        trace.publish("reported");
        if report == CombatReport::Cast(oteryn_session::SpellCastDisposition::Cast) {
            self.refresh_shield_after_cast(session).await?;
        }
        Ok(report)
    }

    pub fn battle_result(
        &self,
        report: CombatReport,
        state: Option<oteryn_session::ActorCombatState>,
        panel_command: Option<CombatCommand>,
    ) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.observe_capture_combat(state);
        mailbox.battle.take_state(state);
        if let Some(command) = panel_command {
            mailbox.battle.answered(command, accepted(report));
        }
        mailbox.battle_feedback(report, panel_command);
        if matches!(
            report,
            CombatReport::Attack(oteryn_session::AttackIntentDisposition::Ok)
        ) {
            mailbox.expired_attack_caption = None;
            mailbox.attack_caption = mailbox
                .battle
                .feedback
                .map(|text| (state.and_then(|combat| combat.target), text));
        }
        mailbox.combat_report(report);
    }

    pub fn battle_publish(
        &self,
        state: Option<oteryn_session::ActorCombatState>,
        own_floor: Option<i16>,
        entities: &[oteryn_session::WorldSpatialEntity],
    ) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.observe_capture_combat(state);
        mailbox.battle.take_state(state);
        let frame = mailbox.wire_frame();
        let same = mailbox
            .published
            .battle
            .as_ref()
            .is_some_and(|(shown, floor, last)| {
                *shown == frame && *floor == own_floor && last == entities
            });
        if !same {
            let native = mailbox.native_entities(entities);
            mailbox
                .battle
                .replace_entities(&native, own_floor.map(|floor| frame.floor_to_native(floor)));
            mailbox.published.battle = Some((frame, own_floor, entities.to_vec()));
        }
        // A successful attack can already be over when its reply is drained.
        // Consult unfiltered actors, never the player's battle-list preferences.
        if let Some((accepted, caption)) = mailbox.attack_caption {
            let active = state.and_then(|combat| combat.target);
            let alive = active.is_some_and(|target| {
                (accepted.is_none() || accepted == active)
                    && mailbox.battle.rows.iter().any(|row| {
                        row.entity == target
                            && !matches!(
                                row.detail,
                                oteryn_session::EntityDetail::Actor {
                                    health_percent: 0,
                                    ..
                                } | oteryn_session::EntityDetail::ActorWithIcons {
                                    health_percent: 0,
                                    ..
                                }
                            )
                    })
            });
            if !alive {
                if mailbox.battle.feedback == Some(caption) {
                    mailbox.battle.feedback = None;
                }
                mailbox.attack_caption = None;
                mailbox.expired_attack_caption = Some(caption);
            } else if accepted.is_none() {
                mailbox.attack_caption = Some((active, caption));
            }
        }
    }
}

impl crate::play::mailbox::Mailbox {
    fn observe_capture_combat(&mut self, state: Option<oteryn_session::ActorCombatState>) {
        if self.battle.combat.is_some_and(|previous| previous.in_fight)
            && state.is_some_and(|current| !current.in_fight)
        {
            self.capture_player_hits.close_engagements();
        }
    }
    /// Cursor-aimed casts name their tile in the wire frame.
    fn wire_combat(&self, command: CombatCommand) -> CombatCommand {
        let wire = |position: oteryn_session::SpellTargetPosition| {
            let wire = self.wire_position(oteryn_session::ActorPosition {
                x: position.x,
                y: position.y,
                floor: position.floor,
            });
            oteryn_session::SpellTargetPosition {
                x: wire.x,
                y: wire.y,
                floor: wire.floor,
            }
        };
        match command {
            CombatCommand::CastCursor {
                spell,
                position,
                direction,
            } => CombatCommand::CastCursor {
                spell,
                position: wire(position),
                direction,
            },
            CombatCommand::CastAt { spell, position } => CombatCommand::CastAt {
                spell,
                position: wire(position),
            },
            other => other,
        }
    }

    pub(in crate::play) fn battle_feedback(
        &mut self,
        report: CombatReport,
        panel_command: Option<CombatCommand>,
    ) {
        if report.spell_feedback().is_some() {
            return;
        }
        let matching_kind = matches!(
            (panel_command, report),
            (Some(CombatCommand::Attack(_)), CombatReport::Attack(_))
                | (Some(CombatCommand::Stop), CombatReport::Stop(_))
                | (Some(CombatCommand::Modes(_)), CombatReport::Modes(_))
                | (
                    Some(CombatCommand::Attack(_) | CombatCommand::Stop | CombatCommand::Modes(_)),
                    CombatReport::Refused(_)
                )
        );
        if matching_kind && self.battle.pending_command == panel_command {
            self.battle.pending = false;
            self.battle.pending_command = None;
            let expert = &mut self.properties.pvp_expert;
            if !expert.pending && expert.feedback == tr!("Waiting for the server") {
                expert.feedback.clear();
            }
        }
        self.battle.feedback = report.text().map(oteryn_client_ui::localization::tr);
    }

    pub(in crate::play) fn battle_end(&mut self) {
        self.battle.shutdown = true;
        self.battle.open = false;
    }
}
