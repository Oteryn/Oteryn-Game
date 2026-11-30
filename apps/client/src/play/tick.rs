//! Non-blocking projection and chronological input dispatch for the play shell.
use super::{
    Input, PlayEnd, PlayEvent, PlayLink, PlayView, feature_0011_world_interaction,
    feature_local_cursor_spells, feature_local_spell_action_bar,
};
use oteryn_platform_client::native_login::PublicClass;

impl PlayView {
    #[cfg(bevy_shell)]
    pub(crate) const fn step_receipt(&self) -> Option<super::StepReceipt> {
        self.last_step
    }

    pub(super) fn sync_own_item_appearance(
        &mut self,
        link: &PlayLink,
    ) -> Result<(), oteryn_renderer::BatchError> {
        if let Some(identity) = self.scene.own_identity() {
            let look = self
                .appearances
                .iter()
                .find(|entry| entry.entity.entity.identity == identity)
                .and_then(|entry| entry.look.as_ref());
            if self.scene.bind_own_item_appearance(
                look,
                super::mailbox::lock(&link.mailbox)
                    .inventory
                    .inventory
                    .as_ref(),
            ) {
                self.rebuild()?;
            }
        }
        Ok(())
    }

    /// One shell tick, never waiting on the network: applies every outcome the session task has
    /// delivered, then hands it the next step if one is due. A session end returns to login with
    /// its public class, a committed logout to character selection; a view error is a render
    /// failure.
    pub fn tick(&mut self, link: &PlayLink) -> Result<(), PlayEnd> {
        self.poll_ui_sounds(link);
        const UNAVAILABLE: PlayEnd = PlayEnd::Ended(PublicClass::SessionUnavailable);
        self.sync_outfit_palette(link)
            .map_err(|_error| UNAVAILABLE)?;
        while let Some(event) = link.poll() {
            match event {
                PlayEvent::ActionFeedback(line) => self.action_line = line,
                PlayEvent::Stepped(outcome) => {
                    self.apply(&outcome).map_err(|_error| UNAVAILABLE)?;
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
                        });
                    }
                }
                PlayEvent::Pushed(pushed) => {
                    self.apply_pushed(&pushed).map_err(|_error| UNAVAILABLE)?;
                    if let Some(session) = pushed
                        .scope_session
                        .or_else(|| pushed.activity_scope.as_ref().map(|scope| scope.session))
                    {
                        link.scope_presented(session);
                    }
                    self.enqueue(pushed.sounds);
                }
                PlayEvent::Combat(report) => self.apply_combat(report),
                PlayEvent::LogoutRefused(result) => self.apply_logout_refusal(result),
                PlayEvent::LoggedOut => return Err(PlayEnd::LoggedOut),
                PlayEvent::Ended(class) => return Err(PlayEnd::Ended(class)),
            }
        }
        link.pump_store_inbox_refresh();
        link.cyclopedia_atlas_pump();
        self.present_cyclopedia_discovery(link);
        self.project_arena_hazards(link, std::time::Instant::now())
            .map_err(|_error| UNAVAILABLE)?;
        link.arena_refresh(std::time::Instant::now());
        let marks_changed = super::feature_local_minimap::state::lock(&self.minimap)
            .replace_quest_markers(&link.quest_panel().state.log.map_marks);
        if marks_changed {
            self.rebuild().map_err(|_error| UNAVAILABLE)?;
        }
        self.present_vip_channel_notices(link);
        self.apply_target_turn(link).map_err(|_error| UNAVAILABLE)?;
        self.advance_presentation(std::time::Instant::now())
            .map_err(|_error| UNAVAILABLE)?;
        self.world_context_feedback = link.world_context_feedback();
        self.project_death(link).map_err(|_error| UNAVAILABLE)?;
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
        if self
            .entities
            .iter()
            .any(|actor| actor.kind == oteryn_session::EntityKind::Creature)
            && self.party_summons_refresh.is_none_or(|last| {
                icon_now.duration_since(last) >= std::time::Duration::from_secs(2)
            })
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
        self.combat_target = super::mailbox::lock(&link.mailbox)
            .battle
            .combat
            .and_then(|combat| combat.target);
        self.party_summons = super::mailbox::lock(&link.mailbox).party_summons.clone();
        self.sync_spell_words(link);
        self.sync_own_item_appearance(link)
            .map_err(|_| UNAVAILABLE)?;
        self.project_presentation(std::time::Instant::now())
            .map_err(|_| UNAVAILABLE)?;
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
        self.target_walk_feedback = link.target_walk_feedback();
        self.pump_touch_step(link);
        // One chronological queue: each input goes out in the order it was given. A step still
        // in flight holds back the arrow and what was given after it.
        link.pump_bar_item_cooldowns(self.inputs.is_empty());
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
                }
                Input::Logout => link.request_logout(),
                Input::Arrow(_) if link.death_reset_pending() => break,
                Input::Arrow(_) => match self.send_step().map_err(|_error| UNAVAILABLE)? {
                    Some(direction) => {
                        self.cancel_chase_for_walk(link);
                        link.request(direction);
                    }
                    None => break,
                },
            }
            if !matches!(input, Input::Arrow(_)) {
                self.inputs.pop_front();
            }
        }
        if self.inputs.is_empty()
            && let Some(direction) = self.send_step().map_err(|_error| UNAVAILABLE)?
        {
            self.cancel_chase_for_walk(link);
            link.request(direction);
        }
        Ok(())
    }
}
