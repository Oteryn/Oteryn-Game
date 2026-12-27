//! Why a due swing was not made: one line for each attacker, at most once a second.

use super::ActorAttack;
use crate::foundation::{CommandRef, ExactActorRef};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Debug)]
pub(super) enum Reason {
    NoTarget,
    AttackerUnavailable,
    HiddenTarget,
    DeadAttacker,
    Pacified,
    StairhopCooldown,
    SpellPending,
    WeaponUnavailable,
    SkillUnavailable,
    PositionUnavailable,
    ProjectileLevel,
    Cooldown,
    Cleared(oteryn_gameplay_combat_rules::attack::target::TargetCleared),
    Waiting(oteryn_gameplay_combat_rules::attack::target::SwingWait),
    Ranged(super::super::ranged::ShotRefusal),
    /// The step of the pass that left the swing without a hit, a miss or a refusal.
    Left(&'static str),
}

const REPORT_EVERY_MICROS: u64 = 1_000_000;

/// The attackers whose due swings end without a hit or a miss. The key `None` is a pass that
/// ended before it reached any attacker.
#[derive(Debug, Default)]
pub(in super::super) struct SwingSkips(Mutex<Vec<(Option<ExactActorRef>, Unfought)>>);

#[derive(Debug, Clone, Copy)]
struct Unfought {
    since: u64,
    reported: Option<u64>,
}

impl SwingSkips {
    fn with<T>(&self, step: impl FnOnce(&mut Vec<(Option<ExactActorRef>, Unfought)>) -> T) -> T {
        step(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether this skip is reported: it lasts for `patience`, and the last line of the same
    /// attacker is a second old.
    fn left(&self, key: Option<ExactActorRef>, now: u64, patience: u64) -> bool {
        self.with(|entries| {
            let index = match entries.iter().position(|(held, _)| *held == key) {
                Some(index) => index,
                None => {
                    let unfought = Unfought {
                        since: now,
                        reported: None,
                    };
                    entries.push((key, unfought));
                    entries.len() - 1
                }
            };
            let unfought = &mut entries[index].1;
            if now.saturating_sub(unfought.since) < patience
                || unfought
                    .reported
                    .is_some_and(|at| now.saturating_sub(at) < REPORT_EVERY_MICROS)
            {
                return false;
            }
            unfought.reported = Some(now);
            true
        })
    }

    fn settled(&self, key: Option<ExactActorRef>) {
        self.with(|entries| entries.retain(|(held, _)| *held != key));
    }

    pub(super) fn keep(&self, attackers: &[(ExactActorRef, crate::foundation::GameSessionId)]) {
        let present: std::collections::BTreeSet<_> = attackers
            .iter()
            .map(|(actor, _)| actor.placement_identity())
            .collect();
        self.with(|entries| {
            entries.retain(|(held, _)| {
                held.is_none_or(|held| present.contains(&held.placement_identity()))
            });
        });
    }
}

#[derive(Debug, Clone, Copy)]
struct Held {
    attacker: ExactActorRef,
    target: ExactActorRef,
    command: CommandRef,
}

impl Held {
    /// The held target of `entry` when its next swing is due.
    fn due(entry: &ActorAttack, now: SemanticTimeMicros, interval: u64) -> Option<Self> {
        let (target, command) = entry.state.held_target_lineage()?;
        entry
            .state
            .next_due(interval)
            .is_none_or(|due| now >= due)
            .then_some(Self {
                attacker: entry.actor,
                target,
                command,
            })
    }
}

/// One due swing on its way through the pass. Every exit that does not settle it names the last
/// step it reached, once the attacker has gone without a swing for a whole attack interval.
pub(super) struct DueSwing {
    skips: Arc<SwingSkips>,
    held: Option<Held>,
    whole_pass: bool,
    now: u64,
    interval: u64,
    step: &'static str,
}

impl DueSwing {
    pub(super) fn of(
        skips: &Arc<SwingSkips>,
        entry: &ActorAttack,
        now: SemanticTimeMicros,
        interval: u64,
    ) -> Self {
        if entry.state.target().is_none() {
            skips.settled(Some(entry.actor));
        }
        Self {
            skips: Arc::clone(skips),
            held: Held::due(entry, now, interval),
            whole_pass: false,
            now: now.get(),
            interval,
            step: "start",
        }
    }

    /// The pass itself. The line names the first attacker that waits for it.
    pub(super) fn of_pass<'a>(
        skips: &Arc<SwingSkips>,
        entries: impl IntoIterator<Item = &'a ActorAttack>,
        now: SemanticTimeMicros,
        interval: u64,
    ) -> Self {
        Self {
            skips: Arc::clone(skips),
            held: entries
                .into_iter()
                .find_map(|entry| Held::due(entry, now, interval)),
            whole_pass: true,
            now: now.get(),
            interval,
            step: "start",
        }
    }

    fn key(&self, held: Held) -> Option<ExactActorRef> {
        (!self.whole_pass).then_some(held.attacker)
    }

    /// Names the step that the swing goes through now.
    pub(super) fn at(&mut self, step: &'static str) {
        self.step = step;
    }

    /// The swing hit, missed or was blocked, or its target is gone.
    pub(super) fn settled(&mut self) {
        if let Some(held) = self.held.take() {
            self.skips.settled(self.key(held));
        }
    }

    /// The selection has no swing now: the timer still runs.
    pub(super) fn waits(&mut self) {
        self.held = None;
    }

    /// Reports a typed refusal at once.
    pub(super) fn refused(&mut self, reason: Reason) {
        if let Some(held) = self.held.take()
            && self.skips.left(self.key(held), self.now, 0)
        {
            report(held.attacker, held.target, held.command, reason);
        }
    }
}

impl Drop for DueSwing {
    fn drop(&mut self) {
        if let Some(held) = self.held.take()
            && self.skips.left(self.key(held), self.now, self.interval)
        {
            report(
                held.attacker,
                held.target,
                held.command,
                Reason::Left(self.step),
            );
        }
    }
}

pub(super) fn report(
    attacker: ExactActorRef,
    target: ExactActorRef,
    command: CommandRef,
    reason: Reason,
) {
    use crate::gameplay_transport::{format_connection_trace, operator_event};
    let reason = match reason {
        Reason::Cleared(detail) => format!("Cleared.{detail:?}"),
        Reason::Waiting(detail) => format!("Waiting.{detail:?}"),
        Reason::Ranged(detail) => format!("Ranged.{detail:?}"),
        Reason::Left(step) => format!("Left.{step}"),
        reason => format!("{reason:?}"),
    };
    operator_event(&format!(
        "event=auto_attack_swing_skipped command_id={} attacker={} target={} reason={reason}",
        command.command_id().get(),
        format_connection_trace(attacker.placement_identity()),
        format_connection_trace(target.placement_identity()),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, CommandId, GameSessionId, WorldId};
    use crate::gameplay_transport::format_connection_trace;

    fn held() -> Result<Held, &'static str> {
        let uuid = |tag| {
            let mut id = [tag; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            id
        };
        let world = WorldId::decode(&uuid(0x20)).map_err(|_| "world")?;
        let channel = ChannelId::decode(&uuid(0x21)).map_err(|_| "channel")?;
        let attacker = ExactActorRef::transport_fixture(world, channel);
        let mut target = attacker;
        target.0.actor_local_generation.0 += 1;
        let session = GameSessionId::decode(&uuid(0x22)).map_err(|_| "session")?;
        Ok(Held {
            attacker,
            target,
            command: CommandRef::new(session, CommandId::new(37).map_err(|_| "command")?),
        })
    }

    #[test]
    fn swing_skip_reports_the_held_command_and_exact_actor_identities() -> Result<(), &'static str>
    {
        let Held {
            attacker,
            target,
            command,
        } = held()?;
        let lines = oteryn_error_codes::capture(|| {
            report(attacker, target, command, Reason::SpellPending);
        });
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert!(line.contains("event=auto_attack_swing_skipped"));
        assert!(line.contains("command_id=37"));
        assert!(line.contains("reason=SpellPending"));
        assert!(line.contains(&format!(
            "attacker={}",
            format_connection_trace(attacker.placement_identity())
        )));
        assert!(line.contains(&format!(
            "target={}",
            format_connection_trace(target.placement_identity())
        )));
        Ok(())
    }
    /// A pass that leaves a due swing silently is named once the attacker has stood idle for an
    /// attack interval, then once a second, and a swing that is made ends the count.
    #[test]
    fn a_due_swing_left_for_an_interval_names_its_step_once_a_second() -> Result<(), &'static str> {
        const INTERVAL: u64 = 2_000_000;
        let held = held()?;
        let skips = Arc::new(SwingSkips::default());
        let pass = |now: u64, whole_pass: bool, step: &'static str| DueSwing {
            skips: Arc::clone(&skips),
            held: Some(held),
            whole_pass,
            now,
            interval: INTERVAL,
            step,
        };
        let leave = |from: u64, until: u64, whole_pass: bool| {
            oteryn_error_codes::capture(|| {
                for now in (from..until).step_by(50_000) {
                    drop(pass(now, whole_pass, "shot_players"));
                }
            })
        };
        assert!(
            leave(0, INTERVAL, false).is_empty(),
            "a short wait is normal"
        );
        let lines = leave(INTERVAL, INTERVAL + 3_000_000, false);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].contains("reason=Left.shot_players"));
        assert!(lines[0].contains("command_id=37"));

        // The pass has its own count: it starts here and does not share the attacker's.
        assert!(leave(6_000_000, 6_000_000 + INTERVAL, true).is_empty());
        assert_eq!(leave(8_000_000, 8_500_000, true).len(), 1);

        // A swing that was made starts a new count; a typed refusal is named at once, and
        // both share the one line a second.
        pass(9_000_000, false, "hit").settled();
        assert!(leave(9_050_000, 9_050_000 + INTERVAL, false).is_empty());
        let lines = oteryn_error_codes::capture(|| {
            pass(12_000_000, false, "select").refused(Reason::SpellPending);
            drop(pass(12_050_000, false, "select"));
            pass(12_100_000, false, "select").refused(Reason::SpellPending);
            pass(12_150_000, false, "select").waits();
        });
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("reason=SpellPending"));

        // An attacker that left the Channel leaves no count behind.
        skips.keep(&[]);
        assert!(leave(13_000_000, 13_000_000 + INTERVAL, false).is_empty());
        Ok(())
    }
}
