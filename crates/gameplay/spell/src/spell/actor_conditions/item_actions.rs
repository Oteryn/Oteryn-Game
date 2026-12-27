//! Item actions mutate the existing condition/vitals successor and lifecycle.
use super::*;

/// A Quest disguise is a projection of current fenced progress, with no independent timer.
/// Only this owner's condition is removed when its Quest range ends.
pub fn stage_quest_disguise(
    state: &PlayerSpellState,
    look_type: Option<u32>,
    now_ms: u64,
) -> Result<Option<PlayerSpellState>, SpellCastDisposition> {
    stage_quest_disguise_for(state, look_type, None, now_ms)
}

pub fn stage_quest_disguise_for(
    state: &PlayerSpellState,
    look_type: Option<u32>,
    duration_ms: Option<u32>,
    now_ms: u64,
) -> Result<Option<PlayerSpellState>, SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
    const KEY: &str = "quest.disguise";
    if state.health == 0 {
        return Ok(None);
    }
    if look_type == Some(0) {
        return rejected();
    }
    let current = state.conditions.get(ConflictKey::Outfit);
    let ours = current.is_some_and(|value| value.definition().key() == KEY);
    if (look_type.is_none() && !ours)
        || (ours
            && duration_ms.is_none()
            && look_type.is_some()
            && state.conditions.outfit_at(now_us(now_ms)?) == look_type)
    {
        return Ok(None);
    }
    let mut next = state.clone();
    next.conditions.remove_type(ConditionType::Outfit);
    if let Some(look_type) = look_type {
        let definition = match duration_ms {
            Some(duration_ms) => definition(
                KEY,
                ConditionValues::Outfit {
                    look_type,
                    duration_ms,
                },
            )?,
            None => ConditionDefinition::new_permanent_outfit(KEY, 1, look_type)
                .ok_or(SpellCastDisposition::Rejected)?,
        };
        apply_definition(&mut next, definition, now_ms, 0)?;
    }
    next.advance_batch_revision()?;
    Ok(Some(next))
}

/// Ends the temporary look, whatever gave it. `None` when the player wears none.
pub fn stage_outfit_end(
    state: &PlayerSpellState,
) -> Result<Option<PlayerSpellState>, SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
    if state.health == 0 || state.conditions.get(ConflictKey::Outfit).is_none() {
        return Ok(None);
    }
    let mut next = state.clone();
    next.conditions.remove_type(ConditionType::Outfit);
    next.advance_batch_revision()?;
    Ok(Some(next))
}

/// Crystal costume_bags.lua:16 uses a monster appearance for the sourced duration.
pub fn stage_item_costume(
    state: &PlayerSpellState,
    look_type: u32,
    duration_ms: u32,
    now_ms: u64,
) -> Result<PlayerSpellState, SpellCastDisposition> {
    stage_timed_outfit(state, look_type, duration_ms, now_ms, None)
}

pub fn stage_timed_outfit(
    state: &PlayerSpellState,
    look_type: u32,
    duration_ms: u32,
    now_ms: u64,
    selection: Option<oteryn_gameplay_domain::domain::appearance::AppearanceSelection<String>>,
) -> Result<PlayerSpellState, SpellCastDisposition> {
    if state.health == 0 || look_type == 0 || duration_ms == 0 {
        return rejected();
    }
    let mut next = state.clone();
    let definition = definition(
        "item.temporary.costume",
        ConditionValues::Outfit {
            look_type,
            duration_ms,
        },
    )?;
    let definition = if let Some(selection) = selection {
        definition
            .with_appearance(selection)
            .ok_or(SpellCastDisposition::Rejected)?
    } else {
        definition
    };
    apply_definition(&mut next, definition, now_ms, 0)?;
    next.advance_batch_revision()?;
    Ok(next)
}

/// Crystal 201189f fireworks_rocket.lua:11 and creature_functions.cpp:591-608:
/// Lua HP loss skips armor/origin reductions but retains mana shields and survival.
pub fn stage_item_health_loss(
    state: &PlayerSpellState,
    amount: u32,
    now_us: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_hit(
        state,
        amount,
        now_us,
        false,
        false,
        None,
        HitDelivery::DirectHealth,
    )
}

/// claw_of_the_noxious_spawn.lua:1-7: a delayed curse that starts at 1 and falls from its peak,
/// 800 to 1200 in all. A running curse is replaced.
pub fn stage_item_curse(
    state: &PlayerSpellState,
    occurrence: [u8; 16],
    now_us: u64,
) -> Result<PlayerSpellState, SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::DotElement;
    use oteryn_gameplay_foundation::foundation::condition::DamageSchedule;
    if state.health == 0 {
        return rejected();
    }
    let definition = ConditionDefinition::new_damage_schedule(
        "item.noxious_claw",
        1,
        DotElement::Cursed,
        DamageSchedule::Decreasing {
            delayed: true,
            minimum: 800,
            maximum: 1200,
            initial: Some(1),
            interval_ms: 4000,
        },
    )
    .ok_or(SpellCastDisposition::Rejected)?;
    let root = GameplayDecisionRoot::from_bytes([0; 32]);
    let facts = ApplicationFacts {
        now: now_us,
        base_speed: u16::try_from(state.base_speed).map_err(|_| SpellCastDisposition::Rejected)?,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes(occurrence),
    };
    let mut next = state.clone();
    next.conditions
        .apply_forced_self_damage_schedule(&definition, &facts)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    next.advance_batch_revision()?;
    Ok(next)
}

/// Removes a running poison; None when there is none.
pub fn stage_item_poison_cure(
    state: &PlayerSpellState,
) -> Result<Option<PlayerSpellState>, SpellCastDisposition> {
    if state.health == 0 {
        return rejected();
    }
    let mut next = state.clone();
    if !remove_condition(&mut next, "poison")? {
        return Ok(None);
    }
    next.advance_batch_revision()?;
    Ok(Some(next))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::expect_used,
        reason = "fixed valid player state is a required test fixture"
    )]
    use super::*;
    fn player() -> PlayerSpellState {
        PlayerSpellState::new(
            super::super::super::cast::CharacterCastFacts {
                vocation: crate::spell::Vocation::Knight,
                level: 100,
                magic_level: 10,
                max_health: 1000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .expect("player")
    }
    #[test]
    fn quest_disguise_has_no_timer_is_idempotent_and_clears_its_own_condition() {
        let original = player();
        let disguised = stage_quest_disguise(&original, Some(1160), 1)
            .expect("disguise")
            .expect("changed");
        assert_eq!(disguised.conditions.outfit_at(u64::MAX - 1), Some(1160));
        assert_eq!(disguised.revision(), original.revision() + 1);
        assert!(
            stage_quest_disguise(&disguised, Some(1160), 2)
                .expect("same")
                .is_none()
        );
        let bat = stage_quest_disguise_for(&original, Some(307), Some(120_000), 1)
            .expect("stage timed bat disguise")
            .expect("new disguise");
        assert_eq!(bat.conditions.outfit_at(120_000_999), Some(307));
        assert_eq!(bat.conditions.outfit_at(120_001_000), None);
        let renewed = stage_quest_disguise_for(&bat, Some(307), Some(120_000), 120_000)
            .expect("renew active bat disguise")
            .expect("new deadline");
        assert_eq!(renewed.conditions.outfit_at(239_999_999), Some(307));
        assert_eq!(renewed.conditions.outfit_at(240_000_000), None);
        let clear = stage_quest_disguise(&disguised, None, 2)
            .expect("clear")
            .expect("changed");
        assert_eq!(clear.conditions.outfit_at(2000), None);
        assert_eq!(clear.revision(), disguised.revision() + 1);
        assert!(
            stage_quest_disguise(&clear, None, 3)
                .expect("same")
                .is_none()
        );
        assert!(stage_quest_disguise(&original, Some(0), 1).is_err());
    }

    #[test]
    fn inactive_quest_disguise_preserves_an_unrelated_costume() {
        let current = stage_item_costume(&player(), 924, 3_000_000, 1).expect("costume");
        assert!(
            stage_quest_disguise(&current, None, 2)
                .expect("unrelated")
                .is_none()
        );
        assert_eq!(current.conditions.outfit_at(2000), Some(924));
    }

    #[test]
    fn a_costume_ends_before_its_deadline_when_it_is_taken_off() {
        let state = player();
        assert!(stage_outfit_end(&state).expect("no look").is_none());
        let costume = stage_item_costume(&state, 19, 120_000, 1).expect("costume");
        let own = stage_outfit_end(&costume).expect("look").expect("changed");
        assert_eq!(own.conditions.outfit_at(2000), None);
        assert_eq!(own.revision(), costume.revision() + 1);
    }

    #[test]
    fn costume_expires_at_the_original_fifty_minute_deadline() {
        let state = player();
        let next = stage_item_costume(&state, 924, 3_000_000, 1).expect("costume");
        assert_eq!(next.conditions.outfit_at(1000), Some(924));
        assert_eq!(next.conditions.outfit_at(3_000_001_000), None);
        assert_eq!(next.revision(), state.revision() + 1);
        assert!(stage_item_costume(&state, 0, 1, 0).is_err());
        assert!(stage_item_costume(&state, 924, 0, 0).is_err());
    }
    #[test]
    fn timed_outfit_projects_source_colours_until_the_deadline() {
        let selection = oteryn_gameplay_domain::domain::appearance::AppearanceSelection {
            outfit_key: "oteryn:outfit.source.canary.look137".into(),
            colours: [113, 120, 114, 132],
            addons: 0,
            mount_key: None,
        };
        let next = stage_timed_outfit(&player(), 137, 20_000, 1, Some(selection.clone()))
            .expect("coloured costume");
        assert_eq!(next.conditions.outfit_at(20_000_999), Some(137));
        assert_eq!(next.conditions.appearance_at(20_000_999), Some(&selection));
        assert_eq!(next.conditions.appearance_at(20_001_000), None);
        assert_eq!(next.conditions.outfit_at(20_001_000), None);
    }

    #[test]
    fn a_claw_curse_waits_and_a_cure_ends_only_poison() {
        use oteryn_gameplay_domain::domain::condition::DotElement;
        let state = player();
        let cursed = stage_item_curse(&state, [7; 16], 5_000_000).expect("curse");
        assert_eq!(cursed.health, state.health, "the curse is delayed");
        assert_eq!(cursed.revision(), state.revision() + 1);
        assert!(cursed.conditions.instances().iter().any(|instance| {
            instance.definition().condition_type()
                == ConditionType::DamageOverTime(DotElement::Cursed)
        }));
        assert!(
            stage_item_poison_cure(&cursed)
                .expect("no poison")
                .is_none()
        );
        let mut dead = state;
        dead.health = 0;
        assert!(stage_item_curse(&dead, [7; 16], 0).is_err());
        assert!(stage_item_poison_cure(&dead).is_err());
    }

    #[test]
    fn rocket_health_loss_retains_lethal_floor_and_clears_lifecycle_conditions() {
        let mut state = player();
        state.health = 7;
        let (next, damage) = stage_item_health_loss(&state, 10, 0).expect("source health loss");
        assert_eq!(damage.health_after, 0);
        assert_eq!(next.health, 0);
        assert_eq!(next.revision(), state.revision() + 1);
        assert!(stage_item_health_loss(&next, 10, 0).is_err());
    }
}
