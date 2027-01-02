//! RESTING-AREA-0: session-local resting projection and owner cadence. Since Winter Update
//! 2026 the projected daily streak no longer selects the bonus tier.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_simulation_determinism::SemanticTimeMicros;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::resting_area::{
    RESTING_TIER, RestingAreaSessions, RestingTick, resting_notices, soul_interval,
};

pub fn current_vitals_owner(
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

#[cfg(test)]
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
