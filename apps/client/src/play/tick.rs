//! Non-blocking projection and chronological input dispatch for the play shell.
use super::{
    Input, PlayEnd, PlayEvent, PlayLink, PlayView, feature_0011_world_interaction,
    feature_local_cursor_spells, feature_local_spell_action_bar,
};

enum TickError {
    Terminal(PlayEnd),
    Render,
}

impl PlayView {
    /// The other entities the server reports as visible, for the qualification survey.
    #[cfg(bevy_shell)]
    pub(crate) fn visible_entities(&self) -> &[oteryn_session::WorldSpatialEntity] {
        &self.entities
    }

    #[cfg(bevy_shell)]
    pub(crate) fn own_position(&self) -> oteryn_session::ActorPosition {
        oteryn_session::ActorPosition {
            x: self.own.x,
            y: self.own.y,
            floor: self.floor,
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) const fn step_receipt(&self) -> Option<super::StepReceipt> {
        self.last_step
    }

    /// One shell tick, never waiting on the network: applies every outcome the session task has
    /// delivered, then hands it the next step if one is due. A session end returns to login with
    /// its public class, a committed logout to character selection; a view error is a render
    /// failure.
    pub fn tick(&mut self, link: &PlayLink) -> Result<(), PlayEnd> {
        match self.tick_frame(link) {
            Ok(()) => Ok(()),
            Err(TickError::Terminal(end)) => Err(end),
            Err(TickError::Render) => link.render_failure().map_or(Ok(()), Err),
        }
    }

    fn tick_frame(&mut self, link: &PlayLink) -> Result<(), TickError> {
        self.poll_ui_sounds(link);
        self.sync_outfit_palette(link)
            .map_err(|_| TickError::Render)?;
        if link.logout_pending() {
            self.cancel_logout_step().map_err(|_| TickError::Render)?;
        }
        while let Some(event) = link.poll() {
            match event {
                PlayEvent::ActionFeedback(line) => self.action_line = line,
                PlayEvent::Stepped(outcome) => {
                    self.apply(&outcome).map_err(|_| TickError::Render)?;
                    #[cfg(bevy_shell)]
                    {
                        self.last_step = Some(super::StepReceipt {
                            reply_count: self
                                .last_step
                                .map_or(1, |last| last.reply_count.saturating_add(1)),
                            command_id: outcome.command_id,
                            result_server_sequence: outcome.result_server_sequence,
                            accepted: outcome.status == oteryn_session::CommandStatus::Accepted,
                            moved: outcome.disposition == oteryn_session::StepDisposition::Moved,
                            disposition: super::StepReceipt::disposition_name(outcome.disposition),
                        });
                    }
                }
                PlayEvent::Pushed(pushed) => {
                    self.apply_pushed(&pushed).map_err(|_| TickError::Render)?;
                    if let Some(session) = pushed
                        .scope_session
                        .or_else(|| pushed.activity_scope.as_ref().map(|scope| scope.session))
                    {
                        link.scope_presented(session);
                    } else if pushed.scope_changed {
                        link.unbound_scope_presented();
                    }
                    self.enqueue(pushed.sounds);
                }
                PlayEvent::Combat(report) => self.apply_combat(report),
                PlayEvent::LogoutRefused(result) => self
                    .apply_logout_refusal(result)
                    .map_err(|_| TickError::Render)?,
                PlayEvent::LoggedOut => return Err(TickError::Terminal(PlayEnd::LoggedOut)),
                PlayEvent::Ended(class) => {
                    return Err(TickError::Terminal(
                        link.delivered_end(PlayEnd::Ended(class)),
                    ));
                }
            }
        }
        if link.logout_pending() {
            self.inputs.clear();
            self.cancel_touch_controls();
            return Ok(());
        }
        link.pump_store_inbox_refresh();
        link.pump_direct_wrap();
        link.cyclopedia_atlas_pump();
        self.present_cyclopedia_discovery(link);
        self.project_arena_hazards(link, std::time::Instant::now())
            .map_err(|_| TickError::Render)?;
        link.arena_refresh(std::time::Instant::now());
        // The tracker view is unrelated to map markers. Copy only the marks,
        // releasing the mailbox before taking the minimap lock.
        let marks = {
            let mailbox = super::mailbox::lock(&link.mailbox);
            if self.combat_line.is_some() && self.combat_line == mailbox.expired_attack_caption {
                self.combat_line = None;
            }
            mailbox.quest.state.log.map_marks.clone()
        };
        let marks_changed =
            super::feature_local_minimap::state::lock(&self.minimap).replace_quest_markers(&marks);
        if marks_changed {
            self.rebuild().map_err(|_| TickError::Render)?;
        }
        self.present_vip_channel_notices(link);
        self.apply_target_turn(link)
            .map_err(|_| TickError::Render)?;
        self.sample_presentation(tokio::time::Instant::now().into_std())
            .map_err(|_| TickError::Render)?;
        self.world_context_feedback = link.world_context_feedback();
        self.project_death(link).map_err(|_| TickError::Render)?;
        self.vitals = link.actor_vitals();
        self.sync_resource_hud(link);
        let party = link.party_skull_panel();
        let icon_now = std::time::Instant::now();
        if (self.preferences().creature_bars
            || self.preferences().hud_marks_own
            || self.preferences().hud_marks_other
            || self.preferences().panel_visible("battle"))
            && party.selected
            && !party.pending
            && self.party_icons_refresh.is_none_or(|last| {
                icon_now.duration_since(last) >= std::time::Duration::from_secs(1)
            })
        {
            link.party_skull_request(oteryn_client_ui::party_skull::Intent::Query);
            self.party_icons_refresh = Some(icon_now);
        }
        link.party_notice_refresh(icon_now);
        if self
            .party_summons_refresh
            .is_none_or(|last| icon_now.duration_since(last) >= std::time::Duration::from_secs(2))
            && self
                .entities
                .iter()
                .any(|actor| actor.kind == oteryn_session::EntityKind::Creature)
        {
            let refresh = {
                let mailbox = super::mailbox::lock(&link.mailbox);
                mailbox.party.selected && !mailbox.party.open && mailbox.party.pending.is_none()
            };
            if refresh {
                link.party_request(oteryn_client_ui::party::Intent::Refresh);
            }
            self.party_summons_refresh = Some(icon_now);
        }
        self.party_icons = party.icons;
        let previous_target = self.combat_target.current;
        {
            let mailbox = super::mailbox::lock(&link.mailbox);
            self.combat_target.current = mailbox.battle.combat.and_then(|combat| combat.target);
            self.combat_target.follow = mailbox.actor_live_state.follow_target();
            self.party_summons.clone_from(&mailbox.party_summons);
        }
        if self.combat_target.current != previous_target {
            self.combat_target.cleared = previous_target
                .filter(|_| self.combat_target.current.is_none())
                .map(|target| (target, tokio::time::Instant::now().into_std()));
            #[cfg(feature = "live-ui")]
            self.trace_combat(&[], true);
        }
        self.sync_spell_words(link);
        // `sample_presentation` already sampled the moving actors for this tick.
        self.project_presentation_at(tokio::time::Instant::now().into_std())
            .map_err(|_| TickError::Render)?;
        let battle = link.battle_instinct_status_panel();
        self.battle_instinct = if battle.selected && battle.error.is_none() {
            battle.snapshot
        } else {
            None
        };
        let now = std::time::Instant::now();
        if battle.selected
            && self
                .battle_instinct_refresh
                .is_none_or(|last| now.duration_since(last) >= std::time::Duration::from_secs(2))
        {
            link.battle_instinct_status_request();
            self.battle_instinct_refresh = Some(now);
        }

        link.target_walk_follow_up(oteryn_session::ActorPosition {
            x: self.own.x,
            y: self.own.y,
            floor: self.floor,
        });
        self.movement = link.movement_status();
        self.pump_touch_step(link);
        // One chronological queue: each input goes out in the order it was given. A step still
        // in flight holds back the arrow and what was given after it.
        link.pump_bar_item_cooldowns(self.inputs.is_empty());
        if self.inputs.is_empty() {
            self.chase_cancelled = false;
        }
        while let Some(&input) = self.inputs.front() {
            if link.bar_activation_pending()
                || (matches!(input, Input::Cast(_)) && link.bar_item_read_pending())
            {
                break;
            }
            match input {
                Input::CastAt(spell, position) => {
                    feature_local_cursor_spells::input::send_cast_at(link, spell, position);
                }
                Input::Cast(spell) => feature_local_spell_action_bar::input::send_cast(link, spell),
                Input::Attack(target) => {
                    feature_0011_world_interaction::input::send_attack(link, target)
                }
                Input::TargetWalk(position) => {
                    self.cancel_chase_for_walk(link);
                    if !link.request_target_walk(position) {
                        break;
                    }
                    self.chase_cancelled = false;
                }
                Input::Arrow(_) if link.death_reset_pending() => break,
                Input::Arrow(_) => match self.send_step().map_err(|_| TickError::Render)? {
                    Some(direction) => {
                        self.cancel_chase_for_walk(link);
                        if !link.try_ordered_step(direction) {
                            self.cancel_logout_step().map_err(|_| TickError::Render)?;
                            self.inputs.push_front(Input::Arrow(direction));
                            break;
                        }
                        self.chase_cancelled = false;
                    }
                    None => break,
                },
            }
            if !matches!(input, Input::Arrow(_)) {
                self.inputs.pop_front();
            }
        }
        if self.inputs.is_empty()
            && let Some(direction) = self.send_step().map_err(|_| TickError::Render)?
        {
            self.cancel_chase_for_walk(link);
            if !link.try_ordered_step(direction) {
                self.cancel_logout_step().map_err(|_| TickError::Render)?;
            }
        }
        Ok(())
    }
}
