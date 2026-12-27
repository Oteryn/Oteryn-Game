use super::*;
use crate::domain::CharacterId;
use oteryn_gameplay_progression::wheel::WHEEL_LEVEL_OFFSET;

mod house;

/// Why the Wheel of a session could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WheelUnread {
    /// No ruleset, or no Character with progression: nothing to load.
    Absent,
    /// A busy database did not answer. It is asked again at once.
    Busy,
    Refused,
}

impl WheelUnread {
    fn of(error: &crate::durability::character_progression::CharacterProgressionError) -> Self {
        use crate::durability::{
            DurabilityError, character_progression::CharacterProgressionError,
        };
        match error {
            CharacterProgressionError::Unavailable(error)
                if error.is_holder_unavailable()
                    || matches!(error, DurabilityError::RootPassDeadlineExceeded) =>
            {
                Self::Busy
            }
            _ => Self::Refused,
        }
    }
}

/// What the read of a session's gems says about them.
#[derive(Debug)]
enum AtelierRead {
    Known(Option<oteryn_gameplay_progression::atelier::AtelierState>),
    /// A busy database says nothing: the gems are asked again at once, and the allocation that is
    /// read already counts until then.
    Busy,
}

impl AtelierRead {
    fn of(
        read: Result<
            Option<oteryn_gameplay_progression::atelier::AtelierState>,
            crate::durability::character_progression::CharacterProgressionError,
        >,
    ) -> Self {
        match read {
            Ok(atelier) => Self::Known(atelier),
            Err(error) if WheelUnread::of(&error) == WheelUnread::Busy => Self::Busy,
            Err(_) => Self::Known(None),
        }
    }

    /// The gems of the session after this read. A busy one leaves what is known, and a session
    /// without known gems has no entry: that is what [`gems_are_owed`] asks for.
    fn install(self, gems: &mut SessionGems, session: GameSessionId) {
        match self {
            Self::Known(atelier) => {
                gems.insert(session, atelier);
            }
            Self::Busy => {
                if gems.get(&session).is_some_and(Option::is_none) {
                    gems.remove(&session);
                }
            }
        }
    }
}

type SessionGems = std::collections::HashMap<
    GameSessionId,
    Option<oteryn_gameplay_progression::atelier::AtelierState>,
>;

/// Whether the read of the session's gems did not answer.
fn gems_are_owed(gems: &SessionGems, session: GameSessionId) -> bool {
    !gems.contains_key(&session)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Installs the current Wheel maxima in the live vitals owner. Re-reading current actor
    /// eligibility makes allocation, Premium and level/promotion transitions converge here.
    pub(in crate::gameplay_transport) async fn refresh_wheel_vitals(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.refresh_wheel_vitals_for_transport(actor, session, None)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_wheel_vitals_for_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> bool {
        // Without a current allocation there are no Wheel effects to qualify. In particular,
        // observing vitals must not take the root's sole holder away from death reconciliation.
        // Still apply zero bonuses below so a removed/stale allocation clears old maxima.
        let (promoted, premium) = if self.wheel_has_current_allocation(session) {
            // Qualify both facts before changing live vitals. A failed owner read leaves the
            // published state intact so join, cadence or a status recovery can try again.
            let Some(eligibility) = self
                .refresh_wheel_spell_access(actor, session, generation)
                .await
            else {
                return false;
            };
            eligibility
        } else {
            (false, false)
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if generation.is_some_and(|generation| {
            !states.current_cooldown_transport(actor, session, generation)
        }) {
            return false;
        }
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return false;
        };
        let premium = premium && state.hunting_premium_current(self.owner_now().get());
        let bonuses = self.state_wheel_bonuses(state, session, promoted, premium);
        if state
            .apply_wheel_maximum_bonus(bonuses.max_health, bonuses.max_mana)
            .is_err()
        {
            return false;
        }
        state.install_wheel_effects_at(bonuses, self.owner_now().get());
        true
    }

    /// Read qualified Wheel bonuses before restoring a cold actor's pools. The admission
    /// caller revalidates the Character revision and current custody after these reads.
    /// Normal Wheel admission still owns reset, initialization and session publication.
    pub(in crate::gameplay_transport) async fn admission_wheel_vital_bonuses(
        &self,
        character: CharacterId,
        account: Option<[u8; 16]>,
        vocation: &str,
        level: u32,
    ) -> Option<(u32, u32)> {
        self.read_admission_wheel_vital_bonuses(character, account, vocation, level, false)
            .await
            .unwrap_or_default()
    }

    pub(super) async fn read_admission_wheel_vital_bonuses(
        &self,
        character: CharacterId,
        account: Option<[u8; 16]>,
        vocation: &str,
        level: u32,
        first_entry: bool,
    ) -> Result<Option<(u32, u32)>, AdmissionRefusal> {
        use AdmissionRefusal::Unavailable;
        let (Some(ruleset), Some(account)) = (&self.wheel_ruleset, account) else {
            return Ok(None);
        };
        let wait_for_premium = first_entry && self.premium.pulls_enabled();
        if level <= WHEEL_LEVEL_OFFSET
            || (!wait_for_premium && !self.premium_gate(account).await.premium_current())
        {
            return Ok(None);
        }
        let (allocation, atelier) = if first_entry {
            let wheel = self
                .root
                .read_login_wheel(self.character, character, std::sync::Arc::clone(ruleset))
                .await
                .map_err(|_| Unavailable)?;
            let Some(wheel) = wheel else {
                return Ok(None);
            };
            (wheel.allocation, wheel.atelier)
        } else {
            let promoted = self
                .root
                .read_character_promotion(self.character, character)
                .await
                .map_err(|_| Unavailable)?;
            if !promoted {
                return Ok(None);
            }
            let allocation = self
                .root
                .read_character_wheel(self.character, character, std::sync::Arc::clone(ruleset))
                .await
                .map_err(|_| Unavailable)?;
            if !allocation.current {
                return Ok(None);
            }
            // Other restores keep their existing best-effort projection. A busy database says
            // nothing about the gems: it ends the restore like the reads above.
            let atelier = match self
                .root
                .read_character_atelier(self.character, character)
                .await
            {
                Ok(atelier) => atelier,
                Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
                    error,
                )) if error.is_holder_unavailable() => return Err(Unavailable),
                Err(_) => None,
            };
            (allocation, atelier)
        };
        let bonuses = super::super::spell_access_facts::project_wheel_effects(
            &allocation,
            atelier.as_ref(),
            vocation,
            level,
            true,
        )
        .ok_or(Unavailable)?;
        if wait_for_premium
            && (bonuses.max_health != 0 || bonuses.max_mana != 0)
            && !self.await_wheel_premium(account).await
        {
            return Ok(None);
        }
        Ok(Some((bonuses.max_health, bonuses.max_mana)))
    }

    async fn await_wheel_premium(&self, account: [u8; 16]) -> bool {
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

    fn state_wheel_bonuses(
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

    pub(in crate::gameplay_transport) fn wheel_has_current_allocation(
        &self,
        session: GameSessionId,
    ) -> bool {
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

    /// WHEEL-0 §4 "Wheel reset" and "Load": the admission Wheel reset in the Character's
    /// revision slot, then the session's allocation. A failed load fails the session's Wheel
    /// closed (every stage 0), never the login.
    pub(in crate::gameplay_transport) async fn admit_wheel_session(&self, session: GameSessionId) {
        // A Character without an allocation starts no Atelier either.
        let (allocation, atelier) = match self.load_wheel_session(session).await {
            Ok((allocation, atelier)) => (Some(allocation), atelier),
            Err(unread) => {
                match unread {
                    WheelUnread::Busy => self.schedule_unread_refresh(session),
                    WheelUnread::Refused => self.schedule_quest_refresh(session),
                    WheelUnread::Absent => {}
                }
                (None, AtelierRead::Known(None))
            }
        };
        if matches!(atelier, AtelierRead::Busy) {
            self.schedule_unread_refresh(session);
        }
        if let Ok(mut sessions) = self.states.atelier_sessions.lock() {
            atelier.install(&mut sessions, session);
        }
        if let Ok(mut sessions) = self.states.wheel_sessions.lock() {
            sessions.insert(session, allocation);
        }
    }

    /// Whether the cadence loads the session's Wheel again: a load has failed, or its gems were not
    /// read. A session that was never loaded owes nothing here.
    pub(super) fn wheel_load_is_owed(&self, session: GameSessionId) -> bool {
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

    async fn load_wheel_session(
        &self,
        session: GameSessionId,
    ) -> Result<
        (
            crate::durability::character_wheel::WheelAllocation,
            AtelierRead,
        ),
        WheelUnread,
    > {
        let ruleset = self.wheel_ruleset.as_ref().ok_or(WheelUnread::Absent)?;
        let fence = self
            .current_quest_fence(session)
            .await
            .map_err(|()| WheelUnread::Busy)?
            .ok_or(WheelUnread::Absent)?;
        let allocation = crate::durability::character_wheel::admit_character_wheel(
            &self.revision_sequencer,
            self.root,
            self.character,
            self.holder,
            fence,
            ruleset,
        )
        .await
        .map_err(|error| WheelUnread::of(&error))?;
        if self.premium_coordinator.is_some()
            && let Ok(Some(fence)) = self.current_quest_fence(session).await
        {
            let _ = self.initialize_atelier_session(fence.item_fence()).await;
        }
        let atelier = AtelierRead::of(
            self.root
                .read_character_atelier(self.character, fence.character_id)
                .await,
        );
        Ok((allocation, atelier))
    }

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

fn project_wheel_runtime_effects(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "qualified embedded dispatch fixture")]
mod tests {
    use super::*;

    #[test]
    fn dispatch_projects_full_slice_conviction_and_revelation_effects() {
        let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()
            .expect("qualified catalogue");
        let mut points = [0; oteryn_gameplay_progression::wheel::WHEEL_SLOTS];
        for (index, slot) in data.wheel()["topology"]
            .as_array()
            .expect("topology")
            .iter()
            .enumerate()
        {
            if slot["domain"] == "green" {
                points[index] = u16::try_from(slot["capacity"].as_u64().expect("capacity"))
                    .expect("bounded capacity");
            }
        }
        let allocation = crate::durability::character_wheel::WheelAllocation {
            wheel_ruleset_revision: Some(data.revision().to_owned()),
            wheel_revision: 1,
            slots: crate::durability::character_wheel::WheelSlots::new(points)
                .expect("bounded slots"),
            current: true,
        };
        let effects = project_wheel_runtime_effects(&allocation, "elite_knight", 2_000, true, true)
            .expect("dispatch projection");
        assert_eq!(effects.revelation_stages.get("gift_of_life"), Some(&3));
        assert!(effects.life_leech_hundredths_percent > 0);
        assert!(effects.sockets.gem_vessel_nodes > 0);
    }
}

#[cfg(test)]
mod unread_tests {
    use super::{AtelierRead, SessionGems, WheelUnread, gems_are_owed};
    use crate::durability::{
        DurabilityError, character_progression::CharacterProgressionError as Error,
    };

    #[test]
    fn only_a_busy_database_is_asked_again_at_once() {
        for (error, unread) in [
            (
                Error::Unavailable(DurabilityError::RootNotReady),
                WheelUnread::Busy,
            ),
            (
                Error::Unavailable(DurabilityError::RootPassDeadlineExceeded),
                WheelUnread::Busy,
            ),
            (
                Error::Unavailable(DurabilityError::InvalidStoredState),
                WheelUnread::Refused,
            ),
            (Error::AuthorityRejected, WheelUnread::Refused),
        ] {
            assert_eq!(WheelUnread::of(&error), unread);
        }
    }

    /// The gems alone are asked again. What the session has stays, so its maxima do not fall and
    /// rise again, and the allocation of the same load is not lost with them.
    #[test]
    fn a_busy_read_of_the_gems_leaves_the_known_ones() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_progression::atelier::AtelierState;
        let session = crate::foundation::GameSessionId::decode(&[
            1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
        ])?;
        let busy = || AtelierRead::of(Err(Error::Unavailable(DurabilityError::RootNotReady)));
        let known = || Some(AtelierState::default());
        let mut gems = SessionGems::new();
        busy().install(&mut gems, session);
        assert!(gems_are_owed(&gems, session), "never read");
        AtelierRead::of(Ok(known())).install(&mut gems, session);
        busy().install(&mut gems, session);
        assert_eq!(gems.get(&session), Some(&known()));
        AtelierRead::of(Err(Error::AuthorityRejected)).install(&mut gems, session);
        assert_eq!(gems.get(&session), Some(&None));
        assert!(!gems_are_owed(&gems, session), "refused is an answer");
        busy().install(&mut gems, session);
        assert!(gems_are_owed(&gems, session));
        Ok(())
    }
}
