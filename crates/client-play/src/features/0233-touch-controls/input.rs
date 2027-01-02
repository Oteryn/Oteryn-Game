use super::state::{Layout, Phase};
use crate::play::{PlayLink, PlayView, mailbox::lock};
use oteryn_client_runtime::world_interaction::Action;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_renderer::{BatchError, TileCoord};
use oteryn_session::target_move::TargetMoveIntent;

impl PlayView {
    pub fn enable_touch_controls(&mut self) {
        self.touch.visible = true;
    }

    /// Cancelling a contact never changes the selected mode or hides the controls.
    pub fn cancel_touch_controls(&mut self) {
        self.touch.joystick = None;
        self.touch.direction = None;
        self.touch.tap = None;
        self.touch.alternate = false;
    }

    /// Real native touch input, before the mouse adapter. Mouse events never enter here.
    pub fn touch_input(
        &mut self,
        link: &PlayLink,
        id: u64,
        phase: Phase,
        at: [f64; 2],
    ) -> Result<(), BatchError> {
        if lock(&link.mailbox).world_input_blocked()
            || self.death.dead
            || crate::play::feature_0450_server_modal::view::active()
        {
            self.cancel_touch_controls();
            return Ok(());
        }
        let layout = Layout::new(self.scene.view());
        match phase {
            Phase::Started => {
                self.enable_touch_controls();
                if layout.distance(at) <= layout.radius {
                    if self.touch.joystick.is_none() {
                        self.touch.joystick = Some(id);
                        self.touch.direction = layout.direction(at);
                        self.touch.alternate = false;
                        self.take_over_from_route(link);
                    }
                } else if let Some(mode) = layout.button(at) {
                    self.touch.mode = (self.touch.mode != Some(mode)).then_some(mode);
                } else if self.touch.tap.is_none() && at.iter().all(|v| v.is_finite()) {
                    self.touch.tap = Some((id, at));
                }
            }
            Phase::Moved if self.touch.joystick == Some(id) => {
                let direction = layout.direction(at);
                if direction != self.touch.direction {
                    let engaged = self.touch.direction.is_none();
                    self.touch.direction = direction;
                    self.touch.alternate = false;
                    if engaged {
                        self.take_over_from_route(link);
                    }
                }
            }
            Phase::Ended | Phase::Cancelled if self.touch.joystick == Some(id) => {
                self.touch.joystick = None;
                self.touch.direction = None;
                self.touch.alternate = false;
            }
            Phase::Ended | Phase::Cancelled => {
                if let Some((contact, start)) = self.touch.tap
                    && contact == id
                {
                    self.touch.tap = None;
                    if phase == Phase::Ended
                        && (at[0] - start[0]).hypot(at[1] - start[1]) <= 12.0 * layout.scale
                        && layout.button(at).is_none()
                        && layout.distance(at) > layout.radius
                        && let Some(tile) = self.click_tile(at[0], at[1])
                    {
                        self.touch_tile(link, tile)?;
                    }
                }
            }
            Phase::Moved => {
                if let Some((contact, start)) = self.touch.tap
                    && contact == id
                    && (at[0] - start[0]).hypot(at[1] - start[1]) > 12.0 * layout.scale
                {
                    self.touch.tap = None;
                }
            }
        }
        Ok(())
    }

    /// The step of the joystick replaces the route the server still walks. A blocked direction
    /// sends no step, so the route is stopped as the direction keys stop it.
    fn take_over_from_route(&mut self, link: &PlayLink) {
        let diagonals = lock(&link.mailbox).diagonal_movement_selected;
        let Some(direction) = self.touch.clone().next_direction(diagonals) else {
            return;
        };
        self.cancel_target_move_input(link);
        if self.step_blocked(direction) {
            link.send_target_move(TargetMoveIntent::Stop);
        }
    }

    pub(in crate::play) fn pump_touch_step(&mut self, link: &PlayLink) {
        let (blocked, diagonals) = {
            let mailbox = lock(&link.mailbox);
            (
                mailbox.world_input_blocked(),
                mailbox.diagonal_movement_selected,
            )
        };
        if blocked || self.death.dead || crate::play::feature_0450_server_modal::view::active() {
            self.cancel_touch_controls();
            return;
        }
        // Never buffer a held step: a release before the next one is due stops immediately.
        if !self.step_waits()
            && self.steps.wanted.is_none()
            && let Some(direction) = self.touch.next_direction(diagonals)
        {
            self.arrow(direction);
            self.steps.repeated = true;
        }
    }

    fn touch_tile(&mut self, link: &PlayLink, tile: TileCoord) -> Result<(), BatchError> {
        match self.touch.mode {
            Some(0) => {
                self.attack_toggle_click(tile, link);
            }
            Some(1 | 3) => {
                if self.touch.mode == Some(3)
                    && (self.use_with_click(tile, link) || self.cast_at_cursor(tile))
                {
                    return Ok(());
                }
                if let Some(menu) = self.world_context(tile, link) {
                    self.world_context_choose(
                        link,
                        &menu,
                        if self.touch.mode == Some(1) {
                            Action::Look
                        } else {
                            Action::Use
                        },
                    );
                }
            }
            Some(2) => {
                self.scene.select_actor(tile)?;
                if self.scene.target().is_none_or(|target| target.tile != tile) {
                    // Empty ground: the creature chosen before is not what the player tapped.
                    return Ok(());
                }
                // Reuse Ctrl+F including visibility, generation and negotiated-capability checks.
                if let Ok(code) = KeyCode::new(9) {
                    self.target_move_input(
                        link,
                        &[NormalizedInputEvent::Key {
                            code,
                            state: ButtonState::Pressed,
                            modifiers: Modifiers::one(Modifier::Control),
                            repeat: false,
                        }],
                    );
                }
            }
            _ => {
                // A tap is a left click of the chosen mouse controls.
                #[cfg(bevy_shell)]
                {
                    // The tap is the target of an armed tool or spell, also on an NPC.
                    if self.aiming(link) {
                        return self.primary_click(tile, link);
                    }
                    let scheme = self.preferences().controls.scheme;
                    if self.loot_click(link, tile, false, None, scheme)
                        || scheme == crate::play::MouseScheme::LeftSmart
                            && self.direct_click(tile, link, scheme)
                        || scheme == crate::play::MouseScheme::Regular && self.npc_click(tile, link)
                    {
                        return Ok(());
                    }
                }
                self.primary_click(tile, link)?;
            }
        }
        Ok(())
    }
}
