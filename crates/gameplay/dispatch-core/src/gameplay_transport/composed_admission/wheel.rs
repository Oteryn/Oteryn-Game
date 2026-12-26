//! Core part of `gameplay_transport::composed_admission::wheel`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod house;

use super::super::BundleCollisionIndexExt;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// The Wheel stages of `session` for one cast snapshot (WHEEL0-EL-1): derived from the cached
    /// allocation and the eligibility facts read at this use. All 0 without an allocation.
    #[allow(
        dead_code,
        reason = "SPELL-WHEEL-GATE-1 passes these stages into the cast snapshot"
    )]
    pub fn wheel_stages(
        &self,
        session: GameSessionId,
        vocation: &str,
        level: u32,
        promoted: bool,
    ) -> crate::durability::character_wheel::WheelStages {
        let Some(ruleset) = &self.wheel_ruleset else {
            return crate::durability::character_wheel::WheelStages::default();
        };
        self.states
            .wheel_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).cloned().flatten())
            .map(|allocation| {
                crate::durability::character_wheel::WheelStages::derive(
                    ruleset,
                    &allocation,
                    vocation,
                    level,
                    promoted,
                )
            })
            .unwrap_or_default()
    }

    /// Current dedication, conviction and revelation effects for stat/spell/combat owners. Like stages, this is recomputed from
    /// the session allocation on every read, so admission and a replaced allocation cannot
    /// retain an old projection.
    pub fn wheel_stat_bonuses(
        &self,
        session: GameSessionId,
        vocation: &str,
        level: u32,
        promoted: bool,
        premium: bool,
    ) -> Option<oteryn_gameplay_progression::wheel_effects::WheelStatBonuses> {
        let allocation = self
            .states
            .wheel_sessions
            .lock()
            .ok()?
            .get(&session)?
            .clone()?;
        let mut effects =
            project_wheel_runtime_effects(&allocation, vocation, level, promoted, premium)?;
        if allocation.current
            && level > 50
            && promoted
            && premium
            && let Some(state) = self
                .states
                .atelier_sessions
                .lock()
                .ok()?
                .get(&session)
                .cloned()
                .flatten()
        {
            let data =
                oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().ok()?;
            effects.contribute_gems(&state, &data, &allocation)?;
        }
        Some(effects)
    }
}

pub fn project_wheel_runtime_effects(
    allocation: &crate::durability::character_wheel::WheelAllocation,
    vocation: &str,
    level: u32,
    promoted: bool,
    premium: bool,
) -> Option<oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects> {
    let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().ok()?;
    oteryn_gameplay_progression::wheel_effects::derive_runtime_effects(
        data.wheel(),
        allocation,
        vocation,
        level,
        promoted,
        premium,
    )
}

pub type SessionGems = std::collections::HashMap<
    GameSessionId,
    Option<oteryn_gameplay_progression::atelier::AtelierState>,
>;

/// Whether the read of the session's gems did not answer.
pub fn gems_are_owed(gems: &SessionGems, session: GameSessionId) -> bool {
    !gems.contains_key(&session)
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn await_wheel_premium(&self, account: [u8; 16]) -> bool {
        let Some(coordinator) = self.premium_coordinator else {
            return false;
        };
        // First entry bounds this wait with its deadline. Observe the existing puller
        // without holding the spell lane or treating a pending snapshot as Free.
        loop {
            if let Some(current) = coordinator.restoration_premium_current(account).await {
                return current;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub fn state_wheel_bonuses(
        &self,
        state: &crate::spell::cast::PlayerSpellState,
        session: GameSessionId,
        promoted: bool,
        premium: bool,
    ) -> oteryn_gameplay_progression::wheel_effects::WheelStatBonuses {
        let facts = state.character_facts();
        let vocation = match facts.vocation {
            crate::spell::Vocation::None => "none",
            crate::spell::Vocation::Druid => "druid",
            crate::spell::Vocation::ElderDruid => "elder_druid",
            crate::spell::Vocation::Sorcerer => "sorcerer",
            crate::spell::Vocation::MasterSorcerer => "master_sorcerer",
            crate::spell::Vocation::Knight => "knight",
            crate::spell::Vocation::EliteKnight => "elite_knight",
            crate::spell::Vocation::Paladin => "paladin",
            crate::spell::Vocation::RoyalPaladin => "royal_paladin",
            crate::spell::Vocation::Monk => "monk",
            crate::spell::Vocation::ExaltedMonk => "exalted_monk",
        };
        self.wheel_stat_bonuses(session, vocation, facts.level, promoted, premium)
            .unwrap_or_default()
    }

    pub fn wheel_has_current_allocation(&self, session: GameSessionId) -> bool {
        self.states
            .wheel_sessions
            .lock()
            .ok()
            .is_some_and(|sessions| {
                sessions
                    .get(&session)
                    .and_then(Option::as_ref)
                    .is_some_and(|allocation| allocation.current)
            })
    }

    /// Whether the cadence loads the session's Wheel again: a load has failed, or its gems were not
    /// read. A session that was never loaded owes nothing here.
    pub fn wheel_load_is_owed(&self, session: GameSessionId) -> bool {
        let allocation = self
            .states
            .wheel_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).map(Option::is_some));
        match allocation {
            None => false,
            Some(false) => true,
            Some(true) => self
                .states
                .atelier_sessions
                .lock()
                .is_ok_and(|gems| gems_are_owed(&gems, session)),
        }
    }
}
