//! Core part of `gameplay_transport::resting_area`, moved unchanged from `oteryn-gameplay-dispatch-combat`.

use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::BTreeMap;
use std::sync::Mutex;

pub fn soul_interval(vocation: crate::spell::Vocation, premium: bool) -> u16 {
    use crate::domain::premium::PremiumStatus;
    use crate::spell::Vocation;
    let promoted = matches!(
        vocation,
        Vocation::EliteKnight
            | Vocation::RoyalPaladin
            | Vocation::MasterSorcerer
            | Vocation::ElderDruid
            | Vocation::ExaltedMonk
    );
    let gate = if premium {
        PremiumStatus::Current
    } else {
        PremiumStatus::NotCurrent
    }
    .gate();
    oteryn_gameplay_characters::soul::soul_schedule(promoted, gate).interval_seconds as u16
}

/// Winter Update 2026 (thread 565): resting-area bonuses no longer depend on the daily
/// reward streak. Inside an area every Character gets the full tier its account allows:
/// Free HP and mana regeneration, Premium doubled HP and mana plus stamina and soul (the
/// spell owner caps a Free account at tier 3).
pub const RESTING_TIER: u32 = 7;

/// The most seconds that one pass credits. A pass comes every second, and later when the server
/// is busy; a longer gap is not a busy server.
const MAX_CREDITED_SECONDS: u64 = 60;

#[derive(Debug, Clone, Copy)]
pub struct Projection {
    pub actor: ExactActorRef,
    pub streak: u32,
    stamina_seconds: u16,
    soul_seconds: u16,
    last_second: Option<u64>,
    /// The last pass found the actor inside.
    was_inside: bool,
}

#[derive(Default)]
pub struct RestingAreaSessions(pub Mutex<BTreeMap<GameSessionId, Projection>>);

impl RestingAreaSessions {
    /// A retained actor reloads only the durable streak. Its partial cadence
    /// belongs to the existing owner and is not restarted by a House resume.
    pub fn refresh(&self, session: GameSessionId, actor: ExactActorRef, streak: u32) {
        if let Ok(mut sessions) = self.0.lock() {
            match sessions.get_mut(&session) {
                Some(held) if held.actor == actor => held.streak = streak,
                _ => {
                    sessions.insert(
                        session,
                        Projection {
                            actor,
                            streak,
                            stamina_seconds: 0,
                            soul_seconds: 0,
                            last_second: None,
                            was_inside: false,
                        },
                    );
                }
            }
        }
    }

    /// Called only after the same native actor's actual committed handoff.
    /// Missing data grants no cadence; a conflicting actor fails closed.
    #[allow(clippy::result_unit_err)]
    pub fn transfer_session(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
        actor: ExactActorRef,
    ) -> Result<(), ()> {
        if source == destination {
            return Err(());
        }
        let mut sessions = self.0.lock().map_err(|_| ())?;
        if sessions
            .get(&source)
            .is_some_and(|held| held.actor != actor)
            || sessions
                .get(&destination)
                .is_some_and(|held| held.actor != actor)
            || (sessions.contains_key(&source) && sessions.contains_key(&destination))
        {
            return Err(());
        }
        if let Some(held) = sessions.remove(&source) {
            sessions.insert(destination, held);
        }
        Ok(())
    }

    /// Move the admitted projection once under the activity transition guard.
    #[allow(clippy::result_unit_err)]
    pub fn transfer_activity(
        &self,
        destination: &Self,
        old: GameSessionId,
        new: GameSessionId,
        old_actor: ExactActorRef,
        new_actor: ExactActorRef,
    ) -> Result<(), ()> {
        if std::ptr::eq(self, destination) || old == new {
            return Err(());
        }
        let mut from = self.0.lock().map_err(|_| ())?;
        let mut to = destination.0.lock().map_err(|_| ())?;
        if from.get(&old).is_some_and(|held| held.actor != old_actor) {
            return Err(());
        }
        if let Some(held) = to.get(&new) {
            return if held.actor == new_actor && !from.contains_key(&old) {
                Ok(())
            } else {
                Err(())
            };
        }
        if let Some(mut projection) = from.remove(&old) {
            projection.actor = new_actor;
            to.insert(new, projection);
        }
        Ok(())
    }

    pub fn install(&self, session: GameSessionId, actor: ExactActorRef, streak: u32) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.insert(
                session,
                Projection {
                    actor,
                    streak,
                    stamina_seconds: 0,
                    soul_seconds: 0,
                    last_second: None,
                    was_inside: false,
                },
            );
        }
    }
    pub fn streak(&self, session: GameSessionId, actor: ExactActorRef) -> Option<u32> {
        self.0
            .lock()
            .ok()?
            .get(&session)
            .filter(|p| p.actor == actor)
            .map(|p| p.streak)
    }
    /// The regeneration tier credited this second; a session without its admitted
    /// projection gets none.
    pub fn tier(&self, session: GameSessionId, actor: ExactActorRef, inside: bool) -> u32 {
        if inside && self.streak(session, actor).is_some() {
            RESTING_TIER
        } else {
            0
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn cadence(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        inside: bool,
        premium: bool,
        stamina: u16,
        soul_interval: u16,
    ) -> (bool, bool) {
        self.cadence_at(
            session,
            actor,
            RestingTick {
                now: None,
                inside,
                premium,
                stamina,
                soul_interval,
            },
        )
    }

    pub fn cadence_at(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        tick: RestingTick,
    ) -> (bool, bool) {
        let RestingTick {
            now,
            inside,
            premium,
            stamina,
            soul_interval,
        } = tick;
        let Ok(mut sessions) = self.0.lock() else {
            return (false, false);
        };
        let Some(p) = sessions.get_mut(&session).filter(|p| p.actor == actor) else {
            return (false, false);
        };
        if !inside {
            p.stamina_seconds = 0;
            p.soul_seconds = 0;
        }
        // The retained actor owns each elapsed second across transport replacement. A pass that
        // came late credits all of its seconds, or a busy server would cost the player stamina.
        let mut elapsed = 1_u16;
        if let Some(second) = now.map(|now| now.get() / 1_000_000) {
            if let Some(last) = p.last_second {
                if last >= second {
                    return (false, false);
                }
                if p.was_inside {
                    elapsed = u16::try_from((second - last).min(MAX_CREDITED_SECONDS)).unwrap_or(1);
                }
            }
            p.last_second = Some(second);
        }
        p.was_inside = inside;
        if !inside {
            return (false, false);
        }
        // Winter Update 2026: stamina and soul regenerate for every Premium character
        // inside, whatever its streak. Premium is read per second so an expiry
        // immediately closes these cadences.
        let stamina_due = if premium && stamina < 2520 {
            p.stamina_seconds = p.stamina_seconds.saturating_add(elapsed);
            // Match characters::stamina: the top three hours start at minute 2340.
            let interval = if stamina >= 2340 { 360 } else { 180 };
            if p.stamina_seconds >= interval {
                p.stamina_seconds -= interval;
                true
            } else {
                false
            }
        } else {
            false
        };
        let soul_due = if premium {
            p.soul_seconds = p.soul_seconds.saturating_add(elapsed);
            // What is left of several due points follows with the next passes.
            if p.soul_seconds >= soul_interval {
                p.soul_seconds -= soul_interval;
                true
            } else {
                false
            }
        } else {
            false
        };
        (stamina_due, soul_due)
    }
}

pub struct RestingTick {
    pub now: Option<SemanticTimeMicros>,
    pub inside: bool,
    pub premium: bool,
    pub stamina: u16,
    pub soul_interval: u16,
}

/// Crystal data/libs/systems/daily_reward.lua `RegenStamina` and `RegenSoul`.
pub fn resting_notices(stamina: bool, soul: bool) -> impl Iterator<Item = ServerMessage> {
    [
        (stamina, "One minute of stamina has been refilled."),
        (soul, "One soul point has been restored."),
    ]
    .into_iter()
    .filter(|(gained, _)| *gained)
    .map(|(_, text)| ServerMessage::StatusText(text.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resting_gain_tells_the_player_what_it_restored() {
        let status = |text: &str| ServerMessage::StatusText(text.into());
        assert_eq!(resting_notices(false, false).count(), 0);
        assert!(resting_notices(true, true).eq([
            status("One minute of stamina has been refilled."),
            status("One soul point has been restored."),
        ]));
        assert!(resting_notices(false, true).eq([status("One soul point has been restored.")]));
    }
}
