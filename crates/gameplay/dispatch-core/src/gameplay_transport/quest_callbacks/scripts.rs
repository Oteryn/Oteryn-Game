//! Core part of `gameplay_transport::quest_callbacks::scripts`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::script_actors::Killer;
use super::script_debts::ScriptDebts;
use super::*;
use oteryn_gameplay_quests::quest::quest_scripts::LockScope;
use oteryn_gameplay_quests::quest::quest_scripts::Script;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Who started a script, and where.
#[derive(Clone, Debug)]
pub struct Turn {
    pub actor: ExactActorRef,
    /// Nobody when a creature or the clock started it.
    pub session: Option<GameSessionId>,
    pub id: CommandId,
    pub at: Position,
    /// The tile that a creature came from.
    pub from: Option<Position>,
    /// The players who hurt the creature that died, when the script asks for them.
    pub killers: Arc<[Killer]>,
    /// The creature that the item was used on, or that started the script.
    pub target: Option<ExactActorRef>,
    /// The items that the player had when the script started, when it asks for them.
    pub carried: Option<Arc<BTreeSet<String>>>,
    /// Whether the player had Premium when the script started, when it asks for that.
    pub premium: Option<bool>,
}

impl Turn {
    pub fn of_player(actor: ExactActorRef, command: CommandRef, at: Position) -> Self {
        Self {
            actor,
            session: Some(command.game_session_id()),
            id: command.command_id(),
            at,
            from: None,
            killers: Arc::default(),
            target: None,
            carried: None,
            premium: None,
        }
    }

    /// Started by this creature, which is at `at`.
    pub fn of_creature(actor: ExactActorRef, id: CommandId, at: Position) -> Self {
        Self {
            actor,
            session: None,
            id,
            at,
            from: None,
            killers: Arc::default(),
            target: Some(actor),
            carried: None,
            premium: None,
        }
    }

    pub fn command(&self) -> Option<CommandRef> {
        self.session
            .map(|session| CommandRef::new(session, self.id))
    }

    /// The command that a credit of this player is bound to: the one of the trigger, or the
    /// player's own when no player started the script.
    pub fn command_for(&self, session: GameSessionId) -> CommandRef {
        CommandRef::new(self.session.unwrap_or(session), self.id)
    }
}

const MAX_LOCKS: usize = 4_096;

const MAX_RUNNING: usize = 1_024;

const MAX_PASSED: usize = 4_096;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockOwner {
    Shared,
    Tile(Position),
    Player(GameSessionId),
}

pub type LockKey = (String, LockOwner);

pub fn lock_key(lock: &str, scope: LockScope, turn: &Turn) -> LockKey {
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
pub struct Running {
    pub script: &'static Script,
    pub turn: Turn,
    pub step: usize,
    pub start_us: u64,
    pub due_us: u64,
}

/// The conditions of this command hold, so its repeat is not asked again.
pub struct Passed {
    pub turn: Turn,
    pub command: CommandRef,
    pub callback: String,
    ran: bool,
    pub locks: Vec<(LockKey, u64)>,
}

#[derive(Default)]
pub struct Scripts {
    pub locks: BTreeMap<LockKey, u64>,
    /// How often a lock was used, with the end that it had then: a renewed lock starts anew.
    uses: BTreeMap<LockKey, (u64, u16)>,
    pub running: Vec<Running>,
    pub debts: ScriptDebts,
    pub passed: BTreeMap<GameSessionId, Passed>,
    /// When each repeated script runs next, in the order of the rows.
    repeats: Vec<u64>,
    /// The hits that each `on.hurt` script knows of each creature.
    pub hits: Vec<(usize, ExactActorRef, u64)>,
    /// The items that players wore when the `on.worn` scripts looked last.
    pub worn: BTreeSet<(GameSessionId, [u8; 16])>,
    /// When the scripts that repeat while an item is worn run next, with the number of the row.
    pub worn_due: BTreeMap<(GameSessionId, [u8; 16], usize), u64>,
    pub look_due_us: u64,
    /// The rows that nothing provides were written to the log.
    pub rows_checked: bool,
}

impl Scripts {
    pub fn is_locked(&self, key: &LockKey, now_us: u64) -> bool {
        self.locks.get(key).is_some_and(|until| *until > now_us)
    }

    pub fn lock(&mut self, key: LockKey, for_ms: u32, now_us: u64) -> u64 {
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

    /// Uses a lock that holds `limit` uses once. False without the lock, and for the last use,
    /// which opens it.
    pub fn use_lock(&mut self, key: &LockKey, limit: u16, now_us: u64) -> bool {
        let Some(until) = self.locks.get(key).copied().filter(|until| *until > now_us) else {
            return false;
        };
        let used = match self.uses.get(key) {
            Some((end, used)) if *end == until => used.saturating_add(1),
            _ => 1,
        };
        if used >= limit {
            self.locks.remove(key);
            self.uses.remove(key);
            return false;
        }
        if self.uses.len() >= MAX_LOCKS {
            let locks = &self.locks;
            self.uses
                .retain(|key, (end, _)| locks.get(key) == Some(end));
        }
        self.uses.insert(key.clone(), (until, used));
        true
    }

    /// Room for the later steps of one more script.
    pub fn accepts(&self, script: &Script) -> bool {
        !script.is_delayed() || self.running.len() < MAX_RUNNING
    }

    pub fn knows(&self, callback: &str, turn: &Turn) -> bool {
        turn.command().is_some_and(|command| {
            self.passed
                .get(&command.game_session_id())
                .is_some_and(|passed| passed.command == command && passed.callback == callback)
        })
    }

    /// Takes the locks of the trigger, so that a second player who comes before the commit finds
    /// them.
    pub fn pass<'a>(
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
            // Whose row may still commit keeps its turn, or its script would never run.
            self.passed.retain(|_, passed| !passed.ran);
        }
        self.passed.insert(
            command.game_session_id(),
            Passed {
                turn: turn.clone(),
                command,
                callback: callback.to_owned(),
                ran: false,
                locks,
            },
        );
    }

    /// The row did not commit: its locks open again, unless somebody renewed them.
    pub fn fail(&mut self, callback: &str, turn: &Turn) {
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

    /// Whether the steps after this commit ran already.
    pub fn has_run(&self, callback: &str, turn: &Turn) -> bool {
        self.knows(callback, turn)
            && turn
                .session
                .and_then(|session| self.passed.get(&session))
                .is_some_and(|passed| passed.ran)
    }

    /// Whether the steps after this commit still have to run.
    pub fn first_run(&mut self, callback: &str, turn: &Turn) -> bool {
        if !self.knows(callback, turn) {
            return true;
        }
        turn.session
            .and_then(|session| self.passed.get_mut(&session))
            .is_none_or(|passed| !std::mem::replace(&mut passed.ran, true))
    }

    pub fn has_due(&self, now_us: u64) -> bool {
        self.running.iter().any(|running| running.due_us <= now_us)
    }

    pub fn take_due(&mut self, now_us: u64) -> Vec<Running> {
        let (due, waiting) = std::mem::take(&mut self.running)
            .into_iter()
            .partition(|running| running.due_us <= now_us);
        self.running = waiting;
        due
    }

    pub fn next_due_us(&self) -> Option<u64> {
        let running = self.running.iter().map(|running| running.due_us);
        running
            .chain(self.debts.next_due_us())
            .chain(self.repeats.iter().copied())
            .chain((self.look_due_us != 0).then_some(self.look_due_us))
            .min()
    }

    /// The numbers of the repeated scripts that are due. The first call only starts the clock.
    pub fn take_repeats(&mut self, intervals_ms: &[u32], now_us: u64) -> Vec<usize> {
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
