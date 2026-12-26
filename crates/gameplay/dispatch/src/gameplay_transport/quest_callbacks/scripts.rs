//! Runs the `quest_script` rows: conditions with their own refusal, timed locks and delayed steps.
//!
//! Locks and waiting steps are Channel memory. A restart drops both, and the map comes back as its
//! file shows it, so a change that a later step would have undone is gone as well. Nothing that a
//! player keeps waits here except a due credit, which is tried again while the Channel runs.
use super::script_actors::{
    Killer, chosen, creature_event, facing, first_health, heal_creature, move_creature, roll,
    send_back,
};
use super::script_players::{carried_keys, held};
use super::*;
use crate::content::{LogicalCell, QualifiedNativeEntryRoom};
use crate::durability::quest_state::SourceStepOccurrence;
use crate::gameplay_transport::attack::in_protection_zone_rule;
use crate::gameplay_transport::encounter_phases::KillCharge;
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
use crate::map::facts::TimedSwapTile;
use oteryn_gameplay_quests::quest::quest_scripts::{
    self, Action, Area, Check, Condition, Killers, LockScope, Otherwise, Script,
};
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::interned;
use oteryn_protocol_oteryn::world_object::UseIntent;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_LOCKS: usize = 4_096;
const MAX_RUNNING: usize = 1_024;
const MAX_OWED: usize = 1_024;
const MAX_PASSED: usize = 4_096;
/// A credit that meets a busy Character or holder is tried again this often.
const CREDIT_TRIES: u8 = 30;
const SECOND_US: u64 = 1_000_000;

/// Who started a script, and where.
#[derive(Clone, Debug)]
pub(super) struct Turn {
    pub(super) actor: ExactActorRef,
    /// Nobody when a creature or the clock started it.
    pub(super) session: Option<GameSessionId>,
    pub(super) id: CommandId,
    pub(super) at: Position,
    /// The tile that a creature came from.
    pub(super) from: Option<Position>,
    /// The players who hurt the creature that died, when the script asks for them.
    pub(super) killers: Arc<[Killer]>,
    /// The creature that the item was used on, or that started the script.
    pub(super) target: Option<ExactActorRef>,
    /// The items that the player had when the script started, when it asks for them.
    pub(super) carried: Option<Arc<BTreeSet<String>>>,
}

impl Turn {
    pub(super) fn of_player(actor: ExactActorRef, command: CommandRef, at: Position) -> Self {
        Self {
            actor,
            session: Some(command.game_session_id()),
            id: command.command_id(),
            at,
            from: None,
            killers: Arc::default(),
            target: None,
            carried: None,
        }
    }

    /// Started by this creature, which is at `at`.
    pub(super) fn of_creature(actor: ExactActorRef, id: CommandId, at: Position) -> Self {
        Self {
            actor,
            session: None,
            id,
            at,
            from: None,
            killers: Arc::default(),
            target: Some(actor),
            carried: None,
        }
    }

    fn command(&self) -> Option<CommandRef> {
        self.session
            .map(|session| CommandRef::new(session, self.id))
    }

    /// The command that a credit of this player is bound to: the one of the trigger, or the
    /// player's own when no player started the script.
    fn command_for(&self, session: GameSessionId) -> CommandRef {
        CommandRef::new(self.session.unwrap_or(session), self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LockOwner {
    Shared,
    Tile(Position),
    Player(GameSessionId),
}

type LockKey = (String, LockOwner);

fn lock_key(lock: &str, scope: LockScope, turn: &Turn) -> LockKey {
    let owner = match scope {
        LockScope::Shared => LockOwner::Shared,
        LockScope::Tile => LockOwner::Tile(turn.at),
        LockScope::Player => turn
            .session
            .map_or(LockOwner::Tile(turn.at), LockOwner::Player),
    };
    (lock.to_owned(), owner)
}

#[derive(Clone)]
struct Running {
    script: &'static Script,
    turn: Turn,
    step: usize,
    start_us: u64,
    due_us: u64,
}

/// What a script owes a player.
#[derive(Clone, Debug)]
enum Debt {
    Credit {
        callback: String,
        /// The player has to wear one of these, or nothing is asked.
        wearing: &'static [String],
    },
    /// The first of these worn items becomes the second.
    Exchange(&'static str, &'static str),
    /// One of these worn items falls to the ground.
    Drop(&'static [String]),
}

#[derive(Clone)]
struct Owed {
    debt: Debt,
    actor: ExactActorRef,
    session: GameSessionId,
    command: CommandRef,
    tries: u8,
    due_us: u64,
}

/// The conditions of this command hold, so its repeat is not asked again.
struct Passed {
    command: CommandRef,
    callback: String,
    ran: bool,
    locks: Vec<(LockKey, u64)>,
}

#[derive(Default)]
pub(super) struct Scripts {
    locks: BTreeMap<LockKey, u64>,
    running: Vec<Running>,
    owed: BTreeMap<u64, Owed>,
    passed: BTreeMap<GameSessionId, Passed>,
    next: u64,
    /// When each repeated script runs next, in the order of the rows.
    repeats: Vec<u64>,
    /// The hits that each `on.hurt` script knows of each creature.
    pub(super) hits: Vec<(usize, ExactActorRef, u64)>,
    /// The items that players wore when the `on.worn` scripts looked last.
    pub(super) worn: BTreeSet<(GameSessionId, [u8; 16])>,
    /// When the scripts that repeat while an item is worn run next, with the number of the row.
    pub(super) worn_due: BTreeMap<(GameSessionId, [u8; 16], usize), u64>,
    pub(super) look_due_us: u64,
    /// The rows that nothing provides were written to the log.
    pub(super) rows_checked: bool,
}

impl Scripts {
    fn is_locked(&self, key: &LockKey, now_us: u64) -> bool {
        self.locks.get(key).is_some_and(|until| *until > now_us)
    }

    fn lock(&mut self, key: LockKey, for_ms: u32, now_us: u64) -> u64 {
        if for_ms == 0 {
            self.locks.remove(&key);
            return now_us;
        }
        if self.locks.len() >= MAX_LOCKS {
            self.locks.retain(|_, until| *until > now_us);
        }
        let until = now_us.saturating_add(u64::from(for_ms) * 1_000);
        self.locks.insert(key, until);
        until
    }

    /// Room for the later steps of one more script.
    fn accepts(&self, script: &Script) -> bool {
        !script.is_delayed() || self.running.len() < MAX_RUNNING
    }

    fn knows(&self, callback: &str, turn: &Turn) -> bool {
        turn.command().is_some_and(|command| {
            self.passed
                .get(&command.game_session_id())
                .is_some_and(|passed| passed.command == command && passed.callback == callback)
        })
    }

    /// Takes the locks of the trigger, so that a second player who comes before the commit finds
    /// them.
    fn pass<'a>(
        &mut self,
        callback: &str,
        turn: &Turn,
        scripts: impl Iterator<Item = &'a Script>,
        now_us: u64,
    ) {
        let Some(command) = turn.command() else {
            return;
        };
        let mut locks = Vec::new();
        for (lock, scope, for_ms) in scripts.flat_map(Script::first_locks) {
            let key = lock_key(lock, scope, turn);
            let until = self.lock(key.clone(), for_ms, now_us);
            locks.push((key, until));
        }
        if self.passed.len() >= MAX_PASSED {
            self.passed.clear();
        }
        self.passed.insert(
            command.game_session_id(),
            Passed {
                command,
                callback: callback.to_owned(),
                ran: false,
                locks,
            },
        );
    }

    /// The row did not commit: its locks open again, unless somebody renewed them.
    pub(super) fn fail(&mut self, callback: &str, turn: &Turn) {
        if !self.knows(callback, turn) {
            return;
        }
        let Some(passed) = turn
            .session
            .and_then(|session| self.passed.remove(&session))
        else {
            return;
        };
        for (key, until) in passed.locks {
            if self.locks.get(&key) == Some(&until) {
                self.locks.remove(&key);
            }
        }
    }

    /// Whether the steps after this commit still have to run.
    fn first_run(&mut self, callback: &str, turn: &Turn) -> bool {
        if !self.knows(callback, turn) {
            return true;
        }
        turn.session
            .and_then(|session| self.passed.get_mut(&session))
            .is_none_or(|passed| !std::mem::replace(&mut passed.ran, true))
    }

    fn has_due(&self, now_us: u64) -> bool {
        self.running.iter().any(|running| running.due_us <= now_us)
    }

    fn take_due(&mut self, now_us: u64) -> Vec<Running> {
        let (due, waiting) = std::mem::take(&mut self.running)
            .into_iter()
            .partition(|running| running.due_us <= now_us);
        self.running = waiting;
        due
    }

    fn owe(&mut self, owed: Owed) -> bool {
        if self.owed.len() >= MAX_OWED {
            return false;
        }
        self.next = self.next.wrapping_add(1);
        self.owed.insert(self.next, owed);
        true
    }

    fn next_due_us(&self) -> Option<u64> {
        let running = self.running.iter().map(|running| running.due_us);
        running
            .chain(self.owed.values().map(|owed| owed.due_us))
            .chain(self.repeats.iter().copied())
            .chain((self.look_due_us != 0).then_some(self.look_due_us))
            .min()
    }

    /// The numbers of the repeated scripts that are due. The first call only starts the clock.
    pub(super) fn take_repeats(&mut self, intervals_ms: &[u32], now_us: u64) -> Vec<usize> {
        let next = |ms: u32| now_us.saturating_add(u64::from(ms) * 1_000);
        if self.repeats.len() != intervals_ms.len() {
            self.repeats = intervals_ms.iter().map(|ms| next(*ms)).collect();
            return Vec::new();
        }
        let mut due = Vec::new();
        for (number, (at, ms)) in self.repeats.iter_mut().zip(intervals_ms).enumerate() {
            if *at <= now_us {
                *at = next(*ms);
                due.push(number);
            }
        }
        due
    }
}

impl PendingCallbacks {
    pub(super) fn next_script_due_us(&self) -> Option<u64> {
        self.scripts.lock().ok()?.next_due_us()
    }
}

/// What the conditions look at.
struct Look<'a> {
    map: &'a BundleMap,
    runtime: &'a ChannelRuntimeV1,
    states: &'a ChannelSpellStates,
    scripts: &'a Scripts,
    track: &'a dyn Fn(&str) -> Option<i64>,
    clock_s: Option<i64>,
    now_us: u64,
    waits: &'a BossWaits,
    /// What the player wears now, when it is known.
    worn: &'a dyn Fn() -> Option<Arc<[String]>>,
    room: Option<&'a QualifiedNativeEntryRoom>,
}

/// The seconds until the player may fight a boss again. A boss that could not be read is absent.
pub(super) type BossWaits = BTreeMap<&'static str, u64>;

pub(super) fn place_of(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<Position> {
    let at = native(runtime.read_actor_position(actor).ok()?.position())?;
    Some(Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    })
}

/// The players and creatures in the area. A player has a session.
pub(super) fn inside(
    runtime: &ChannelRuntimeV1,
    area: &Area,
) -> Vec<(ExactActorRef, Position, Option<GameSessionId>)> {
    let (across, down) = (area.to.x - area.from.x, area.to.y - area.from.y);
    let centre = local(Position {
        x: area.from.x + across / 2,
        y: area.from.y + down / 2,
        floor: area.from.floor,
    });
    runtime
        .positioned_actors_near(centre, across.max(down).div_ceil(2))
        .map(|rows| {
            rows.iter()
                .filter_map(|(actor, snapshot, session)| {
                    let at = native(snapshot.position())?;
                    let at = Position {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    };
                    area.contains(at).then_some((*actor, at, *session))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The living players that an action reaches: those in the area, or the one of the script.
fn reached(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    turn: &Turn,
    area: Option<&Area>,
) -> Vec<(ExactActorRef, GameSessionId)> {
    let mut players: Vec<_> = match area {
        Some(area) => inside(runtime, area)
            .into_iter()
            .filter_map(|(actor, _, session)| Some((actor, session?)))
            .collect(),
        None => turn
            .session
            .map(|session| (turn.actor, session))
            .into_iter()
            .collect(),
    };
    players.retain(|(actor, session)| {
        !states.is_dead(*actor) && runtime.player_control_facts(*actor, *session).is_ok()
    });
    players
}

/// The living creatures of these kinds in the area, with their keys.
pub(super) fn creatures_inside(
    runtime: &ChannelRuntimeV1,
    kinds: &[String],
    area: &Area,
) -> Vec<(ExactActorRef, Position, String)> {
    inside(runtime, area)
        .into_iter()
        .filter(|(_, _, session)| session.is_none())
        .filter_map(|(actor, at, _)| {
            let key = runtime.current_live_creature_identity(actor).ok()?;
            let key = std::str::from_utf8(key).ok()?;
            (kinds.is_empty() || kinds.iter().any(|kind| kind == key))
                .then(|| (actor, at, key.to_owned()))
        })
        .collect()
}

pub(super) fn shows(map: &BundleMap, position: Position, appearance: u16) -> bool {
    tile_entries(map, local(position)).is_some_and(|tile| {
        tile.entries
            .iter()
            .any(|(_, entry)| entry.appearance_id == appearance)
    })
}

fn between<T: PartialOrd>(value: T, minimum: Option<T>, maximum: Option<T>) -> bool {
    minimum.is_none_or(|minimum| value >= minimum) && maximum.is_none_or(|maximum| value <= maximum)
}

fn spawn_on_entry(
    runtime: &mut ChannelRuntimeV1,
    turn: &Turn,
    creature: &str,
) -> Option<ExactActorRef> {
    let health = runtime.companion_policy(creature).ok()?.maximum_health;
    runtime
        .commit_quest_creature_spawn(&[(creature, health, local(turn.at))])
        .ok()?
        .pop()
}

/// Whether the time in this track is so many seconds old.
fn elapsed(stored: i64, after_s: u32, clock_s: i64) -> bool {
    stored <= 0 || clock_s >= stored.saturating_add(i64::from(after_s))
}

/// Nothing when the value cannot be read now. Then the condition fails, also with `not`.
fn check(look: &Look<'_>, turn: &Turn, check: &Check) -> Option<bool> {
    Some(match check {
        Check::Track {
            track,
            minimum,
            maximum,
        } => between((look.track)(track)?, *minimum, *maximum),
        Check::Timer { track, after_s } => elapsed((look.track)(track)?, *after_s, look.clock_s?),
        Check::Level { minimum, maximum } => {
            let state = look.states.get(look.runtime, turn.actor, turn.session?)?;
            between(state.character_facts().level, *minimum, *maximum)
        }
        Check::Inside(area) => area.contains(place_of(look.runtime, turn.actor)?),
        Check::TargetInside(area) => turn
            .target
            .is_some_and(|target| area.contains(place_of(look.runtime, target).unwrap_or(turn.at))),
        Check::CreatureHealth {
            creatures,
            area,
            minimum,
            maximum,
        } => first_health(look.runtime, creatures, area)
            .is_some_and(|health| between(health, minimum.map(u64::from), maximum.map(u64::from))),
        Check::Carries { items } => {
            let carried = turn.carried.as_deref()?;
            items.iter().any(|item| carried.contains(item))
        }
        Check::Wears { items } => (look.worn)()?.iter().any(|item| items.contains(item)),
        Check::ProtectionZone {} => {
            let at = look
                .runtime
                .read_actor_position(turn.actor)
                .ok()?
                .position();
            in_protection_zone_rule(
                look.room?,
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            )?
        }
        Check::Object {
            position,
            appearance,
        } => shows(look.map, position.unwrap_or(turn.at), *appearance),
        Check::Creatures {
            creatures,
            area,
            at_least,
        } => creatures_inside(look.runtime, creatures, area).len() >= usize::from(*at_least),
        Check::Players { area, at_least } => {
            reached(look.runtime, look.states, turn, Some(area)).len() >= usize::from(*at_least)
        }
        Check::Unlocked { lock, scope } => !look
            .scripts
            .is_locked(&lock_key(lock, *scope, turn), look.now_us),
        Check::Roll { from, to, of, die } => {
            (*from..=*to).contains(&roll(look.runtime, turn, (*die, *of))?)
        }
        Check::Facing(way) => facing(look.runtime, turn.actor)? == *way,
        Check::Outfit { looks } => look
            .states
            .get(look.runtime, turn.actor, turn.session?)?
            .owned_conditions()
            .outfit_at(look.now_us)
            .is_some_and(|worn| looks.contains(&worn)),
        Check::BossReady { boss, .. } => *look.waits.get(boss.as_str())? == 0,
        Check::Any(checks) => {
            let answers: Vec<_> = checks
                .iter()
                .map(|one| self::check(look, turn, one))
                .collect();
            if !answers.contains(&Some(true)) && answers.contains(&None) {
                return None;
            }
            answers.contains(&Some(true))
        }
    })
}

/// The first condition that does not hold.
fn failing<'a>(look: &Look<'_>, turn: &Turn, conditions: &'a [Condition]) -> Option<&'a Condition> {
    conditions
        .iter()
        .find(|condition| check(look, turn, &condition.check).is_none_or(|on| on == condition.not))
}

/// At least one point, so that the hit is felt at any level.
fn part_of(maximum: u32, percent: u8) -> u32 {
    let part = u64::from(maximum) * u64::from(percent) / 100;
    u32::try_from(part).unwrap_or(u32::MAX).max(1)
}

/// The tiles of an action; none written means the tile of the trigger.
fn tiles<'a>(positions: &'a [Position], turn: &'a Turn) -> &'a [Position] {
    if positions.is_empty() {
        std::slice::from_ref(&turn.at)
    } else {
        positions
    }
}

fn transform(map: &BundleMap, position: Position, from: u16, to: u16) -> bool {
    let found = tile_entries(map, local(position)).and_then(|tile| {
        tile.entries
            .into_iter()
            .find(|(_, entry)| entry.appearance_id == from)
    });
    let Some((key, _)) = found else { return false };
    if key >> 62 == 2 {
        return map
            .facts
            .compare_transform_movement_item(key, map.facts.object_revision(key), to);
    }
    map.facts
        .quest_callback_replacement(key, to)
        .is_some_and(|after| {
            map.facts.apply_quest_callback(
                key,
                map.facts.object_revision(key),
                after,
                &[],
                &[],
                false,
                None,
            )
        })
}

fn remove(map: &BundleMap, position: Position, appearance: u16) {
    let entries = tile_entries(map, local(position)).map(|tile| tile.entries);
    for (depth, (key, entry)) in entries.unwrap_or_default().into_iter().enumerate() {
        if entry.appearance_id != appearance {
            continue;
        }
        if key >> 62 == 2 {
            map.facts
                .remove_movement_item(tile(position), key, appearance);
        } else if depth != 0 {
            // An object of the map file is hidden until a restart. The ground always stays.
            map.facts.apply_quest_callback(
                key,
                map.facts.object_revision(key),
                entry,
                &[key],
                &[],
                false,
                None,
            );
        }
    }
}

/// A player and the keys of what the player wears, when that is known.
type Paid = (ExactActorRef, GameSessionId, Option<Arc<[String]>>);

pub(super) type Guards<'a, 'b> = (&'a mut ChannelRuntimeV1, &'b mut ChannelSpellStates);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The value that the player's current copy shows. The row itself reads the stored one again.
    fn shown_track(&self, session: GameSessionId, track: &str) -> Option<i64> {
        let sessions = self.states.quest_sessions.lock().ok()?;
        let copy = sessions.get(&session)?.copy.as_ref()?;
        copy.tracks().get(track).copied().or_else(|| {
            self.quest_catalogue
                .as_ref()?
                .track(track)
                .map(|track| track.initial)
        })
    }

    fn world_seconds(&self) -> Option<i64> {
        let clock =
            crate::gameplay_transport::connection::FreshAdmissionAuthority::world_clock_utc_ms(
                self,
            );
        i64::try_from(clock? / 1_000).ok()
    }

    fn first_failing<'a>(
        &self,
        map: &BundleMap,
        (runtime, states): (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        conditions: &'a [Condition],
        waits: &BossWaits,
    ) -> Result<(), Option<&'a Condition>> {
        if conditions.is_empty() {
            return Ok(());
        }
        let Ok(scripts) = self.states.quest_callbacks.scripts.lock() else {
            return Err(None);
        };
        let look = Look {
            map,
            runtime,
            states,
            scripts: &scripts,
            track: &|track| self.shown_track(turn.session?, track),
            clock_s: self.world_seconds(),
            now_us: self.owner_now().get(),
            waits,
            worn: &|| self.worn_now(turn.session?),
            room: self.rooms().gate_monster_ai(),
        };
        failing(&look, turn, conditions).map_or(Ok(()), |condition| Err(Some(condition)))
    }

    /// Tells the player why, and answers whether the scripts let the trigger go on.
    pub(super) fn admits(
        &self,
        map: &BundleMap,
        (runtime, states): Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool {
        let room = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|scripts| scripts.accepts(script));
        if !room {
            super::super::operator_event("event=quest_script_refused reason=full");
            return false;
        }
        match self.first_failing(map, (&*runtime, &*states), turn, &script.require, waits) {
            Ok(()) => true,
            Err(refusal) => {
                if let (Some(refusal), Some(session)) = (refusal, turn.session) {
                    self.refuse((runtime, states), map, (turn, session), refusal, waits);
                }
                false
            }
        }
    }

    /// Asked before the callback row runs. The conditions only choose the refusal: the row keeps
    /// its own storage guards, which its transaction reads again.
    pub(super) async fn scripts_admit(&self, callback: &str, turn: &Turn) -> bool {
        let scripts = quest_scripts::of_callback(callback);
        if scripts.is_empty() {
            return true;
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let waits = self.boss_waits(turn, scripts).await;
        let turn = &self.with_carried(turn.clone(), scripts).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let known = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|registry| registry.knows(callback, turn));
        if known {
            return true;
        }
        if !scripts
            .iter()
            .all(|script| self.admits(map, (&mut runtime, &mut states), turn, script, &waits))
        {
            return false;
        }
        let now = self.owner_now().get();
        self.states
            .quest_callbacks
            .scripts
            .lock()
            .map(|mut registry| registry.pass(callback, turn, scripts.iter().copied(), now))
            .is_ok()
    }

    /// Called with the result of the row that [`Self::scripts_admit`] let go on.
    pub(super) async fn settle_scripts(&self, callback: &str, turn: &Turn, result: UseDisposition) {
        let scripts = quest_scripts::of_callback(callback);
        if scripts.is_empty() {
            return;
        }
        let run = {
            let Ok(mut registry) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            match result {
                UseDisposition::Committed => registry.first_run(callback, turn),
                // The row may still commit when the client repeats the command.
                UseDisposition::StaleState => false,
                _ => {
                    registry.fail(callback, turn);
                    false
                }
            }
        };
        if run && let Some(map) = self.bundle_map() {
            let turn = self.with_carried(turn.clone(), scripts).await;
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            for script in scripts {
                self.start_script((&mut runtime, &mut states), map, script, turn.clone());
            }
        }
    }

    /// Every step that no callback row owns. Answers where the player stands then.
    pub(super) async fn step_scripts(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        if origin.position() == entered.position() {
            return entered;
        }
        let Some(at) = native(entered.position()) else {
            return entered;
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let scripts = quest_scripts::at_step(at);
        if scripts.is_empty() {
            return entered;
        }
        let (Some(map), Some(command)) = (
            self.bundle_map(),
            step_command(actor, session, entered.revision(), self.reset_epoch),
        ) else {
            return entered;
        };
        // Chosen before the first one runs: a script that turns the tile to its next form must
        // not start the script of that form in the same step.
        let chosen: Vec<&'static Script> = scripts
            .iter()
            .filter(|(step, _)| step.appearance.is_none_or(|shown| shows(map, at, shown)))
            .map(|(_, script)| *script)
            .collect();
        if chosen.is_empty() {
            return entered;
        }
        let turn = Turn::of_player(actor, command, at);
        let waits = self.boss_waits(&turn, &chosen).await;
        let turn = self.with_carried(turn, &chosen).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        for script in chosen {
            // A script that took the player away ends the others of this tile.
            if states.is_dead(actor) || runtime.read_actor_position(actor) != Ok(entered) {
                break;
            }
            if !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits) {
                continue;
            }
            // The player's current position proves the landing. A nearest-free
            // search would always move the ambush off the occupied tile.
            if let quest_scripts::On::Step(step) = &script.on
                && let Some(key) = &step.spawn
                && (!self.prepare_quest_spawn(&mut runtime)
                    || spawn_on_entry(&mut runtime, &turn, key).is_none())
            {
                continue;
            }
            self.start_script((&mut runtime, &mut states), map, script, turn.clone());
        }
        runtime.read_actor_position(actor).unwrap_or(entered)
    }

    /// An item used on an object that has no callback row for it. The first script that knows the
    /// item and the object answers.
    pub(in crate::gameplay_transport) async fn use_tool_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        key: u64,
    ) -> Option<UseOutcome> {
        if quest_scripts::of_tools().is_empty() {
            return None;
        }
        let map = self.bundle_map()?;
        let at = match map.facts.movement_item(key) {
            Some((at, _)) => at,
            None => crate::map::view::placement_of(key)?.0,
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let shown = tile_entries(map, local(at))?
            .entries
            .into_iter()
            .find(|(entry, _)| *entry == key)?
            .1
            .appearance_id;
        if !quest_scripts::of_tools()
            .iter()
            .any(|(tool, _)| tool.answers(at, shown))
        {
            return None;
        }
        let inventory = self.use_inventory(command.item_fence?).await.ok()?;
        let index = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_index());
        let script = held(&inventory)
            .filter(|item| {
                let definition = index.and_then(|index| {
                    index.definition_ref(
                        &item.definition.family,
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                });
                crate::gameplay_transport::mount_taming::quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    definition,
                )
            })
            .find_map(|item| {
                quest_scripts::of_tools()
                    .iter()
                    .find(|(tool, _)| tool.takes(&item.definition.production_key, at, shown))
            })
            .map(|(_, script)| *script)?;
        let session = command.game_session_id;
        let command = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let mut turn = Turn::of_player(actor, command, at);
        turn.carried = script.asks_carried().then(|| carried_keys(&inventory));
        let waits = self.boss_waits(&turn, &[script]).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let near = place_of(&runtime, actor).is_some_and(|player| {
            player.floor == at.floor && player.x.abs_diff(at.x) <= 1 && player.y.abs_diff(at.y) <= 1
        });
        if !near
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits)
        {
            return Some(UseOutcome::rejected());
        }
        self.start_script((&mut runtime, &mut states), map, script, turn);
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
    }

    pub(super) fn start_script(
        &self,
        guards: Guards<'_, '_>,
        map: &BundleMap,
        script: &'static Script,
        turn: Turn,
    ) {
        let start_us = self.owner_now().get();
        self.play(
            guards,
            map,
            Running {
                script,
                turn,
                step: 0,
                start_us,
                due_us: start_us,
            },
        );
    }

    /// Runs every step that is due, and keeps the script when a later one waits.
    fn play(&self, (runtime, states): Guards<'_, '_>, map: &BundleMap, mut running: Running) {
        let now = self.owner_now().get();
        while let Some(step) = running.script.then.get(running.step) {
            let due_us = running
                .start_us
                .saturating_add(u64::from(step.after_ms) * 1_000);
            if due_us > now {
                running.due_us = due_us;
                if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
                    scripts.running.push(running);
                }
                states.owner_wake.notify_one();
                return;
            }
            let holds = self
                .first_failing(
                    map,
                    (&*runtime, &*states),
                    &running.turn,
                    &step.only_if,
                    &BossWaits::new(),
                )
                .is_ok();
            if holds {
                for (number, action) in step.actions.iter().enumerate() {
                    self.act(
                        (&mut *runtime, &mut *states),
                        map,
                        &running.turn,
                        action,
                        (running.step, number),
                        due_us,
                    );
                }
            } else if step.otherwise == Otherwise::Cancel {
                return;
            }
            running.step += 1;
        }
    }

    /// The players of one payment, each with what the player wore at the death, or wears now.
    fn paid(
        &self,
        (runtime, states): (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        killers: Option<Killers>,
        area: Option<&Area>,
    ) -> Vec<Paid> {
        let Some(who) = killers else {
            return reached(runtime, states, turn, area)
                .into_iter()
                .map(|(actor, session)| (actor, session, self.worn_now(session)))
                .collect();
        };
        // A killer who died in the same fight counts as well.
        turn.killers
            .iter()
            .filter(|killer| match who {
                Killers::All => killer.hurt,
                Killers::Top => killer.top,
                Killers::TopParty => killer.top || killer.party,
            })
            .map(|killer| (killer.actor, killer.session, killer.worn.clone()))
            .collect()
    }

    fn act(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        turn: &Turn,
        action: &'static Action,
        place: (usize, usize),
        due_us: u64,
    ) {
        let now = self.owner_now().get();
        match action {
            Action::Effect {
                effect,
                positions,
                on_player,
            } => {
                let player = on_player.then(|| place_of(runtime, turn.actor)).flatten();
                let written: &[Position] = if *on_player && positions.is_empty() {
                    &[]
                } else {
                    tiles(positions, turn)
                };
                for at in written.iter().chain(&player) {
                    map.facts.emit_movement_effect(tile(*at), *effect);
                }
            }
            Action::Message { text, area } => {
                for (_, session) in reached(runtime, states, turn, area.as_ref()) {
                    self.states.chat.push_quest_feedback(session, text);
                }
            }
            Action::Say { text, position } => {
                map.facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: turn.actor,
                        position: tile(position.unwrap_or(turn.at)),
                        talk_type: 36,
                        text: text.clone(),
                        captured_name: None,
                    });
            }
            Action::Transform {
                positions,
                from,
                to,
            } => {
                for at in tiles(positions, turn) {
                    transform(map, *at, *from, *to);
                }
            }
            Action::Place {
                positions,
                appearance,
                for_ms,
            } => {
                for at in tiles(positions, turn) {
                    if let Some(for_ms) = for_ms {
                        let until = now.saturating_add(u64::from(*for_ms) * 1_000);
                        map.facts
                            .create_timed_movement_item(tile(*at), *appearance, until);
                    } else {
                        map.facts.place_movement_item(tile(*at), *appearance);
                    }
                }
            }
            Action::Remove {
                positions,
                appearance,
            } => {
                for at in tiles(positions, turn) {
                    remove(map, *at, *appearance);
                }
            }
            Action::Spawn {
                creature,
                positions,
            } => {
                for at in tiles(positions, turn) {
                    self.spawn_quest_creatures(runtime, local(*at), &[creature]);
                }
            }
            Action::RemoveCreatures {
                creatures,
                area,
                limit,
                percent,
                effect,
            } => {
                let limit = limit.map_or(usize::MAX, usize::from);
                let content = runtime.content_pin().server_artifact_digest();
                let Ok(stamp) = runtime.issue_owner_work() else {
                    return;
                };
                for (actor, at, key) in creatures_inside(runtime, creatures, area)
                    .into_iter()
                    .filter(|(actor, _, _)| {
                        percent.is_none_or(|percent| chosen(runtime, turn, *actor, percent))
                    })
                    .take(limit)
                    .collect::<Vec<_>>()
                {
                    let removed = runtime
                        .remove_current_native_encounter_subject(stamp, actor, &key, content)
                        .is_ok();
                    if removed && let Some(effect) = effect {
                        map.facts.emit_movement_effect(tile(at), *effect);
                    }
                }
            }
            Action::Harm { harm, area } => {
                let (step, number) = place;
                let mut occurrence = turn.id.get().to_be_bytes().to_vec();
                occurrence.extend_from_slice(&step.to_be_bytes());
                occurrence.extend_from_slice(&number.to_be_bytes());
                for player in reached(runtime, states, turn, area.as_ref()) {
                    let at = place_of(runtime, player.0);
                    let struck = vitals::hurt(states, runtime, player, harm, &occurrence, now);
                    if let (true, Some(effect), Some(at)) = (struck, harm.effect, at) {
                        map.facts.emit_movement_effect(tile(at), effect);
                    }
                }
            }
            Action::HarmPercent {
                element,
                percent,
                effect,
                area,
            } => {
                for player in reached(runtime, states, turn, area.as_ref()) {
                    let Some(maximum) = states
                        .get(runtime, player.0, player.1)
                        .map(|state| state.character_facts().max_health)
                    else {
                        continue;
                    };
                    let at = place_of(runtime, player.0);
                    let damage = part_of(maximum, *percent);
                    let struck = vitals::take_life(states, runtime, player, *element, damage, now);
                    if let (true, Some(effect), Some(at)) = (struck, *effect, at) {
                        map.facts.emit_movement_effect(tile(at), effect);
                    }
                }
            }
            Action::Lock {
                lock,
                scope,
                for_ms,
            } => {
                // From the time of the step, so that a later step of this script which waits as
                // long finds the lock open.
                if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
                    scripts.lock(lock_key(lock, *scope, turn), *for_ms, due_us);
                }
            }
            Action::Credit {
                callback,
                dice,
                area,
                behind,
                killers,
                wearing,
            } => {
                let draws: Option<Vec<u16>> = (1..)
                    .zip(dice)
                    .map(|(die, of)| roll(runtime, turn, (die, *of)))
                    .collect();
                let Some(callback) = draws.map(|draws| quest_scripts::chosen_row(callback, &draws))
                else {
                    super::super::operator_event("event=quest_script_credit_lost reason=draw");
                    return;
                };
                let left = turn
                    .from
                    .filter(|_| *behind)
                    .map(|at| Area { from: at, to: at });
                let players = self.paid(
                    (&*runtime, &*states),
                    turn,
                    *killers,
                    left.as_ref().or(area.as_ref()),
                );
                let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() else {
                    return;
                };
                for (actor, session, worn) in players {
                    let wears = worn
                        .as_ref()
                        .map(|worn| worn.iter().any(|item| wearing.contains(item)));
                    if !wearing.is_empty() && wears == Some(false) {
                        continue;
                    }
                    let kept = scripts.owe(Owed {
                        debt: Debt::Credit {
                            callback: callback.clone(),
                            // Only what was not known is asked again at the payment.
                            wearing: if wears.is_some() {
                                &[]
                            } else {
                                wearing.as_slice()
                            },
                        },
                        actor,
                        session,
                        command: turn.command_for(session),
                        tries: CREDIT_TRIES,
                        due_us: now,
                    });
                    if !kept {
                        super::super::operator_event("event=quest_script_credit_lost reason=full");
                    }
                }
                states.owner_wake.notify_one();
            }
            Action::Cooldown {
                boss,
                creature,
                for_s,
                area,
                killers,
            } => {
                // The ledger of the bosses that died: the player's own turn writes it, and a
                // player who leaves does not leave before that.
                for (_, session, _) in
                    self.paid((&*runtime, &*states), turn, *killers, area.as_ref())
                {
                    states.encounter_phases.keep_kill_charge(KillCharge {
                        session,
                        boss: interned(boss),
                        creature: interned(creature),
                        cooldown_s: *for_s,
                        replaces: true,
                        death: turn.id.get(),
                    });
                }
                states.owner_wake.notify_one();
            }
            Action::ExchangeWorn {
                from,
                to,
                area,
                killers,
            } => {
                for (actor, session, worn) in
                    self.paid((&*runtime, &*states), turn, *killers, area.as_ref())
                {
                    if worn.is_some_and(|worn| !worn.contains(from)) {
                        continue;
                    }
                    self.owe_items(turn, (actor, session), Debt::Exchange(from, to), place);
                }
                states.owner_wake.notify_one();
            }
            Action::DropWorn { items } => {
                for player in reached(runtime, states, turn, None) {
                    self.owe_items(turn, player, Debt::Drop(items), place);
                }
                states.owner_wake.notify_one();
            }
            Action::Move { to, area, effect } => {
                for player in reached(runtime, states, turn, area.as_ref()) {
                    let target = place_of(runtime, player.0).and_then(|at| to.resolve(at));
                    let Some(target) = target else { continue };
                    if self.move_player((&mut *runtime, &mut *states), map, player, target)
                        && let Some(effect) = effect
                    {
                        map.facts.emit_movement_effect(tile(target), *effect);
                    }
                }
            }
            Action::SendBack { effect } => {
                if let Some(from) = turn.from
                    && send_back(runtime, turn, from)
                    && let Some(effect) = effect
                {
                    map.facts.emit_movement_effect(tile(from), *effect);
                }
            }
            Action::Become {
                creatures,
                area,
                to,
                health,
                effect,
            } => {
                for (actor, at, _) in creatures_inside(runtime, creatures, area) {
                    match self.change_creature(runtime, (actor, to), *health, now) {
                        Ok(()) => {
                            if let Some(effect) = effect {
                                map.facts.emit_movement_effect(tile(at), *effect);
                            }
                        }
                        Err(error) => super::super::operator_event(&format!(
                            "event=quest_script_form_refused reason={error:?}"
                        )),
                    }
                }
            }
            Action::MoveCreatures {
                creatures,
                area,
                to,
                health_of,
                effect,
            } => {
                let health = health_of.as_ref().and_then(|other| {
                    let (model, _, _) = creatures_inside(runtime, &other.creatures, &other.area)
                        .into_iter()
                        .next()?;
                    runtime.live_creature_health(model)
                });
                for (actor, _, _) in creatures_inside(runtime, creatures, area) {
                    match move_creature(runtime, actor, *to, health, now) {
                        Ok(at) => {
                            if let Some(effect) = effect {
                                map.facts.emit_movement_effect(tile(at), *effect);
                            }
                        }
                        Err(error) => super::super::operator_event(&format!(
                            "event=quest_script_move_refused reason={error:?}"
                        )),
                    }
                }
            }
            Action::RemoveTarget { effect } => {
                let Some(target) = turn.target else { return };
                let at = place_of(runtime, target);
                let content = runtime.content_pin().server_artifact_digest();
                let key = runtime
                    .current_live_creature_identity(target)
                    .ok()
                    .and_then(|key| std::str::from_utf8(key).ok())
                    .map(str::to_owned);
                let (Some(key), Ok(stamp)) = (key, runtime.issue_owner_work()) else {
                    return;
                };
                let removed = runtime
                    .remove_current_native_encounter_subject(stamp, target, &key, content)
                    .is_ok();
                if let (true, Some(effect), Some(at)) = (removed, effect, at) {
                    map.facts.emit_movement_effect(tile(at), *effect);
                }
            }
            Action::HealCreatures {
                creatures,
                area,
                amount,
                effect,
            } => {
                for (actor, at, _) in creatures_inside(runtime, creatures, area) {
                    match heal_creature(runtime, actor, *amount, now) {
                        Ok(()) => {
                            if let Some(effect) = effect {
                                map.facts.emit_movement_effect(tile(at), *effect);
                            }
                        }
                        Err(error) => super::super::operator_event(&format!(
                            "event=quest_script_heal_refused reason={error:?}"
                        )),
                    }
                }
            }
            Action::FeignDeath {
                male,
                female,
                for_ms,
            } => {
                for player in reached(runtime, states, turn, None) {
                    let body = if self.states.chat.female_npc_speaker(player.1) {
                        *female
                    } else {
                        *male
                    };
                    self.feign_death((&mut *runtime, &mut *states), map, player, (body, *for_ms));
                }
            }
            Action::Disguise { look, for_ms } => {
                for player in reached(runtime, states, turn, None) {
                    self.disguise((&*runtime, &mut *states), player, Some((*look, *for_ms)));
                }
            }
            Action::Undisguise {} => {
                for player in reached(runtime, states, turn, None) {
                    self.disguise((&*runtime, &mut *states), player, None);
                }
            }
            Action::Swap {
                swap,
                for_ms,
                stacks,
                lines,
            } => {
                let Some(session) = turn.session else { return };
                let shown = lines
                    .iter()
                    .flat_map(|line| line.tiles(stacks))
                    .map(|(position, stack)| TimedSwapTile {
                        position: tile(position),
                        items: &stack.items,
                        blocked: stack.blocked,
                    })
                    .collect::<Vec<_>>();
                let until = now.saturating_add(u64::from(*for_ms) * 1_000);
                let owner = (turn.actor, session);
                if map
                    .facts
                    .open_timed_swap(map.overlay.base(), swap, owner, until, &shown)
                {
                    states.owner_wake.notify_one();
                } else {
                    super::super::operator_event(&format!("event=timed_swap_refused swap={swap}"));
                }
            }
        }
    }

    /// A write of worn items. The same action of the same trigger always gives the same command.
    fn owe_items(
        &self,
        turn: &Turn,
        (actor, session): (ExactActorRef, GameSessionId),
        debt: Debt,
        (step, action): (usize, usize),
    ) {
        let part = format!("items/{step}/{action}/{debt:?}");
        let kept = creature_event(actor, part.as_bytes(), turn.id.get()).is_some_and(|id| {
            self.states
                .quest_callbacks
                .scripts
                .lock()
                .is_ok_and(|mut scripts| {
                    scripts.owe(Owed {
                        debt,
                        actor,
                        session,
                        command: CommandRef::new(session, id),
                        tries: CREDIT_TRIES,
                        due_us: self.owner_now().get(),
                    })
                })
        });
        if !kept {
            super::super::operator_event("event=quest_script_items_lost reason=full");
        }
    }

    /// Called by the source owner cycle, bounded by the waiting scripts and credits.
    pub(super) async fn run_due_scripts(&self) {
        self.report_missing_rows();
        self.run_hurt_scripts().await;
        self.run_worn_scripts().await;
        self.run_creature_scripts().await;
        self.run_repeated_scripts().await;
        let now = self.owner_now().get();
        let (steps, credits) = {
            let Ok(scripts) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            let credits = scripts
                .owed
                .iter()
                .filter(|(_, owed)| owed.due_us <= now)
                .map(|(id, owed)| (*id, owed.clone()))
                .collect::<Vec<_>>();
            (scripts.has_due(now), credits)
        };
        if steps && let Some(map) = self.bundle_map() {
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            let due = self
                .states
                .quest_callbacks
                .scripts
                .lock()
                .map(|mut scripts| scripts.take_due(now))
                .unwrap_or_default();
            for running in due {
                self.play((&mut runtime, &mut states), map, running);
            }
        }
        for (id, owed) in credits {
            let player = (owed.actor, owed.session);
            let done = match &owed.debt {
                Debt::Credit { callback, wearing } => {
                    self.pay_script_credit(&owed, callback, wearing).await
                }
                Debt::Exchange(from, to) => {
                    self.exchange_worn(player, owed.command, (*from, *to)).await
                }
                Debt::Drop(items) => self.drop_worn(player, owed.command, *items).await,
            };
            let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            if !done && owed.tries == 0 {
                super::super::operator_event("event=quest_script_debt_lost reason=tries");
            }
            if done || owed.tries == 0 {
                scripts.owed.remove(&id);
            } else if let Some(owed) = scripts.owed.get_mut(&id) {
                owed.tries -= 1;
                owed.due_us = now.saturating_add(SECOND_US);
            }
        }
    }

    /// The player's own fenced transaction. A repeat for the same trigger writes nothing.
    async fn pay_script_credit(&self, owed: &Owed, key: &str, wearing: &[String]) -> bool {
        let Some(callback) = self
            .callback_content()
            .iter()
            .find(|callback| callback.key == key)
        else {
            super::super::operator_event("event=quest_script_credit_lost reason=row");
            return true;
        };
        if !self.meets_storage(callback, owed.session) {
            return true;
        }
        if !wearing.is_empty() {
            let Some(worn) = self.worn_equipment(owed.actor, owed.session).await else {
                return false;
            };
            let wears = worn
                .items
                .iter()
                .any(|item| wearing.contains(&item.definition.production_key));
            if !wears {
                return true;
            }
        }
        let fence = match self.current_quest_fence_durable(owed.session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return true,
            Err(_) => return false,
        };
        let Some(slot) = self.revision_sequencer.try_acquire(fence.character_id) else {
            return false;
        };
        let occurrence = SourceStepOccurrence::nearby_use(owed.command, key);
        if !self.credit_player(callback, fence, slot, occurrence).await {
            return false;
        }
        if let Some(message) = &callback.success_message {
            self.states.chat.push_quest_feedback(owed.session, message);
        }
        self.run_credited_scripts((owed.actor, owed.session), owed.command, key)
            .await;
        true
    }
}

#[cfg(test)]
#[path = "scripts_tests.rs"]
mod tests;
