use crate::input::StepDir;
use crate::play::PlayView;
use oteryn_client_simulation::walk::Glide;
use oteryn_renderer::{BatchError, TileCoord};
use std::time::{Duration, Instant};

/// The longest wait after a step in which the next one still counts as the same walk.
const WALK_ON: Duration = Duration::from_millis(50);

/// The longest stop after which the next step still keeps the pace of the walk before it.
const SAME_WALK: Duration = Duration::from_millis(600);

/// How many raised items a tile needs before a step from it can climb over what blocks the way.
const CLIMB_ITEMS: u8 = 3;

/// The blocked tiles from which the server takes the player elsewhere: the cliff and the cave of
/// the Waterfall, and the two dives of Within the Tides. They look like a wall here, and the
/// server forecasts no step onto them, so the client has to ask.
const SCRIPTED_STEPS: [(i16, i32, i32); 5] = [
    (5, 32966, 32626),
    (7, 32968, 32629),
    (8, 32967, 32630),
    (7, 33743, 32778),
    (7, 33884, 32741),
];

impl PlayView {
    fn own_forecast(&self) -> Option<&oteryn_session::WorldSpatialEntity> {
        self.appearances
            .iter()
            .find(|entry| {
                Some(entry.entity.entity.identity) == self.scene.own_identity()
                    && entry.entity.position.x == self.own.x
                    && entry.entity.position.y == self.own.y
                    && entry.entity.position.floor == self.floor
            })
            .map(|entry| &entry.entity)
    }

    /// The glide of one own step whose next step may follow after `wait`.
    pub(in crate::play) fn own_glide(
        &mut self,
        from: TileCoord,
        to: TileCoord,
        wait: Duration,
    ) -> Option<Glide> {
        self.steps.wait = wait;
        Glide::step(from, to, wait)
    }

    /// When a step sent at `now` begins. A frame sees the end of the last step only a little
    /// later, so a walk goes on from that end; otherwise the player stands for a moment on every
    /// tile.
    pub(in crate::play) fn step_start(&self, now: Instant) -> Instant {
        self.walk
            .and_then(|(_, start)| start.checked_add(self.steps.wait))
            .filter(|end| *end <= now && now.duration_since(*end) <= WALK_ON)
            .unwrap_or(now)
    }

    /// With `OTERYN_TRACE_MOTION`: what became of an own step, and the time since the last one
    /// began against the time it was to take.
    pub(in crate::play) fn trace_step(&self, what: &str, ms: u32) {
        if oteryn_client_ui::actor_motion::trace() {
            let since = self.walk.map(|(_, start)| start.elapsed().as_micros());
            let wait = self.steps.wait.as_millis();
            eprintln!("motion step {what} ms={ms} since_us={since:?} wait={wait}");
        }
    }

    fn begin_prewalk(&mut self, direction: StepDir) -> bool {
        let Some(([x, y], ms)) = self
            .own_forecast()
            .and_then(|entity| oteryn_client_ui::actor_motion::forecast(entity, direction))
        else {
            self.trace_step("unforecast", 0);
            return false;
        };
        self.trace_step("predicted", ms);
        if oteryn_client_ui::actor_motion::trace() {
            let near: Vec<_> = self
                .entities
                .iter()
                .filter(|entity| {
                    entity.position.floor == self.floor
                        && entity.position.x.abs_diff(x) <= 1
                        && entity.position.y.abs_diff(y) <= 1
                })
                .map(|entity| (entity.kind, entity.position.x - x, entity.position.y - y))
                .collect();
            eprintln!("motion step to=({x},{y}) near={near:?}");
        }
        let now = Instant::now();
        let start = self.step_start(now);
        let walking = self
            .walk
            .and_then(|(_, start)| start.checked_add(self.steps.wait))
            .is_some_and(|end| now.saturating_duration_since(end) <= SAME_WALK);
        if !walking {
            self.steps.pace.reset();
        }
        let nominal = Duration::from_millis(u64::from(ms));
        self.steps.stretch = self.steps.pace.stretch(nominal);
        let from = self.own;
        let origin = oteryn_session::ActorPosition {
            x: from.x,
            y: from.y,
            floor: self.floor,
        };
        let destination = TileCoord::new(x, y);
        self.place(oteryn_session::ActorPosition {
            x,
            y,
            floor: self.floor,
        });
        self.prewalk = Some((origin, destination));
        self.walk = self
            .own_glide(from, destination, nominal + self.steps.stretch)
            .map(|glide| (glide, start));
        true
    }

    /// A direction key: the latest press replaces a step still waiting. While a turn, a refusal
    /// or stairs hold the player, the press is lost.
    pub fn arrow(&mut self, direction: StepDir) {
        if self.death.dead || crate::play::feature_0450_server_modal::view::active() {
            return;
        }
        if self.steps.locked(Instant::now()) {
            self.steps.wanted = None;
            return;
        }
        self.steps.wanted = Some(direction);
        self.steps.repeated = false;
        self.steps.long_walk = None;
        self.inputs
            .retain(|input| !matches!(input, crate::play::Input::TargetWalk(_)));
    }

    /// [`Self::arrow`] for the automation, telling whether a step goes to the server.
    #[cfg(bevy_shell)]
    pub fn press_step(&mut self, direction: StepDir) -> crate::automation::StepPress {
        use crate::automation::StepPress;
        if self.death.dead
            || crate::play::feature_0450_server_modal::view::active()
            || self.step_waits()
        {
            return StepPress::Held;
        }
        if self.step_blocked(direction) {
            return StepPress::Blocked;
        }
        self.arrow(direction);
        StepPress::Sent
    }

    /// Whether the client itself sees that no step goes `direction`: a creature stands there, or
    /// the server forecasts none and an object does. The forecast is as old as the player's last
    /// step, so a creature that came since closes a way it still shows. Raised items under the
    /// player may let it climb, and a few blocked tiles lead elsewhere.
    pub(in crate::play) fn step_blocked(&self, direction: StepDir) -> bool {
        let Some(own) = self.own_forecast() else {
            return false;
        };
        if own
            .motion
            .is_none_or(|motion| motion.prewalk_ms.iter().all(|ms| *ms == 0))
        {
            return false;
        }
        let to = direction.from(self.own);
        let tile = (self.floor, to.x, to.y);
        let world = self.local.world();
        let raised = world
            .raised_items
            .get(&(self.floor, self.own.x, self.own.y));
        raised.is_none_or(|raised| *raised < CLIMB_ITEMS)
            && (self.creature_on(to)
                || oteryn_client_ui::actor_motion::forecast(own, direction).is_none()
                    && world.blocked_tiles.contains(&tile)
                    && !SCRIPTED_STEPS.contains(&tile))
    }

    /// A monster or an NPC of the own floor on `tile`. Players may share a tile.
    pub(in crate::play) fn creature_on(&self, tile: TileCoord) -> bool {
        use oteryn_session::EntityKind::{Creature, Npc};
        self.entities.iter().any(|entity| {
            matches!(entity.kind, Creature | Npc)
                && entity.position.floor == self.floor
                && TileCoord::new(entity.position.x, entity.position.y) == tile
        })
    }

    /// Whether the last step, its answer or a lock still holds the next one.
    pub(in crate::play) fn step_waits(&self) -> bool {
        self.in_flight
            || self.steps.locked(Instant::now())
            || (self.appearances.iter().any(|entry| {
                Some(entry.entity.entity.identity) == self.scene.own_identity()
                    && entry.entity.motion.is_some()
            }) && self
                .walk
                .is_some_and(|(_, start)| start.elapsed() < self.steps.wait))
    }

    /// The arrow-key step to send now. Ground clicks use server target walking.
    pub fn next_step(&mut self) -> Option<StepDir> {
        if self.step_waits() {
            return None;
        }
        // A wall takes the key press without a turn or a message.
        let direction = self
            .steps
            .wanted
            .take()
            .filter(|direction| !self.step_blocked(*direction));
        self.in_flight = direction.is_some();
        if direction.is_some() {
            self.steps.turn = None;
        }
        if let Some(facing) = direction
            && !self.preferences().controls.preserve_facing
        {
            self.facing = facing;
        }
        direction
    }

    /// [`Self::next_step`], redrawing at once when the player turns, so the new facing shows
    /// before the outcome arrives.
    pub(in crate::play) fn send_step(&mut self) -> Result<Option<StepDir>, BatchError> {
        let before = self.facing;
        let direction = self.next_step();
        let predicted = direction.is_some_and(|direction| self.begin_prewalk(direction));
        if self.facing != before || predicted {
            self.rebuild()?;
        }
        Ok(direction)
    }

    /// Sends the step the direction keys ask for when it is due. No spell, attack or other
    /// command waits behind it.
    pub(in crate::play) fn pump_step(
        &mut self,
        link: &crate::play::PlayLink,
    ) -> Result<(), BatchError> {
        let (blocked, diagonals) = {
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            (
                mailbox.world_input_blocked(),
                mailbox.diagonal_movement_selected || mailbox.diagonal_selected,
            )
        };
        if link.death_reset_pending() {
            return Ok(());
        }
        if link.server_modal_active() {
            // The dialog has the keyboard: neither the held key nor a waiting press walks.
            self.steps.wanted = None;
            return Ok(());
        }
        let smart = self.preferences().controls.smart_walk;
        if !blocked && let Some(direction) = self.steps.held.direction(smart, diagonals) {
            // A step still waiting follows the keys held when it goes.
            if self.steps.wanted.is_some() {
                self.steps.wanted = Some(direction);
            } else if !self.step_waits() && self.steps.held.repeats(Instant::now()) {
                // Only a step that goes now: one that waited would go after the key is up.
                self.arrow(direction);
                self.steps.repeated = true;
            }
        }
        if let Some(direction) = self.send_step()? {
            self.cancel_chase_for_walk(link);
            if link.try_ordered_step(direction) {
                self.chase_cancelled = false;
            } else {
                self.cancel_logout_step()?;
                // A held key asks again by itself while it is down.
                if !self.steps.repeated {
                    self.steps.wanted = Some(direction);
                }
            }
        }
        Ok(())
    }
}

/// Every blocked tile that the server answers with a teleport is asked for, and no other one
/// (`blocked_step_destination` of `oteryn-gameplay-dispatch-quests`).
#[cfg(test)]
#[test]
fn the_scripted_steps_are_those_of_the_content() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::Value;
    fn positions(value: &Value, keys: &[&str], found: &mut std::collections::BTreeSet<[i64; 3]>) {
        match value {
            Value::Object(fields) => {
                if let Some(key) = fields.get("key").and_then(Value::as_str)
                    && keys.contains(&key)
                    && let Some(at) = value.pointer("/selector/position")
                    && let [Some(x), Some(y), Some(floor)] =
                        ["x", "y", "floor"].map(|axis| at.get(axis).and_then(Value::as_i64))
                {
                    found.insert([-floor, x, y]);
                }
                for field in fields.values() {
                    positions(field, keys, found);
                }
            }
            Value::Array(items) => {
                for item in items {
                    positions(item, keys, found);
                }
            }
            _ => {}
        }
    }
    let quests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/quests");
    let read = |file: &str| -> Result<Value, Box<dyn std::error::Error>> {
        Ok(serde_json::from_slice(&std::fs::read(quests.join(file))?)?)
    };
    let routes = read("callback-routes.json")?;
    let names = read("native-mechanics/callback-identities.json")?;
    let keys: Vec<&str> = routes["waterfalls"]
        .as_array()
        .ok_or("waterfalls")?
        .iter()
        .chain([&names["reef_dive"], &names["pearl_dive"]])
        .filter_map(Value::as_str)
        .collect();
    let mut found = std::collections::BTreeSet::new();
    for file in [
        "shared-access-callbacks.json",
        "authored-bindings/within_the_tides_journey.json",
    ] {
        positions(&read(file)?, &keys, &mut found);
    }
    let asked: std::collections::BTreeSet<[i64; 3]> = SCRIPTED_STEPS
        .map(|(floor, x, y)| [i64::from(floor), i64::from(x), i64::from(y)])
        .into();
    assert_eq!(found, asked);
    assert_eq!(found.len(), keys.len());
    Ok(())
}
