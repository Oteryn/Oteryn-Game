//! RESTING-AREA-0: session-local resting projection and owner cadence. Since Winter Update
//! 2026 the projected daily streak no longer selects the bonus tier.

use super::actor_spell::ChannelSpellStates;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::{collections::BTreeMap, sync::Mutex};

pub(super) fn soul_interval(vocation: crate::spell::Vocation, premium: bool) -> u16 {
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
pub(super) const RESTING_TIER: u32 = 7;

/// The most seconds that one pass credits. A pass comes every second, and later when the server
/// is busy; a longer gap is not a busy server.
const MAX_CREDITED_SECONDS: u64 = 60;

#[derive(Debug, Clone, Copy)]
struct Projection {
    actor: ExactActorRef,
    streak: u32,
    stamina_seconds: u16,
    soul_seconds: u16,
    last_second: Option<u64>,
    /// The last pass found the actor inside.
    was_inside: bool,
}

#[derive(Default)]
pub(super) struct RestingAreaSessions(Mutex<BTreeMap<GameSessionId, Projection>>);

impl RestingAreaSessions {
    /// A retained actor reloads only the durable streak. Its partial cadence
    /// belongs to the existing owner and is not restarted by a House resume.
    pub(super) fn refresh(&self, session: GameSessionId, actor: ExactActorRef, streak: u32) {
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
    pub(super) fn transfer_session(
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
    pub(super) fn transfer_activity(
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

    pub(super) fn install(&self, session: GameSessionId, actor: ExactActorRef, streak: u32) {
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
    pub(super) fn streak(&self, session: GameSessionId, actor: ExactActorRef) -> Option<u32> {
        self.0
            .lock()
            .ok()?
            .get(&session)
            .filter(|p| p.actor == actor)
            .map(|p| p.streak)
    }
    /// The regeneration tier credited this second; a session without its admitted
    /// projection gets none.
    pub(super) fn tier(&self, session: GameSessionId, actor: ExactActorRef, inside: bool) -> u32 {
        if inside && self.streak(session, actor).is_some() {
            RESTING_TIER
        } else {
            0
        }
    }
    #[cfg(test)]
    pub(super) fn cadence(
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

    pub(super) fn cadence_at(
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

pub(super) struct RestingTick {
    pub(super) now: Option<SemanticTimeMicros>,
    pub(super) inside: bool,
    pub(super) premium: bool,
    pub(super) stamina: u16,
    pub(super) soul_interval: u16,
}

pub(super) fn current_vitals_owner(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    generation: u64,
) -> bool {
    runtime.owner_fence().is_ok()
        && runtime.unfenced_player_lease(actor, session).is_ok()
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && states.spell_idle(runtime, actor, session)
        && states.current_cooldown_transport(actor, session, generation)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    fn id(n: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, n, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, n]
    }
    fn actor() -> ExactActorRef {
        ExactActorRef::transport_fixture(
            WorldId::decode(&id(1)).expect("world"),
            ChannelId::decode(&id(2)).expect("channel"),
        )
    }
    fn session() -> GameSessionId {
        GameSessionId::decode(&id(4)).expect("session")
    }

    #[test]
    fn daily_resting_soul_interval_uses_promotion_rather_than_premium_cap() {
        use crate::spell::Vocation;
        for vocation in [
            Vocation::None,
            Vocation::Knight,
            Vocation::Paladin,
            Vocation::Sorcerer,
            Vocation::Druid,
            Vocation::Monk,
        ] {
            assert_eq!(soul_interval(vocation, true), 120);
            assert_eq!(soul_interval(vocation, false), 120);
        }
        for vocation in [
            Vocation::EliteKnight,
            Vocation::RoyalPaladin,
            Vocation::MasterSorcerer,
            Vocation::ElderDruid,
            Vocation::ExaltedMonk,
        ] {
            assert_eq!(soul_interval(vocation, true), 15);
            assert_eq!(soul_interval(vocation, false), 120);
        }
    }

    #[test]
    fn daily_resting_thresholds_and_stamina_model_boundaries() {
        for streak in 0..=8 {
            for inside in [false, true] {
                for premium in [false, true] {
                    for (stamina, interval) in [
                        (2339, 180),
                        (2340, 360),
                        (2341, 360),
                        (2519, 360),
                        (2520, 360),
                    ] {
                        let owner = RestingAreaSessions::default();
                        owner.install(session(), actor(), streak);
                        let mut gains = (0, 0);
                        for second in 1..=interval {
                            let (stamina_due, soul_due) =
                                owner.cadence(session(), actor(), inside, premium, stamina, 120);
                            gains.0 += u32::from(stamina_due);
                            gains.1 += u32::from(soul_due);
                            if second < interval {
                                assert_eq!(
                                    gains.0, 0,
                                    "streak={streak}, stamina={stamina}, second={second}"
                                );
                            }
                        }
                        // Winter Update 2026: the streak no longer gates either cadence.
                        assert_eq!(gains.0, u32::from(inside && premium && stamina < 2520));
                        assert_eq!(gains.1, if inside && premium { interval / 120 } else { 0 });
                    }
                }
            }
        }
    }

    #[test]
    fn leaving_the_area_removes_due_stamina_and_soul_progress() {
        let owner = RestingAreaSessions::default();
        owner.install(session(), actor(), 7);
        for _ in 0..179 {
            owner.cadence(session(), actor(), true, true, 1000, 120);
        }
        assert_eq!(
            owner.cadence(session(), actor(), false, true, 1000, 120),
            (false, false)
        );
        for _ in 0..179 {
            owner.cadence(session(), actor(), true, true, 1000, 120);
        }
        assert!(owner.cadence(session(), actor(), true, true, 1000, 120).0);
    }

    #[test]
    fn a_late_pass_credits_the_seconds_since_the_last_one() {
        let owner = RestingAreaSessions::default();
        owner.install(session(), actor(), 7);
        let pass = |second: u64, inside| {
            owner.cadence_at(
                session(),
                actor(),
                RestingTick {
                    now: Some(SemanticTimeMicros::from_micros(second * 1_000_000)),
                    inside,
                    premium: true,
                    stamina: 2_400,
                    soul_interval: 15,
                },
            )
        };
        // 360 seconds inside with a pass every fourth second: one minute and 24 points of soul.
        let mut gains = (0, 0);
        pass(0, true);
        for second in (4..=360).step_by(4) {
            let (stamina, soul) = pass(second, true);
            gains.0 += u32::from(stamina);
            gains.1 += u32::from(soul);
        }
        assert_eq!(gains, (1, 24));
        assert_eq!(pass(360, true), (false, false), "a second counts once");
        // The way back into the area is not time inside.
        assert_eq!(pass(361, false), (false, false));
        assert_eq!(pass(400, true), (false, false));
        assert_eq!(pass(413, true), (false, false));
        assert_eq!(pass(414, true), (false, true));
    }

    #[test]
    fn house_handoff_and_retained_refresh_preserve_partial_resting_cadences() {
        let owner = RestingAreaSessions::default();
        let destination = GameSessionId::decode(&id(5)).expect("destination");
        owner.install(session(), actor(), 7);
        for _ in 0..179 {
            owner.cadence(session(), actor(), true, true, 1000, 120);
        }
        owner
            .transfer_session(session(), destination, actor())
            .expect("native handoff");
        assert_eq!(owner.streak(session(), actor()), None);
        owner.refresh(destination, actor(), 7);
        assert_eq!(
            owner.cadence(destination, actor(), true, true, 1000, 120),
            (true, false)
        );
        owner
            .transfer_session(session(), destination, actor())
            .expect("idempotent replay");
        for _ in 0..59 {
            assert!(!owner.cadence(destination, actor(), true, true, 1000, 120).1);
        }
        assert!(owner.cadence(destination, actor(), true, true, 1000, 120).1);
        owner
            .transfer_session(destination, session(), actor())
            .expect("native return");
        assert_eq!(owner.streak(destination, actor()), None);
        assert_eq!(owner.streak(session(), actor()), Some(7));
    }

    #[test]
    fn premium_is_required_for_stamina_and_soul_tiers() {
        let owner = RestingAreaSessions::default();
        owner.install(session(), actor(), 7);
        for _ in 0..360 {
            assert_eq!(
                owner.cadence(session(), actor(), true, false, 1000, 1),
                (false, false)
            );
        }
        assert_eq!(
            owner.cadence(session(), actor(), true, true, 1000, 1),
            (false, true)
        );
    }

    #[test]
    fn resting_free_account_gets_hp_and_mana_without_streak() {
        // Winter Update 2026: the area grants its bonus tier without any reward streak;
        // the spell owner caps a Free account at HP and mana regeneration.
        let owner = RestingAreaSessions::default();
        owner.install(session(), actor(), 0);
        assert_eq!(owner.tier(session(), actor(), true), RESTING_TIER);
        assert_eq!(owner.tier(session(), actor(), false), 0);
        assert_eq!(
            RestingAreaSessions::default().tier(session(), actor(), true),
            0
        );
        for _ in 0..360 {
            assert_eq!(
                owner.cadence(session(), actor(), true, false, 1000, 1),
                (false, false)
            );
        }
    }

    #[test]
    fn resting_premium_gets_double_and_stamina_soul_without_streak() {
        let owner = RestingAreaSessions::default();
        owner.install(session(), actor(), 0);
        assert_eq!(owner.tier(session(), actor(), true), RESTING_TIER);
        let mut gains = (0, 0);
        for _ in 0..180 {
            let (stamina, soul) = owner.cadence(session(), actor(), true, true, 1000, 120);
            gains.0 += u32::from(stamina);
            gains.1 += u32::from(soul);
        }
        assert_eq!(gains, (1, 1));
    }
}
