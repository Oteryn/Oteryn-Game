//! Ctrl+arrows turn, Ctrl+F follows the selected actor, Escape stops walking/following.
use crate::combat_input::PlayCommand;
use crate::play::{Input, PlayLink, PlayView, mailbox::lock};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_renderer::TileCoord;
use oteryn_session::ActorPosition;
use oteryn_session::target_move::{
    CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
    encode_target_move_intent,
};
use std::time::{Duration, Instant};

/// The shortest time between two turns, and between two turns of a key that repeats.
const TURN_PAUSE: Duration = Duration::from_millis(50);
const REPEATED_TURN_PAUSE: Duration = Duration::from_millis(150);
/// How long the client sends no step after a turn.
const TURN_LOCK: Duration = Duration::from_millis(100);

impl PlayView {
    pub fn target_move_input(&mut self, link: &PlayLink, events: &[NormalizedInputEvent]) -> bool {
        for event in events {
            let NormalizedInputEvent::Key {
                code,
                state: ButtonState::Pressed,
                modifiers,
                repeat,
            } = event
            else {
                continue;
            };
            let event = std::slice::from_ref(event);
            let keypad_diagonal =
                oteryn_client_ui::diagonal_movement::keypad_step(event, true).is_some() && {
                    let mailbox = lock(&link.mailbox);
                    mailbox.diagonal_movement_selected || mailbox.diagonal_selected
                };
            let intent = if *code == KeyCode::ESCAPE && *modifiers == Modifiers::NONE {
                TargetMoveIntent::Stop
            } else if (code.get() == 9 && *modifiers == Modifiers::one(Modifier::Control))
                || *modifiers
                    == Modifiers::one(match self.preferences().rotation_modifier.as_str() {
                        "ALT" => Modifier::Alt,
                        "SHIFT" => Modifier::Shift,
                        _ => Modifier::Control,
                    })
            {
                if code.get() == 9 && *modifiers == Modifiers::one(Modifier::Control) {
                    let Some(target) = self.scene.target().and_then(|target| target.entity) else {
                        return true;
                    };
                    // Re-prove visibility and generation after a selection outlives a delta.
                    if !self.entities.iter().any(|entity| entity.entity == target) {
                        return true;
                    }
                    TargetMoveIntent::Follow(target)
                } else if let Some(direction) = crate::input::arrow_step(event, false) {
                    TargetMoveIntent::Turn(super::super::step_direction(direction))
                } else {
                    continue;
                }
            } else if *modifiers == Modifiers::NONE
                && (keypad_diagonal || crate::input::arrow_step(event, false).is_some())
            {
                TargetMoveIntent::Stop
            } else {
                continue;
            };
            // Manual walking replaces autowalk without Escape's separate combat stop.
            let manual = intent == TargetMoveIntent::Stop && *code != KeyCode::ESCAPE;
            if lock(&link.mailbox).world_input_blocked() {
                return true;
            }
            if let TargetMoveIntent::Turn(direction) = intent {
                self.turn_input(link, &event[0], direction);
                return true;
            }
            if *repeat && !keypad_diagonal {
                return !manual;
            }
            self.cancel_target_move_input(link, manual);
            // The step command cancels the server's route when keypad movement is routed.
            if keypad_diagonal {
                return false;
            }
            if !manual
                && intent == TargetMoveIntent::Stop
                && lock(&link.mailbox).battle.combat.is_some()
            {
                // Domain 10 proves capability 17 is selected; its receipt clears the target.
                link.request_combat(crate::combat_input::CombatCommand::Stop);
            }
            link.send_target_move(intent);
            return !manual;
        }
        false
    }

    /// The turn key and its repeats, paced as OTClient's `turn`. The arrow counts as held, so
    /// that the player walks on when only the modifier goes up.
    fn turn_input(
        &mut self,
        link: &PlayLink,
        event: &NormalizedInputEvent,
        direction: oteryn_session::StepDirection,
    ) {
        let NormalizedInputEvent::Key { code, repeat, .. } = event else {
            return;
        };
        let now = Instant::now();
        self.steps.turn_key = Some(*code);
        let facing = super::protocol::faced(direction) == Some(self.facing);
        if facing && (*repeat || self.own_walking(now)) {
            return;
        }
        self.steps.wanted = None;
        let pause = if *repeat {
            REPEATED_TURN_PAUSE
        } else {
            TURN_PAUSE
        };
        if self
            .steps
            .turned_at
            .is_some_and(|last| now.saturating_duration_since(last) <= pause)
        {
            return;
        }
        self.cancel_target_move_input(link, false);
        link.send_target_move(TargetMoveIntent::Turn(direction));
        self.steps.held.press(event, now);
        self.steps.turned_at = Some(now);
        self.steps.lock(now, TURN_LOCK);
    }

    /// Whether the own step is still drawn.
    pub(in crate::play) fn own_walking(&self, now: Instant) -> bool {
        self.walk
            .is_some_and(|(glide, start)| !glide.finished(now.saturating_duration_since(start)))
    }

    fn cancel_target_move_input(&mut self, link: &PlayLink, manual: bool) {
        self.steps.wanted = None;
        oteryn_client_ui::target_move::cancel(&mut lock(&link.mailbox).target_walk);
        self.creature_drag.source = None;
        self.inputs.retain(|input| {
            !matches!(input, Input::TargetWalk(_)) && (manual || !matches!(input, Input::Attack(_)))
        });
    }

    #[cfg(bevy_shell)]
    pub(crate) fn can_follow_context(
        &self,
        link: &PlayLink,
        target: oteryn_session::EntityRef,
    ) -> bool {
        use oteryn_session::EntityKind;
        Some(target.identity) != self.scene.own_identity()
            && lock(&link.mailbox).target_move_selected
            && self.entities.iter().any(|actor| {
                actor.entity == target
                    && actor.position.floor == self.floor
                    && matches!(actor.kind, EntityKind::Player | EntityKind::Creature)
            })
    }

    #[cfg(bevy_shell)]
    pub(crate) fn follow_context(
        &mut self,
        link: &PlayLink,
        target: oteryn_session::EntityRef,
    ) -> bool {
        if self.gameplay_input_blocked(link) || !self.can_follow_context(link, target) {
            return false;
        }
        self.cancel_target_move_input(link, false);
        link.send_target_move(TargetMoveIntent::Follow(target))
    }

    #[cfg(bevy_shell)]
    pub(crate) fn stop_follow_context(
        &mut self,
        link: &PlayLink,
        target: oteryn_session::EntityRef,
    ) -> bool {
        if self.gameplay_input_blocked(link)
            || link.actor_live_state().follow_target() != Some(target)
        {
            return false;
        }
        self.cancel_target_move_input(link, false);
        link.send_target_move(TargetMoveIntent::Stop)
    }
}

impl PlayView {
    pub(in crate::play) fn walk_to(&mut self, tile: TileCoord) {
        self.steps.wanted = None;
        self.queue(Input::TargetWalk(ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: self.floor,
        }));
    }
}

impl PlayLink {
    fn send_target_move(&self, intent: TargetMoveIntent) -> bool {
        let mailbox = lock(&self.mailbox);
        if !mailbox.target_move_selected || mailbox.world_input_blocked() {
            return false;
        }
        let Ok(payload) = encode_target_move_intent(intent) else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(ServerMechanicCommand {
                capability: CAPABILITY_TARGET_MOVE_V1,
                command_type: COMMAND_TYPE_TARGET_MOVE_INTENT,
                payload,
            }))
            .is_err()
        {
            return false;
        }
        if matches!(intent, TargetMoveIntent::Follow(_))
            || (intent == TargetMoveIntent::Stop
                && mailbox.actor_live_state.follow_target().is_some())
        {
            let mut mailbox = mailbox;
            self.queue_follow_state(&mut mailbox);
        }
        true
    }

    pub(crate) fn request_target_walk(&self, position: ActorPosition) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() {
            return true;
        }
        if mailbox.target_walk.pending {
            return false;
        }
        if let Some(position) =
            oteryn_client_ui::target_move::request(&mut mailbox.target_walk, position)
            && self
                .commands
                .send(PlayCommand::TargetWalk(position))
                .is_err()
        {
            mailbox.target_walk.pending = false;
            mailbox.target_walk.feedback = Some(tr!("Session ended"));
        }
        true
    }

    /// Arrival ends a click or minimap walk; a blocked step or a dropped walk re-requests it.
    pub(in crate::play) fn target_walk_follow_up(&self, own: ActorPosition) {
        let now = Instant::now();
        let mut mailbox = lock(&self.mailbox);
        let slowest_step =
            oteryn_client_ui::target_move::slowest_step(mailbox.bar_actions.own_actor.as_ref());
        let step_ms = mailbox
            .bar_actions
            .own_actor
            .as_ref()
            .filter(|actor| actor.position == own)
            .and_then(|actor| actor.motion)
            .map(|motion| motion.step_duration_ms);
        oteryn_client_ui::target_move::progress(
            &mut mailbox.target_walk,
            own,
            step_ms,
            slowest_step,
            now,
        );
        if mailbox.world_input_blocked() {
            return;
        }
        if let Some(goal) = oteryn_client_ui::target_move::retry(&mut mailbox.target_walk, now)
            && self.commands.send(PlayCommand::TargetWalk(goal)).is_err()
        {
            mailbox.target_walk.pending = false;
            mailbox.target_walk.feedback = Some(tr!("Session ended"));
        }
    }
}
