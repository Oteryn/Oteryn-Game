//! Ctrl+arrows turn, Ctrl+F follows the selected actor, Escape stops walking/following.
use super::state::{LongWalk, Next, REACH, Sent};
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
                    // Following the followed creature again ends it, as `Game::follow` of OTClient.
                    if self.combat_target.follow == Some(target) {
                        TargetMoveIntent::Stop
                    } else {
                        TargetMoveIntent::Follow(target)
                    }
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
            let manual = intent == TargetMoveIntent::Stop
                && *code != KeyCode::ESCAPE
                && *modifiers == Modifiers::NONE;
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
            self.cancel_target_move_input(link);
            // The step command cancels the server's route when keypad movement is routed. A key
            // that sends no step has to stop the route itself.
            if keypad_diagonal {
                let sends_no_step = oteryn_client_ui::diagonal_movement::keypad_step(event, true)
                    .is_some_and(|direction| self.step_blocked(direction));
                if !*repeat && (sends_no_step || self.steps.locked(Instant::now())) {
                    link.send_target_move(TargetMoveIntent::Stop);
                }
                return false;
            }
            if *code == KeyCode::ESCAPE && lock(&link.mailbox).battle.combat.is_some() {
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
        self.cancel_target_move_input(link);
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

    pub(in crate::play) fn cancel_target_move_input(&mut self, link: &PlayLink) {
        self.steps.wanted = None;
        self.steps.long_walk = None;
        lock(&link.mailbox).cancel_walk();
        self.creature_drag.source = None;
        self.inputs
            .retain(|input| !matches!(input, Input::TargetWalk(_)));
    }

    #[cfg(bevy_shell)]
    pub fn can_follow_context(&self, link: &PlayLink, target: oteryn_session::EntityRef) -> bool {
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
    pub fn follow_context(&mut self, link: &PlayLink, target: oteryn_session::EntityRef) -> bool {
        if self.gameplay_input_blocked(link) || !self.can_follow_context(link, target) {
            return false;
        }
        self.cancel_target_move_input(link);
        link.send_target_move(TargetMoveIntent::Follow(target))
    }

    #[cfg(bevy_shell)]
    pub fn stop_follow_context(
        &mut self,
        link: &PlayLink,
        target: oteryn_session::EntityRef,
    ) -> bool {
        if self.gameplay_input_blocked(link)
            || link.actor_live_state().follow_target() != Some(target)
        {
            return false;
        }
        self.cancel_target_move_input(link);
        link.send_target_move(TargetMoveIntent::Stop)
    }
}

impl PlayView {
    /// Forgets the walks that wait here when the player attacked or used something after them.
    /// A new click on the world or a map calls it first, so that only older walks end.
    pub fn drop_replaced_walks(&mut self, link: &PlayLink) {
        if std::mem::take(&mut lock(&link.mailbox).held_walks_replaced) {
            self.steps.long_walk = None;
            self.inputs
                .retain(|input| !matches!(input, Input::TargetWalk(_)));
        }
    }

    /// A click made before the player was moved elsewhere on its floor does not walk it back.
    pub(in crate::play) fn drop_walks_of_the_old_place(&mut self) {
        self.steps.long_walk = None;
        self.inputs
            .retain(|input| !matches!(input, Input::TargetWalk(_)));
    }

    pub(in crate::play) fn walk_to(&mut self, tile: TileCoord) {
        self.steps.wanted = None;
        self.steps.long_walk = None;
        let own = self.own();
        if tile == own {
            // "Stay here" also means the walk that still waits for its turn.
            self.inputs
                .retain(|input| !matches!(input, Input::TargetWalk(_)));
            return;
        }
        if own.x.abs_diff(tile.x) > REACH || own.y.abs_diff(tile.y) > REACH {
            self.inputs
                .retain(|input| !matches!(input, Input::TargetWalk(_)));
            self.steps.long_walk =
                Some(LongWalk::new((own.x, own.y), (tile.x, tile.y), self.floor));
            return;
        }
        self.queue(Input::TargetWalk(ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: self.floor,
        }));
    }

    /// Follows the click walk to its end; a long one gets its next piece here.
    pub(in crate::play) fn follow_target_walk(&mut self, link: &PlayLink) {
        self.drop_replaced_walks(link);
        let own = ActorPosition {
            x: self.own.x,
            y: self.own.y,
            floor: self.floor,
        };
        let waiting = self
            .inputs
            .iter()
            .any(|input| matches!(input, Input::TargetWalk(_)));
        // One lock: an answer between the two readings would look like a walk that ended.
        let mut mailbox = lock(&link.mailbox);
        if waiting || self.steps.long_walk.as_ref().is_some_and(LongWalk::is_new) {
            // The player chose another place, so the last one is not asked for again.
            mailbox.cancel_walk();
        }
        let before = mailbox.target_walk.goal;
        link.follow_up(&mut mailbox, own);
        let Some(mut walk) = self.steps.long_walk.take() else {
            return;
        };
        let sent = {
            if self.death.dead
                || walk.floor != self.floor
                || self.steps.wanted.is_some()
                || mailbox.world_input_blocked()
            {
                return;
            }
            let state = &mut mailbox.target_walk;
            if !state.selected {
                state.feedback = Some(tr!("Server walking unavailable"));
                return;
            }
            Sent {
                before,
                after: state.goal,
                pending: state.pending,
                no_path: state.response.is_some_and(|response| {
                    response.disposition
                        == Some(oteryn_client_ui::target_move::WalkDisposition::NoPath)
                }),
            }
        };
        drop(mailbox);
        // The last piece still waits for the answer to the one before it.
        if waiting {
            self.steps.long_walk = Some(walk);
            return;
        }
        let next = walk.advance(
            (own.x, own.y),
            sent,
            &crate::play::feature_local_minimap::state::lock(&self.minimap),
        );
        match next {
            Next::Wait => self.steps.long_walk = Some(walk),
            Next::Send(position) => {
                self.steps.long_walk = Some(walk);
                self.queue(Input::TargetWalk(position));
            }
            Next::NoWay => {
                lock(&link.mailbox).target_walk.feedback = Some(tr!("No path to that tile"));
                crate::play::feature_local_minimap::state::lock(&self.minimap).feedback =
                    tr!("There is no way.").into();
            }
            Next::End => {}
        }
    }
}

impl crate::play::mailbox::Mailbox {
    /// The player did something else: neither the walk nor the last step is tried again.
    fn cancel_walk(&mut self) {
        oteryn_client_ui::target_move::cancel(&mut self.target_walk);
        self.steps_replaced = self.steps_replaced.wrapping_add(1);
    }
}

impl PlayLink {
    pub(in crate::play) fn send_target_move(&self, intent: TargetMoveIntent) -> bool {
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

    pub fn request_target_walk(&self, position: ActorPosition) -> bool {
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
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn target_walk_follow_up(&self, own: ActorPosition) {
        self.follow_up(&mut lock(&self.mailbox), own);
    }

    fn follow_up(&self, mailbox: &mut crate::play::mailbox::Mailbox, own: ActorPosition) {
        let now = Instant::now();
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
