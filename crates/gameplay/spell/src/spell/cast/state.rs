//! Runtime player state transitions, vitals and payment witnesses.

use std::collections::BTreeSet;

use oteryn_protocol_oteryn::actor_spell::{ActorVitals, MAX_VITAL_POOL, SpellCastDisposition};
use oteryn_simulation_determinism::SemanticTimeMicros;

use super::{CharacterCastFacts, PlayerSpellState, solo};
use crate::ability::creature_bite::{FlooredDamage, floor_creature_damage};
use crate::spell::harmony::{HarmonyMultiplier, MonkState, MonkStateError};
use crate::spell::{CasterState, HarmonyRole, SpellBook, SpellDefinition, Vocation};

impl PlayerSpellState {
    #[allow(
        clippy::too_many_arguments,
        reason = "one paid field and its exact caster"
    )]
    pub fn install_divine_empowerment(
        &mut self,
        caster: crate::foundation::ExactActorRef,
        positions: Vec<crate::spell::chain::TilePosition>,
        origin: crate::spell::chain::TilePosition,
        expires_micros: u64,
        interval_micros: u64,
        bonus_percent: u32,
        now: u64,
    ) {
        self.divine_empowerment = Some(super::DivineEmpowerment {
            caster,
            standing_on_field: positions.contains(&origin),
            positions,
            expires_micros,
            interval_micros,
            next_poll_micros: now.saturating_add(interval_micros),
            bonus_percent,
        });
    }

    /// Crystal player_wheel.cpp checks the owner tile at cast and on a one-second think cadence.
    pub fn poll_divine_empowerment(
        &mut self,
        caster: crate::foundation::ExactActorRef,
        position: crate::foundation::MovementLocalPosition,
        now: u64,
    ) {
        let Some(field) = self.divine_empowerment.as_mut() else {
            return;
        };
        if field.caster != caster || now >= field.expires_micros || self.health == 0 {
            self.divine_empowerment = None;
        } else if now >= field.next_poll_micros {
            field.standing_on_field = field.positions.iter().any(|tile| {
                (tile.x, tile.y, tile.floor) == (position.x, position.y, position.floor)
            });
            field.next_poll_micros = now.saturating_add(field.interval_micros);
        }
    }

    pub fn divine_empowerment_percent(
        &self,
        caster: crate::foundation::ExactActorRef,
        now: u64,
    ) -> u32 {
        self.divine_empowerment
            .as_ref()
            .filter(|field| {
                field.caster == caster
                    && field.standing_on_field
                    && self.health > 0
                    && now < field.expires_micros
            })
            .map_or(0, |field| field.bonus_percent)
    }

    /// Replaces the Wheel dedication contribution without changing the Character-owned base.
    /// Lower maxima clamp the live pools; higher maxima do not grant health or mana.
    pub fn apply_wheel_maximum_bonus(
        &mut self,
        health_bonus: u32,
        mana_bonus: u32,
    ) -> Result<bool, SpellCastDisposition> {
        let (max_health, max_mana) = self
            .wheel_maxima(health_bonus, mana_bonus)
            .ok_or(SpellCastDisposition::Rejected)?;
        let changed = (self.unlimited_health(), self.facts.max_mana) != (max_health, max_mana);
        if changed {
            let revision = self
                .revision
                .checked_add(1)
                .ok_or(SpellCastDisposition::Rejected)?;
            self.facts.max_health = self.project_health(max_health);
            self.facts.max_mana = max_mana;
            self.health = self.health.min(self.facts.max_health);
            self.mana = self.mana.min(max_mana);
            self.revision = revision;
        }
        Ok(changed)
    }

    fn wheel_maxima(&self, health_bonus: u32, mana_bonus: u32) -> Option<(u32, u32)> {
        let health = self.base_max_health.checked_add(health_bonus)?;
        let mana = self.base_max_mana.checked_add(mana_bonus)?;
        (health <= MAX_VITAL_POOL && mana <= MAX_VITAL_POOL).then_some((health, mana))
    }

    /// Initialize a cold actor's pools against the qualified Wheel maxima.
    /// A missing saved pair represents full pools. This is initial state, so it
    /// does not advance the actor's vitals revision.
    pub fn restore_admitted_vitals(
        &mut self,
        saved: Option<(u32, u32)>,
        wheel_bonus: Option<(u32, u32)>,
    ) {
        if let Some((health, mana)) =
            wheel_bonus.and_then(|(health, mana)| self.wheel_maxima(health, mana))
        {
            self.facts.max_health = health;
            self.facts.max_mana = mana;
            self.health = health;
            self.mana = mana;
        }
        if let Some((health, mana)) = saved {
            self.restore_saved_vitals(health, mana);
        }
    }

    /// Knowledge supplied by the fenced durable Character owner, never by client intent.
    pub fn install_learned_spells(&mut self, learned: BTreeSet<String>) {
        self.learned = learned;
    }
    pub fn learned_spells(&self) -> &BTreeSet<String> {
        &self.learned
    }

    pub fn source_cooldown_deadlines(&self) -> Vec<(String, u64)> {
        self.cooldowns.canonical_deadlines()
    }
    pub const fn character_facts(&self) -> CharacterCastFacts {
        self.facts
    }

    /// Compare the durable Character base without mistaking current Wheel maxima or
    /// the Promotion/Premium soul projection for a changed Character build.
    pub fn matches_character_base(&self, base: CharacterCastFacts) -> bool {
        self.facts.vocation == base.vocation
            && self.facts.level == base.level
            && self.facts.magic_level == base.magic_level
            && self.base_max_health == base.max_health
            && self.base_max_mana == base.max_mana
    }

    pub fn stage_committed_player_hit_history(
        &mut self,
        source: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        lease: u64,
        at_us: u64,
    ) -> Result<(), SpellCastDisposition> {
        self.field_attack_history
            .record_staged_player_hit(source, session, lease, at_us)
    }
    pub fn source_field_attack_history(
        &self,
        source: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        lease: u64,
        now_us: u64,
        in_fight_ms: u32,
    ) -> Option<bool> {
        self.field_attack_history
            .has_been_attacked(source, session, lease, now_us, in_fight_ms)
    }
    pub const fn source_party_vitals(&self) -> (u32, u32) {
        (self.health, self.facts.max_health)
    }
    /// Current owner-installed Premium fact on the same semantic clock as the kill.
    pub fn hunting_premium_current(&self, now_micros: u64) -> bool {
        self.premium_current
            && self
                .premium_valid_until_micros
                .is_some_and(|until| now_micros < until)
    }
    /// The vocation whose benefits apply now: the stored one keeps its base key, and the
    /// promotion counts only while Premium is current.
    pub const fn effective_vocation(&self) -> Vocation {
        if self.premium_current && self.stored_promotion {
            self.facts.vocation.promoted()
        } else {
            crate::spell::food_regeneration::effective(self.facts.vocation, self.premium_current)
        }
    }
    pub const fn source_party_vocation(&self) -> Vocation {
        self.facts.vocation
    }
    pub const fn owned_base_speed(&self) -> u32 {
        self.base_speed
    }
    pub const fn standard_stance(
        &self,
    ) -> Option<oteryn_gameplay_spell_rules::native_actor_states::StandardStance> {
        self.stance
    }
    pub fn durable_stance_key(&self) -> Option<&str> {
        self.stance_key.as_deref()
    }
    pub fn pending_stance(&self) -> Option<&crate::spell::stance_execution::PreparedStance> {
        self.pending_stance.as_deref()
    }

    pub fn load_owned_build(
        &mut self,
        build: &crate::durability::character_build::DurableBuildState,
    ) -> Result<(), SpellCastDisposition> {
        if Vocation::from_key(build.vocation()) != Some(self.facts.vocation)
            || u32::from(build.magic().0) != self.facts.magic_level
        {
            return Err(SpellCastDisposition::Rejected);
        }
        let skills = build.skills().map(|(level, _)| level);
        if self.owned_skills.is_some_and(|current| current != skills) {
            return Err(SpellCastDisposition::Rejected);
        }
        self.owned_skills = Some(skills);
        Ok(())
    }
    pub fn load_owned_stance(
        &mut self,
        loaded: &crate::durability::character_stance::DurableCharacterStance,
        book: &SpellBook,
    ) -> Result<(), SpellCastDisposition> {
        if self
            .stance_key
            .as_deref()
            .is_some_and(|key| Some(key) != loaded.key())
        {
            return Err(SpellCastDisposition::Rejected);
        }
        self.stance = crate::spell::stance_execution::active_stance_from_book(
            loaded.key(),
            self.facts.vocation,
            book,
        );
        self.stance_key = loaded.key().map(str::to_owned);
        Ok(())
    }
    pub fn after_creature_mana_drain(&self, magnitude: u32) -> Option<(Self, u32)> {
        if self.health == 0 || magnitude == 0 {
            return None;
        }
        let applied = self.mana.min(magnitude);
        let mut next = self.clone();
        if applied > 0 {
            next.mana -= applied;
            next.revision = next.revision.checked_add(1)?;
        }
        Some((next, applied))
    }

    /// PARITY-EQUIP-MODIFIERS-1: the life and mana an attacker's hit leeches (`game.cpp:8760-8764`),
    /// each capped at its maximum. `None` for a dead actor or when nothing changes, so a leech
    /// that restores nothing is no vitals write.
    #[must_use]
    pub fn after_leech(&self, health_gain: u32, mana_gain: u32) -> Option<Self> {
        if self.health == 0 {
            return None;
        }
        let health = self.health.max(
            self.health
                .saturating_add(health_gain)
                .min(self.facts.max_health),
        );
        let mana = self
            .mana
            .max(self.mana.saturating_add(mana_gain).min(self.facts.max_mana));
        if health == self.health && mana == self.mana {
            return None;
        }
        let mut next = self.clone();
        next.health = health;
        next.mana = mana;
        next.revision = next.revision.checked_add(1)?;
        Some(next)
    }

    /// The Serene initialization evaluation (§8.2), in the owner step that makes the actor
    /// playable: a fresh admission, a same-GameSession reconnect or FND-04B §21 recovery. No
    /// command of a monk is accepted before it.
    pub fn make_playable(&mut self, now: SemanticTimeMicros) -> Result<(), MonkStateError> {
        self.initialize_playable(now, false)
    }

    /// Reinitialize a retained actor without crediting missed regeneration ticks.
    pub fn reattach(&mut self, now: SemanticTimeMicros) -> Result<(), MonkStateError> {
        self.initialize_playable(now, true)
    }

    fn initialize_playable(
        &mut self,
        now: SemanticTimeMicros,
        reattach: bool,
    ) -> Result<(), MonkStateError> {
        let regeneration_due = now
            .get()
            .checked_add(u64::from(crate::spell::food_regeneration::FOOD_TICK_MS) * 1_000)
            .ok_or(MonkStateError::TimeOverflow)?;
        match &mut self.monk {
            Some(monk) => monk.initialize(now, &solo()),
            None => Ok(()),
        }?;
        if self
            .regeneration_next_tick_us
            .is_none_or(|due| reattach && due < now.get())
        {
            self.regeneration_next_tick_us = Some(regeneration_due);
        }
        Ok(())
    }

    /// The session left the actor: Harmony and the forced time are kept, and commands wait for
    /// the next [`Self::make_playable`].
    pub fn detach(&mut self) {
        if let Some(monk) = &mut self.monk {
            monk.detach();
        }
    }

    /// The periodic 1000 ms Serene evaluation (§8.2). `true` when Serene changed; the change then
    /// has its own `ACTOR_VITALS` revision. On an error nothing changes.
    pub fn tick(&mut self, now: SemanticTimeMicros) -> Result<bool, MonkStateError> {
        self.tick_with_world(now, &solo())
    }
    pub fn tick_with_world(
        &mut self,
        now: SemanticTimeMicros,
        world: &dyn crate::spell::harmony::SereneWorld,
    ) -> Result<bool, MonkStateError> {
        let Some(monk) = &self.monk else {
            return Ok(false);
        };
        let mut monk = monk.clone();
        if !monk.tick(now, world)? {
            self.monk = Some(monk);
            return Ok(false);
        }
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(MonkStateError::TimeOverflow)?;
        self.monk = Some(monk);
        Ok(true)
    }

    /// The values the actor-end save writes (§8.2): Harmony and the forced Serene time left at
    /// `now`. `None` for an actor that is not a monk.
    pub fn monk_save_values(&self, now: SemanticTimeMicros) -> Option<(u8, u64)> {
        self.monk
            .as_ref()
            .map(|monk| (monk.harmony(), monk.serene_forced_remaining(now)))
    }

    /// GAME-AI-01 slice §4.7 (D54): the state after one creature hit of `magnitude`. Health never
    /// drops below 1 (no player death in V1). `None` when the hit removes nothing (the actor is
    /// already at 1) or the revision is exhausted; the state is then unchanged.
    pub fn after_creature_damage(&self, magnitude: u32) -> Option<(Self, FlooredDamage)> {
        let damage = floor_creature_damage(self.health, magnitude);
        if damage.applied == 0 {
            return None;
        }
        let mut next = self.clone();
        next.health = damage.health_after;
        next.recent_damage.record_with_latest(damage.applied);
        next.revision = next.revision.checked_add(1)?;
        Some((next, damage))
    }

    /// All damage taken in the five minutes that end at the latest hit.
    pub fn recent_damage_total(&self) -> u64 {
        self.recent_damage.total()
    }

    /// Recovery raises a living player's health to their Character-owned maximum.
    pub fn after_base_health_recovery(&self) -> Option<Self> {
        if self.health == 0 {
            return None;
        }
        self.after_health_gain(u64::from(self.base_max_health.saturating_sub(self.health)))
            .map(|(next, _)| next)
    }

    /// Native successor for an already resolved health credit. The occurrence owner
    /// supplies the magnitude and suppresses replay before applying the successor.
    /// Zero/full-pool credit keeps the revision; positive credit requires a successor.
    pub fn after_health_gain(&self, amount: u64) -> Option<(Self, u32)> {
        let available = self.facts.max_health.checked_sub(self.health)?;
        let gained = u32::try_from(amount.min(u64::from(available))).ok()?;
        let mut next = self.clone();
        if gained != 0 {
            next.health = next.health.checked_add(gained)?;
            next.revision = next.revision.checked_add(1)?;
        }
        Some((next, gained))
    }

    /// Native successor for an already resolved mana credit. This method does not
    /// choose a leech formula or decide which incoming damage component is inverted.
    /// Zero/full-pool credit keeps the revision; positive credit requires a successor.
    pub fn after_mana_gain(&self, amount: u64) -> Option<(Self, u32)> {
        let available = self.facts.max_mana.checked_sub(self.mana)?;
        let gained = u32::try_from(amount.min(u64::from(available))).ok()?;
        let mut next = self.clone();
        if gained != 0 {
            next.mana = next.mana.checked_add(gained)?;
            next.revision = next.revision.checked_add(1)?;
        }
        Some((next, gained))
    }

    /// Install the tile-qualified projection before the existing regeneration clock runs.
    pub fn set_resting_streak(&mut self, streak: u32) {
        self.resting_streak = streak;
    }

    /// One soul point from the resting-area owner, capped by the current actor facts.
    pub fn after_resting_soul(&self) -> Option<Self> {
        let mut next = self.clone();
        if next.health != 0 && next.soul < next.facts.max_soul {
            next.soul = next.soul.checked_add(1)?;
            next.revision = next.revision.checked_add(1)?;
        }
        Some(next)
    }

    /// CHAR-VITALS-1: a newly created runtime actor takes the health and mana its Character's
    /// last-position row saved, each capped at its current maximum, in the owner step that
    /// creates it, before its first command and before any vitals snapshot is sent. It is the
    /// actor's initial state, so the `ACTOR_VITALS` revision is unchanged. A health that would be
    /// zero changes nothing: a saved actor is alive, and the actor keeps its maxima.
    /// Manual combat.md:280: restore pre-entry pools under a new published vitals revision.
    pub fn after_drome_exit(&self, health: u32, mana: u32) -> Option<Self> {
        let mut next = self.clone();
        next.restore_saved_vitals(health, mana);
        next.drome_practice = false;
        next.clear_drome_statuses();
        next.revision = next.revision.checked_add(1)?;
        Some(next)
    }
    pub fn restore_saved_vitals(&mut self, health: u32, mana: u32) {
        let health = health.min(self.facts.max_health);
        if health == 0 {
            return;
        }
        self.health = health;
        self.mana = mana.min(self.facts.max_mana);
    }

    /// FOOD-REGEN-1 successor: the fed time extended by `regeneration_seconds` under one successor
    /// revision, so the new condition is published like any other ACTOR_VITALS-revision change.
    /// `None` when eating is refused (full or unrepresentable) or the revision is exhausted.
    pub fn after_food(&self, regeneration_seconds: u16, now_ms: u64) -> Option<Self> {
        let mut next = self.clone();
        crate::spell::actor_conditions::eat_food(&mut next, regeneration_seconds, now_ms).ok()?;
        next.revision = next.revision.checked_add(1)?;
        Some(next)
    }

    /// Test only: stages a wounded actor (no damage owner exists yet).
    #[cfg(any(test, feature = "test-support"))]
    pub const fn set_health_for_test(&mut self, health: u32) {
        self.health = health;
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn payment_anchor_from(
        &self,
        before: &Self,
    ) -> Option<crate::spell::combat_batch::SpellAnchor> {
        let anchor = crate::spell::combat_batch::SpellAnchor {
            expected_revision: before.revision,
            next_revision: self.revision,
            paid_mana: before.mana.checked_sub(self.mana)?,
            paid_soul: before.soul.checked_sub(self.soul)?,
            cooldown_deadlines: self.cooldowns.canonical_deadlines(),
        };
        self.paid_successor_of(before, &anchor).then_some(anchor)
    }

    /// Compare the complete common payment against the actual predecessor. This is data
    /// consistency, never current actor/session authority; the Channel owner checks those.
    pub fn paid_successor_of(
        &self,
        before: &Self,
        anchor: &crate::spell::combat_batch::SpellAnchor,
    ) -> bool {
        (self.facts == before.facts && self.training == before.training
            || self.training_payment.as_ref().is_some_and(|witness| {
                witness.matches(
                    before.training.as_ref(),
                    self.training.as_ref(),
                    anchor.paid_mana,
                    before.facts,
                    self.facts,
                )
            }))
            && self.premium_current == before.premium_current
            && self.premium_valid_until_micros == before.premium_valid_until_micros
            && self.owned_skills == before.owned_skills
            && self.imbuement_skills == before.imbuement_skills
            && self.imbuement_speed == before.imbuement_speed
            && self.wheel_effects == before.wheel_effects
            && self.wheel_gift == before.wheel_gift
            && self.wheel_equipment == before.wheel_equipment
            && self.wheel_proficiency_weapon == before.wheel_proficiency_weapon
            && self.virtue_party == before.virtue_party
            && self.equipped_mantra == before.equipped_mantra
            && self.equipped_armor == before.equipped_armor
            && self.equipped_mana_shield == before.equipped_mana_shield
            && self.equipped_defence == before.equipped_defence
            && self.equipped_offence == before.equipped_offence
            && self.timed_equipment == before.timed_equipment
            && self.base_speed == before.base_speed
            && anchor.expected_revision == before.revision
            && before.revision.checked_add(1) == Some(anchor.next_revision)
            && self.revision == anchor.next_revision
            && before.mana.checked_sub(anchor.paid_mana) == Some(self.mana)
            && before.soul.checked_sub(anchor.paid_soul) == Some(self.soul)
            && self.cooldowns.canonical_deadlines() == anchor.cooldown_deadlines
    }

    /// Restore spell leech within the already revisioned, paid batch successor.
    pub fn apply_batch_leech(&mut self, health_gain: u32, mana_gain: u32) {
        if self.health == 0 {
            return;
        }
        self.health = self.health.max(
            self.health
                .saturating_add(health_gain)
                .min(self.facts.max_health),
        );
        self.mana = self
            .mana
            .max(self.mana.saturating_add(mana_gain).min(self.facts.max_mana));
    }

    pub fn apply_batch_heal(&mut self, magnitude: i64) -> Result<(), SpellCastDisposition> {
        let magnitude = u64::try_from(magnitude).map_err(|_| SpellCastDisposition::Rejected)?;
        if self.health > self.facts.max_health {
            return Err(SpellCastDisposition::Rejected);
        }
        self.health = u32::try_from(
            u64::from(self.health)
                .saturating_add(magnitude)
                .min(u64::from(self.facts.max_health)),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
        Ok(())
    }

    pub fn advance_batch_revision(&mut self) -> Result<(), SpellCastDisposition> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(SpellCastDisposition::Rejected)?;
        Ok(())
    }

    /// The own-actor `ActorVitalsV1` value. Harmony and Serene are the monk's live values
    /// (§8.2), and 0 and false for any other vocation.
    pub fn vitals(&self) -> ActorVitals {
        ActorVitals {
            health: self.health,
            max_health: self.facts.max_health,
            mana: self.mana,
            max_mana: self.facts.max_mana,
            soul: self.soul,
            harmony: self
                .monk
                .as_ref()
                .map_or(0, |monk| u32::from(monk.harmony())),
            serene: self.monk.as_ref().is_some_and(MonkState::serene),
            death_occurrence_id: None,
        }
    }

    pub(super) fn caster(&self, harmony_multiplier: HarmonyMultiplier) -> CasterState {
        CasterState {
            vocation: self.facts.vocation,
            level: self.facts.level,
            magic_level: self.facts.magic_level,
            premium: crate::spell::CasterPremium::from_projection(
                self.premium_current,
                self.stored_promotion,
            ),
            mana: self.mana,
            max_mana: self.facts.max_mana,
            soul: self.soul,
            learned: self.learned.clone(),
            // No V1 spell reads skills or equipment; they have no owner here yet.
            attack_skill: 0,
            attack_value: 0,
            attack_factor: 0.0,
            shielding_skill: self.owned_skills.map_or(0, |skills| u32::from(skills[5])),
            melee_weapon: false,
            shield_defense: None,
            harmony_multiplier,
        }
    }
}

/// One cast of `intent` by the actor whose state is `state`. On success the result is the next
/// state: the heal applied, mana and soul paid and the cooldowns started, with the revision one
/// higher. Any failure returns its disposition and leaves `state` as it was.
impl PlayerSpellState {
    pub fn owned_harmony_multiplier(
        &self,
        spell: &SpellDefinition,
    ) -> Result<HarmonyMultiplier, SpellCastDisposition> {
        let Some(monk) = &self.monk else {
            return Ok(HarmonyMultiplier::ONE);
        };
        monk.accept_command()
            .map_err(|_| SpellCastDisposition::Rejected)?;
        if spell.harmony_role == Some(HarmonyRole::Spender) {
            monk.spender_multiplier(
                self.facts.level,
                self.stance
                    == Some(
                        oteryn_gameplay_spell_rules::native_actor_states::StandardStance::Harmony,
                    ),
            )
            .map_err(|_| SpellCastDisposition::Rejected)
        } else {
            Ok(HarmonyMultiplier::ONE)
        }
    }
}

impl PlayerSpellState {
    pub fn owned_conditions(
        &self,
    ) -> &oteryn_gameplay_foundation::foundation::condition::ConditionStore<String> {
        &self.conditions
    }
    pub fn apply_batch_conditions(
        &mut self,
        expected: &oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>,
        next: &oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>,
    ) -> Result<(), SpellCastDisposition> {
        if &self.conditions != expected {
            return Err(SpellCastDisposition::Rejected);
        }
        self.conditions = next.clone();
        Ok(())
    }
}

impl PlayerSpellState {
    /// The owning transport resolves current account evidence and physical authority
    /// first. This pure state transition never issues commercial entitlement.
    pub fn apply_owner_premium_transition(
        &mut self,
        current: bool,
        valid_until_micros: Option<u64>,
    ) -> Result<bool, SpellCastDisposition> {
        self.apply_owner_promotion_transition(self.stored_promotion, current, valid_until_micros)
    }

    /// Install the fenced permanent promotion and current Premium projection together.
    /// Crystal's vocation transition preserves current soul when the maximum falls.
    pub fn apply_owner_promotion_transition(
        &mut self,
        promoted: bool,
        current: bool,
        valid_until_micros: Option<u64>,
    ) -> Result<bool, SpellCastDisposition> {
        if current && valid_until_micros.is_none() {
            return Err(SpellCastDisposition::Rejected);
        }
        let maximum = crate::domain::premium::soul_maximum(promoted, current);
        let wheel_disabled = !promoted
            || !current
            || self.facts.level <= oteryn_gameplay_progression::wheel::WHEEL_LEVEL_OFFSET;
        let clear_wheel_windows =
            wheel_disabled && (self.wheel_sanctuary.is_some() || self.wheel_focus_until.is_some());
        let clamp_wheel_vitals = wheel_disabled
            && (self.unlimited_health() != self.base_max_health
                || self.facts.max_mana != self.base_max_mana);
        let changed = self.premium_current != current
            || self.stored_promotion != promoted
            || self.facts.max_soul != maximum
            || clear_wheel_windows
            || clamp_wheel_vitals;
        let revision = if changed {
            self.revision
                .checked_add(1)
                .ok_or(SpellCastDisposition::Rejected)?
        } else {
            self.revision
        };
        self.premium_current = current;
        self.premium_valid_until_micros = if current { valid_until_micros } else { None };
        self.facts.max_soul = maximum;
        self.stored_promotion = promoted;
        // Crystal wheel:3641-3650 clears both timers when their perks are disabled.
        // Losing eligibility must not leave a window that reappears on later renewal.
        if clear_wheel_windows {
            self.wheel_sanctuary = None;
            self.wheel_focus_until = None;
        }
        if clamp_wheel_vitals {
            self.facts.max_health = self.project_health(self.base_max_health);
            self.facts.max_mana = self.base_max_mana;
            self.health = self.health.min(self.facts.max_health);
            self.mana = self.mana.min(self.base_max_mana);
        }
        self.revision = revision;
        Ok(changed)
    }
    pub fn apply_owner_promotion_transition_at(
        &mut self,
        promoted: bool,
        current: bool,
        valid_until_micros: Option<u64>,
        now: u64,
    ) -> Result<bool, SpellCastDisposition> {
        if self.stored_promotion != promoted || self.hunting_premium_current(now) != current {
            self.settle_wheel_gift(now);
        }
        self.apply_owner_promotion_transition(promoted, current, valid_until_micros)
    }

    pub fn expire_owner_premium(&mut self, now_micros: u64) -> Result<bool, SpellCastDisposition> {
        if self.premium_current
            && self
                .premium_valid_until_micros
                .is_none_or(|until| now_micros >= until)
        {
            self.settle_wheel_gift(now_micros);
            self.apply_owner_premium_transition(false, None)
        } else {
            Ok(false)
        }
    }
    /// DEATH-2 (Reference first player death decision §4.5, D63): the respawned actor's state,
    /// health and mana initialized under one successor revision, published as one
    /// `ACTOR_VITALS` delta. A monk's Harmony and forced Serene are reset, as the death commit
    /// writes them (§8.2), and its Serene initialization evaluation runs at `now`, the owner step
    /// that makes the respawned actor playable. `None` when the revision is exhausted.
    pub fn respawned(&self, now: SemanticTimeMicros) -> Option<Self> {
        self.respawned_with_vitals(now, None)
    }

    pub fn respawned_with_vitals(
        &self,
        now: SemanticTimeMicros,
        vitals: Option<(u32, u32)>,
    ) -> Option<Self> {
        let mut next = self.clone();
        crate::spell::actor_conditions::clear_on_lifecycle(&mut next);
        next.recent_damage = Default::default();
        next.skip_dead_wear_through(now.get() / 1_000);
        next.health = next.facts.max_health;
        next.mana = next.facts.max_mana;
        if let Some((health, mana)) = vitals {
            next.restore_saved_vitals(health, mana);
        }
        next.revision = next.revision.checked_add(1)?;
        next.divine_empowerment = None;
        next.monk = MonkState::load(next.facts.vocation, 0, 0).ok()?;
        next.make_playable(now).ok()?;
        Some(next)
    }
}

impl PlayerSpellState {
    pub fn wheel_promoted(&self) -> bool {
        self.stored_promotion
    }
    pub fn install_equipped_mantra(&mut self, mantra: u32) {
        self.equipped_mantra = mantra;
    }
    pub fn ascetic_attack_bonus(&self, stage: u8) -> u32 {
        if self.monk.is_some() && stage <= 3 {
            self.equipped_mantra.saturating_mul(u32::from(stage))
        } else {
            0
        }
    }
    pub fn equipped_mantra(&self) -> u32 {
        self.equipped_mantra
    }
    /// Canary 47dfd51f party.cpp:308-322 projects the Guiding holder's integer-half
    /// Mantra to other party players. Own equipment remains authoritative when present.
    pub fn ascetic_attack_bonus_at(&self, stage: u8, now: u64) -> u32 {
        if self.equipped_mantra > 0 {
            self.ascetic_attack_bonus(stage)
        } else if stage <= 3 {
            self.virtue_party_bonuses(now)
                .mantra
                .saturating_mul(u32::from(stage))
        } else {
            0
        }
    }
    pub fn sustain_healing_percent(&self) -> u32 {
        if self.stance
            == Some(oteryn_gameplay_spell_rules::native_actor_states::StandardStance::Sustain)
        {
            if self.monk.as_ref().is_some_and(MonkState::serene) {
                170
            } else {
                135
            }
        } else {
            100
        }
    }
    pub fn virtue_party_bonuses(&self, now: u64) -> super::super::harmony::VirtuePartyBonuses {
        if now < self.virtue_party.1 {
            self.virtue_party.0
        } else {
            Default::default()
        }
    }
    pub fn install_virtue_party_bonuses(
        &mut self,
        value: super::super::harmony::VirtuePartyBonuses,
        now: u64,
    ) -> Result<bool, SpellCastDisposition> {
        let changed = self.virtue_party.0 != value;
        let deadline = now
            .checked_add(1_000_000)
            .ok_or(SpellCastDisposition::Rejected)?;
        if changed {
            self.revision = self
                .revision
                .checked_add(1)
                .ok_or(SpellCastDisposition::Rejected)?;
        }
        self.virtue_party = (value, deadline);
        Ok(changed)
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn encounter_recovery_restores_only_the_living_base_health_pool() -> Result<(), &'static str> {
        let facts = CharacterCastFacts {
            vocation: Vocation::Knight,
            level: 8,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        };
        let mut state = PlayerSpellState::new(facts, 0, 0).ok_or("valid state")?;
        state
            .apply_wheel_maximum_bonus(20, 10)
            .map_err(|_| "valid Wheel bonus")?;
        state.health = facts.max_health - 10;
        state.mana = facts.max_mana - 15;
        let recovered = state
            .after_base_health_recovery()
            .ok_or("living successor")?;
        assert_eq!(recovered.health, facts.max_health);
        assert_eq!(recovered.mana, state.mana);
        assert_eq!(recovered.facts, state.facts);
        assert_eq!(recovered.revision, state.revision + 1);

        state.health = facts.max_health + 10;
        assert_eq!(state.after_base_health_recovery().as_ref(), Some(&state));
        state.health = 0;
        assert!(state.after_base_health_recovery().is_none());
        Ok(())
    }
}

#[cfg(test)]
mod divine_empowerment_tests {
    use super::*;
    use crate::foundation::{ChannelId, ExactActorRef, MovementLocalPosition, WorldId};
    use crate::spell::chain::TilePosition;

    #[test]
    fn divine_empowerment_checks_standing_and_stops_at_field_expiry() -> Result<(), &'static str> {
        let id = |n| [n, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, n];
        let caster = ExactActorRef::transport_fixture(
            WorldId::decode(&id(1)).map_err(|_| "world")?,
            ChannelId::decode(&id(2)).map_err(|_| "channel")?,
        );
        let mut player = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::RoyalPaladin,
                level: 100,
                magic_level: 10,
                max_health: 1_000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .ok_or("qualified caster")?;
        let field = TilePosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        player.install_divine_empowerment(caster, vec![field], field, 5_000_000, 1_000_000, 6, 0);
        let away = MovementLocalPosition {
            x: 12,
            y: 10,
            floor: 7,
        };
        player.poll_divine_empowerment(caster, away, 999_999);
        assert_eq!(player.divine_empowerment_percent(caster, 999_999), 6);
        player.poll_divine_empowerment(caster, away, 1_000_000);
        assert_eq!(player.divine_empowerment_percent(caster, 1_000_000), 0);
        let standing = MovementLocalPosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        player.poll_divine_empowerment(caster, standing, 2_000_000);
        assert_eq!(player.divine_empowerment_percent(caster, 4_999_999), 6);
        assert_eq!(player.divine_empowerment_percent(caster, 5_000_000), 0);

        player.install_divine_empowerment(
            caster,
            vec![field],
            field,
            10_000_000,
            1_000_000,
            6,
            5_000_000,
        );
        player.health = 0;
        player.poll_divine_empowerment(caster, standing, 5_000_001);
        player.health = 1;
        assert_eq!(player.divine_empowerment_percent(caster, 5_000_002), 0);
        Ok(())
    }
}
