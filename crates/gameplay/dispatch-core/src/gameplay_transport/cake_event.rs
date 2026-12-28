//! Crystal201189f data-global/scripts/quests/a_piece_of_cake/actions_cake_bite.lua:5-63
//! and data-global/scripts/lib/a_piece_of_cake_config.lua:127-185,508-512:
//! normal fixed-map USE and the existing terrain projection.

use crate::durability::cake_event::CakeMapSource;
use crate::durability::raid_runner::cake::CAKE_ACTIONS;
use crate::map::WorldBase;
use crate::map::facts::cake_bridge;
use crate::map::overlay::TilePos;
use crate::map::view::{ComposedEntry, EntrySource, MapFacts};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_world_bundle::bundle::TerrainKind;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CakeContent {
    pub monk_ms: u32,
    pub exalted_monk_ms: u32,
    pub gain_divisor: u32,
    pub golem: &'static str,
    pub name: &'static str,
    pub line: &'static str,

    pub bridge_x: [u16; 2],
    pub upper: [u16; 6],
    pub tower_z: [u8; 2],
    pub tower_x: [u16; 2],
    pub tower_y: [u16; 2],
    pub edible_z: u8,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CAKE: std::sync::LazyLock<CakeContent> = std::sync::LazyLock::new(|| {
    let content: CakeContent = serde_json::from_str(include_str!(
        "../../../../../content/quests/cake-event.json"
    ))
    .expect("invalid quests/cake-event content");
    assert!(content.gain_divisor > 0);
    assert!(
        content.tower_x[0] <= content.tower_x[1]
            && content.tower_y[0] <= content.tower_y[1]
            && content.tower_z[0] <= content.tower_z[1]
            && content.bridge_x[0] <= content.bridge_x[1]
            && cake_bridge::Y[0] <= cake_bridge::Y[1]
            && CAKE_ACTIONS.isle[0] <= CAKE_ACTIONS.isle[1]
    );
    content
});

#[test]
fn load_cake_content() {
    std::sync::LazyLock::force(&CAKE);
    assert!(!CAKE_ACTIONS.errands.is_empty());
}

pub fn extraction_speech() -> (&'static str, &'static str, &'static str) {
    (CAKE.golem, CAKE.name, CAKE.line)
}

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
        (None, Vocation::Monk) => CAKE.monk_ms,
        (None, Vocation::ExaltedMonk) => CAKE.exalted_monk_ms,
        _ => rate.health_period_ms,
    };
    let extra = |gain: u32, interval: u32| {
        if let Some(percent) = seasonal_percent.filter(|percent| *percent > 0) {
            (gain, interval.saturating_mul(100).div_ceil(percent))
        } else {
            (
                if gain == 0 {
                    0
                } else {
                    (gain / CAKE.gain_divisor).max(1)
                },
                interval,
            )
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

pub fn bridge_item(pos: TilePos) -> Option<u16> {
    let c = &*CAKE;
    if pos.floor != cake_bridge::FLOOR || !(cake_bridge::Y[0]..=cake_bridge::Y[1]).contains(&pos.y)
    {
        return None;
    }
    if (c.bridge_x[0]..=c.bridge_x[1]).contains(&pos.x) {
        Some(cake_bridge::GROUND)
    } else {
        cake_bridge::EDGES
            .contains(&pos.x)
            .then_some(cake_bridge::EDGE_ITEM)
    }
}

pub fn has_projected_bridge_floor(
    base: &WorldBase,
    facts: &impl MapFacts,
    pos: TilePos,
    entries: &[ComposedEntry],
) -> bool {
    if bridge_item(pos) != Some(cake_bridge::GROUND) {
        return false;
    }
    let Some(original) = base.tile(pos.x, pos.y, pos.floor) else {
        return false;
    };
    // The durable projection replaces a base placement in this Channel's facts.
    // A restored or authored floor, and added items with this appearance, are
    // not evidence of an active bridge.
    entries.iter().any(|entry| {
        let EntrySource::Base {
            ordinal,
            placement_key,
            ..
        } = entry.source
        else {
            return false;
        };
        entry.facts.appearance_id == cake_bridge::GROUND
            && entry.facts.terrain_kind == Some(TerrainKind::Ground)
            && matches!(entry.facts.definition, MapDefinition::Item(_))
            && original.appearance(ordinal) != Some(cake_bridge::GROUND)
            && facts.object_revision(placement_key) != 0
    })
}
