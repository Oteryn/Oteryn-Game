//! Crystal201189f data-global/scripts/quests/a_piece_of_cake/actions_cake_bite.lua:5-63
//! and data-global/scripts/lib/a_piece_of_cake_config.lua:127-185,508-512:
//! normal fixed-map USE and the existing terrain projection.

use crate::durability::cake_event::CakeMapSource;

pub const SEASON_REGENERATION_KEY: &str = "world.season.regeneration";

pub const SEASON_REGENERATION_SUB_ID: u32 = 615;

pub const CAKE_REGENERATION_KEY: &str = "world.cake.regeneration";

pub fn apply_world_cake_regeneration(
    state: &mut crate::spell::cast::PlayerSpellState,
    deadline: std::time::Instant,
    now_us: u64,
    content_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
) -> Option<()> {
    apply_world_regeneration(state, deadline, now_us, content_digest, session, None)
}

pub fn apply_world_regeneration(
    state: &mut crate::spell::cast::PlayerSpellState,
    deadline: std::time::Instant,
    now_us: u64,
    content_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
    seasonal_percent: Option<u32>,
) -> Option<()> {
    use crate::spell::Vocation;
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
    use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
    use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
    use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
    use oteryn_simulation_determinism::DecisionOccurrenceId;
    use oteryn_simulation_determinism::GameplayDecisionRoot;

    // The native condition tick samples time in whole milliseconds.
    let now_us = now_us / 1_000 * 1_000;
    let (key, conflict, sub_id) = if seasonal_percent.is_some() {
        (
            SEASON_REGENERATION_KEY,
            ConflictKey::SpellRegeneration(SEASON_REGENERATION_SUB_ID),
            SEASON_REGENERATION_SUB_ID,
        )
    } else {
        (CAKE_REGENERATION_KEY, ConflictKey::Recovery, 0)
    };
    let before = state.owned_conditions();
    if state.vitals().health == 0
        || before
            .active_at(conflict, now_us)
            .is_some_and(|condition| condition.definition().key() == key)
    {
        return Some(());
    }
    let remaining_ms = u32::try_from(
        deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis(),
    )
    .ok()
    .filter(|remaining| *remaining > 0)?;
    // Crystal world_bonus.lua:26-48 adds a separate COMBAT/sub0 regeneration
    // condition. Nonzero vocation gains yield at least one additional point.
    let vocation = state.source_party_vocation();
    let rate = crate::spell::food_regeneration::rate(vocation);
    // Crystal data/XML/vocations.xml:139,151 supplies the Cake condition's Monk intervals.
    let health_interval_ms = match (seasonal_percent, vocation) {
        (None, Vocation::Monk) => 7_000,
        (None, Vocation::ExaltedMonk) => 5_000,
        _ => rate.health_period_ms,
    };
    let extra = |gain: u32, interval: u32| {
        if let Some(percent) = seasonal_percent.filter(|percent| *percent > 0) {
            (gain, interval.saturating_mul(100).div_ceil(percent))
        } else {
            (if gain == 0 { 0 } else { (gain / 4).max(1) }, interval)
        }
    };
    let (health_gain, health_interval_ms) = extra(rate.health_amount, health_interval_ms);
    let (mana_gain, mana_interval_ms) = extra(rate.mana_amount, rate.mana_period_ms);
    let definition = ConditionDefinition::new(
        key,
        1,
        ConditionValues::SpellRegeneration {
            sub_id,
            duration_ms: remaining_ms,
            health_gain,
            health_interval_ms,
            mana_gain,
            mana_interval_ms,
        },
    )?;
    let root = GameplayDecisionRoot::from_bytes(content_digest);
    let facts = ApplicationFacts {
        now: now_us,
        base_speed: u16::try_from(state.owned_base_speed()).ok()?,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes(*session.as_bytes()),
    };
    let mut next = before.clone();
    next.apply(&definition, None, ConditionSourceKind::SelfUse, &[], &facts)
        .ok()?;
    let revision = state.revision().checked_add(1)?;
    let expected = state.owned_conditions().clone();
    state.apply_batch_conditions(&expected, &next).ok()?;
    state.source_set_batch_revision(revision);
    Some(())
}

pub type CachedCakeMapSources = ([u8; 32], [u8; 32], Vec<CakeMapSource>);

#[derive(Default)]
pub struct SourceCache(pub std::sync::Mutex<Option<CachedCakeMapSources>>);

/// Shared by the Channel and its House residents. Periodic actor ticks only read it.
#[derive(Default)]
pub struct BonusCache(
    pub std::sync::Mutex<Option<BonusSample>>,
    pub std::sync::Mutex<Option<(std::time::Instant, u32)>>,
);

pub struct BonusSample {
    pub checked_at: std::time::Instant,
    pub expires_at: Option<std::time::Instant>,
}

impl BonusCache {
    pub fn publish(
        &self,
        checked_at: std::time::Instant,
        bonus: Option<crate::durability::cake_event::CakeWorldBonus>,
    ) {
        if let Ok(mut cache) = self.0.lock()
            && cache
                .as_ref()
                .is_none_or(|sample| sample.checked_at <= checked_at)
        {
            *cache = Some(BonusSample {
                checked_at,
                expires_at: bonus.and_then(|bonus| {
                    checked_at.checked_add(std::time::Duration::from_millis(bonus.remaining_ms))
                }),
            });
        }
    }
}
