use crate::input::StepDir;
use crate::play::PlayView;
use oteryn_client_simulation::movement::{DEFAULT_GROUND_SPEED, StepSpeedTable};
use oteryn_renderer::BatchError;
use oteryn_session::{StepDirection, StepDisposition, StepOutcome};
use std::time::{Duration, Instant};

/// A character's step before any step has set the pace: base speed 110 on ground speed 150.
fn default_step_duration() -> Duration {
    StepSpeedTable::embedded()
        .and_then(|table| table.step_duration(110, DEFAULT_GROUND_SPEED))
        .unwrap_or(Duration::from_millis(550))
}

/// Actual step replies observed by this view, never inferred from input or position.
#[cfg(bevy_shell)]
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct StepReceipt {
    pub(in crate::play) reply_count: u64,
    pub(in crate::play) command_id: u64,
    pub(in crate::play) result_server_sequence: u64,
    pub(in crate::play) accepted: bool,
    pub(in crate::play) moved: bool,
    pub(in crate::play) disposition: &'static str,
}

#[cfg(bevy_shell)]
impl StepReceipt {
    /// The reply count and whether the latest reply was an accepted command that moved.
    pub const fn accepted_move(&self) -> (u64, bool) {
        (self.reply_count, self.accepted && self.moved)
    }

    pub(in crate::play) const fn disposition_name(disposition: StepDisposition) -> &'static str {
        match disposition {
            StepDisposition::Moved => "moved",
            StepDisposition::Blocked => "blocked",
            StepDisposition::Rejected => "rejected",
            StepDisposition::TooEarly => "too_early",
        }
    }
}

/// A picture older than this is no longer being made.
const STALE_PICTURE: Duration = Duration::from_millis(100);

/// How long the client sends no step after a refused one, as OTClient.
const REFUSED_STEP_LOCK: Duration = Duration::from_millis(250);
/// How long it sends none after stairs or a teleport.
const RELOCATED_LOCK: Duration = Duration::from_millis(50);
/// How long the old floor stays in view after stairs when the map of the new one does not come.
const ARRIVAL_WAIT: Duration = Duration::from_millis(500);
/// How long it sends none after the arrow of a turn goes up.
const TURN_KEY_LOCK: Duration = Duration::from_millis(200);

pub(in crate::play) const fn drawn_direction(direction: StepDirection) -> StepDir {
    match direction {
        StepDirection::North => StepDir::North,
        StepDirection::East => StepDir::East,
        StepDirection::South => StepDir::South,
        StepDirection::West => StepDir::West,
        StepDirection::NorthEast => StepDir::NorthEast,
        StepDirection::SouthEast => StepDir::SouthEast,
        StepDirection::SouthWest => StepDir::SouthWest,
        StepDirection::NorthWest => StepDir::NorthWest,
    }
}

pub(in crate::play) const fn step_direction(direction: StepDir) -> StepDirection {
    match direction {
        StepDir::North => StepDirection::North,
        StepDir::East => StepDirection::East,
        StepDir::South => StepDirection::South,
        StepDir::West => StepDirection::West,
        StepDir::NorthEast => StepDirection::NorthEast,
        StepDir::SouthEast => StepDirection::SouthEast,
        StepDir::SouthWest => StepDirection::SouthWest,
        StepDir::NorthWest => StepDirection::NorthWest,
    }
}

impl PlayView {
    /// When the own step now being smoothed began; `None` at rest or after a snap.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub(crate) fn walk_started(&self) -> Option<Instant> {
        self.walk.map(|(_, started)| started)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub(crate) fn walk_duration(&self) -> Option<Duration> {
        self.walk.map(|(glide, _)| glide.duration())
    }

    /// Screen pixels the world scrolls by at `now` while the camera follows the own step.
    #[must_use]
    pub fn camera_offset(&self, now: Instant) -> Option<[f32; 2]> {
        let (glide, started) = self.walk?;
        let elapsed = now.saturating_duration_since(started);
        (!glide.finished(elapsed))
            .then(|| glide.camera_offset(elapsed, self.scene.view().tile_px() as f32))
    }

    /// The camera of the picture now being made. Every part of a frame takes the walk from the
    /// same moment; each at its own time, the player, the map and the names tremble against each
    /// other.
    #[must_use]
    pub fn drawn_camera(&self) -> Option<[f32; 2]> {
        let now = Instant::now();
        let at = self
            .steps
            .drawn_at
            .filter(|at| now.saturating_duration_since(*at) < STALE_PICTURE);
        self.camera_offset(at.unwrap_or(now))
    }

    pub(in crate::play) fn face_confirmed_step(&mut self, from: oteryn_renderer::TileCoord) {
        use StepDir::*;
        if self.preferences().controls.preserve_facing || from == self.own {
            return;
        }
        if let Some(facing) = [
            North, NorthEast, East, SouthEast, South, SouthWest, West, NorthWest,
        ]
        .into_iter()
        .find(|direction| direction.from(from) == self.own)
        {
            self.facing = facing;
        }
    }

    /// After stairs or a jump from `before` a held key does not walk straight on.
    pub(in crate::play) fn hold_after_relocation(
        &mut self,
        (tile, floor): (oteryn_renderer::TileCoord, i16),
    ) {
        if floor != self.floor || tile.x.abs_diff(self.own.x) > 1 || tile.y.abs_diff(self.own.y) > 1
        {
            self.steps.lock(Instant::now(), RELOCATED_LOCK);
        }
    }

    /// Stairs answered before the map of the new floor is here: the step is drawn on over the old
    /// floor, or the picture would be empty for a moment.
    fn waits_for_the_floor(&mut self, outcome: &StepOutcome, now: Instant) -> bool {
        let Some(delta) = &outcome.world_spatial_delta else {
            return false;
        };
        let position = delta.value.actor_position;
        if !self.live_map || self.map_floor != Some(self.floor) || position.floor == self.floor {
            return false;
        }
        self.steps.wanted = None;
        self.steps.arriving = now.checked_add(ARRIVAL_WAIT).map(|until| (position, until));
        self.steps.arriving.is_some()
    }

    /// Ends the wait on the stairs: the map of the new floor came, or it takes too long.
    pub(in crate::play) fn arrive_on_the_floor(
        &mut self,
        now: Instant,
    ) -> Result<(), BatchError> {
        let late = |(_, until): &mut (oteryn_session::ActorPosition, Instant)| now >= *until;
        let Some((position, _)) = self.steps.arriving.take_if(late) else {
            return Ok(());
        };
        let before = (self.own, self.floor);
        self.prewalk = None;
        self.place(position);
        self.hold_after_relocation(before);
        self.rebuild()
    }

    /// A refused step ends the walk for a moment and turns the player back to where the server
    /// has it looking.
    fn refuse_step(&mut self, now: Instant) {
        use oteryn_session::EntityDetail::{Actor, ActorWithIcons};
        self.steps.wanted = None;
        self.steps.lock(now, REFUSED_STEP_LOCK);
        let own = self.scene.own_identity();
        let looking = self
            .appearances
            .iter()
            .find(|entry| Some(entry.entity.entity.identity) == own)
            .and_then(|entry| match entry.entity.detail {
                Actor { direction, .. } | ActorWithIcons { direction, .. } => Some(direction),
                _ => None,
            });
        if let Some(direction) = looking {
            self.facing = drawn_direction(direction);
        }
    }

    /// Applies one step outcome: the domain-1 delta moves the own actor, the domain-2 delta
    /// moves a marker. Target walking is owned by the server.
    pub fn apply(&mut self, outcome: &StepOutcome) -> Result<(), BatchError> {
        self.in_flight = false;
        self.trace_step(&format!("{:?}", outcome.disposition), outcome.step_wait_ms);
        let now = Instant::now();
        let moved = outcome.disposition == StepDisposition::Moved;
        let previous = self.walk;
        if moved && self.waits_for_the_floor(outcome, now) {
            if let Some(delta) = &outcome.world_object_overlay_delta {
                self.set_marker(&delta.value);
            }
            return self.rebuild();
        }
        let prediction = self.prewalk.take();
        if !moved && let Some((origin, _)) = prediction {
            self.place(origin);
        }
        if !moved {
            self.walk = None;
            self.refuse_step(now);
        }
        if let Some(delta) = &outcome.world_spatial_delta {
            let (from, floor) = (self.own, self.floor);
            self.place(delta.value.actor_position);
            self.hold_after_relocation((from, floor));
            if moved && floor == self.floor {
                self.face_confirmed_step(from);
                // Arrival gaps contain transport jitter, not the server's movement clock.
                let duration = if outcome.step_wait_ms == 0 {
                    default_step_duration()
                } else {
                    Duration::from_millis(u64::from(outcome.step_wait_ms))
                };
                if let Some((origin, predicted)) = prediction {
                    let duration = duration + self.steps.stretch;
                    if let Some((_, started)) = previous {
                        let after = now.saturating_duration_since(started);
                        self.steps.pace.answered(after, duration);
                    }
                    self.walk = (predicted == self.own)
                        .then(|| {
                            self.own_glide(
                                oteryn_renderer::TileCoord::new(origin.x, origin.y),
                                predicted,
                                duration,
                            )
                            .zip(previous)
                            .map(|(glide, (drawn, started))| {
                                // A late answer with a longer step does not pull a player back
                                // who already stands on the new tile.
                                let stands = drawn.finished(now.saturating_duration_since(started));
                                (if stands { drawn } else { glide }, started)
                            })
                        })
                        .flatten();
                } else {
                    // The step's own visibility update may arrive first and start the walk.
                    self.walk = self
                        .own_glide(from, self.own, duration)
                        .map(|glide| {
                            let glide = previous.map_or(glide, |(old, start)| {
                                glide.continuing(old, now.saturating_duration_since(start))
                            });
                            (glide, now)
                        })
                        .or(self.walk);
                }
            }
        }
        if let Some(delta) = &outcome.world_object_overlay_delta {
            self.set_marker(&delta.value);
        }
        self.rebuild()
    }
}

impl crate::play::Outbox {
    pub(in crate::play) fn diagonal_movement_initialize(&self, selected: bool) {
        crate::play::mailbox::lock(&self.0).diagonal_movement_selected = selected;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl crate::play::Outbox {
    pub fn bevy_diagonal_movement_selected(&self, selected: bool) {
        self.diagonal_movement_initialize(selected);
    }
}
impl PlayView {
    /// Releases, focus resets and modifier keys must arrive even when another handler consumes
    /// the input.
    pub fn observe_arrow_releases(
        &mut self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) {
        use oteryn_input_actions::{ButtonState, NormalizedInputEvent as Event};
        self.steps.held.observe(events);
        for event in events {
            // The keys of a lost window are up, so the step that still waits for its turn is off.
            if matches!(
                event,
                Event::FocusChanged { focused: false } | Event::DeviceLost
            ) {
                self.steps.wanted = None;
            }
            if let Event::Key {
                code,
                state: ButtonState::Released,
                ..
            } = event
                && self.steps.turn_key == Some(*code)
            {
                self.steps.turn_key = None;
                self.steps.lock(Instant::now(), TURN_KEY_LOCK);
            }
        }
    }

    /// The arrow and keypad keys walk while no modifier is held.
    pub fn walk_input(
        &mut self,
        link: &crate::play::PlayLink,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        use oteryn_input_actions::{Modifiers, NormalizedInputEvent as Event};
        let (blocked, diagonals) = {
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            (
                mailbox.world_input_blocked(),
                mailbox.diagonal_movement_selected || mailbox.diagonal_selected,
            )
        };
        let now = Instant::now();
        let mut pressed = false;
        for event in events {
            if matches!(event, Event::Key { modifiers, .. } if *modifiers == Modifiers::NONE) {
                pressed |= self.steps.held.press(event, now);
            }
        }
        if !pressed || blocked {
            return false;
        }
        let smart = self.preferences().controls.smart_walk;
        let Some(direction) = self.steps.held.direction(smart, diagonals) else {
            return false;
        };
        self.arrow(direction);
        true
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn bevy_diagonal_fixture(outbox: &crate::play::Outbox) {
    outbox.diagonal_movement_initialize(true);
}

impl PlayView {
    /// Pick world artwork in scene pixels, reversing the walking camera translation.
    pub fn click_tile(&self, x: f64, y: f64) -> Option<oteryn_renderer::TileCoord> {
        let view = self.scene.view();
        let (w, h) = view.viewport_px();
        if !x.is_finite()
            || !y.is_finite()
            || x < 0.
            || y < 0.
            || x >= f64::from(w)
            || y >= f64::from(h)
        {
            return None;
        }
        let [dx, dy] = if self.shared_frontend {
            self.drawn_camera().unwrap_or([0.; 2])
        } else {
            [0.; 2]
        };
        let side = f64::from(view.tile_px());
        let tile = oteryn_renderer::TileCoord::new(
            view.origin()
                .x
                .checked_add(((x - f64::from(dx)) / side).floor() as i32)?,
            view.origin()
                .y
                .checked_add(((y - f64::from(dy)) / side).floor() as i32)?,
        );
        // Nothing is known about a tile beyond the ones that the server keeps current.
        crate::scene::SceneSize::LIVE
            .reaches((self.own.x, self.own.y), (tile.x, tile.y))
            .then_some(tile)
    }
}
