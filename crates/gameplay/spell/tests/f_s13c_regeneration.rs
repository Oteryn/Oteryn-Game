use oteryn_gameplay_spell::spell::{
    Vocation,
    actor_conditions::{apply_effect, stage_source_owner_cycle},
    cast::{CharacterCastFacts, PlayerSpellState},
    executable_catalog::{DependencyProfile, EffectProfile},
};
use oteryn_simulation_determinism::SemanticTimeMicros;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn effect(json: &str) -> Result<EffectProfile, Box<dyn std::error::Error>> {
    serde_json::from_str::<DependencyProfile>(json)?
        .effects
        .into_iter()
        .next()
        .ok_or_else(|| "missing party condition profile".into())
}

fn advance(member: &mut PlayerSpellState, control: &mut PlayerSpellState, ms: u64) -> TestResult {
    for state in [member, control] {
        advance_one(state, ms)?;
    }
    Ok(())
}

fn advance_one(state: &mut PlayerSpellState, ms: u64) -> TestResult {
    if let Some(cycle) = stage_source_owner_cycle(
        state,
        SemanticTimeMicros::from_micros(ms * 1_000),
        Some(Default::default()),
        None,
    )
    .map_err(|error| format!("condition owner turn at {ms}: {error:?}"))?
    {
        assert!(cycle.combat_ticks.is_empty());
        *state = cycle.next;
    }
    Ok(())
}

fn shielding(state: &PlayerSpellState, ms: u64) -> Result<u32, Box<dyn std::error::Error>> {
    state
        .owned_skill_adjustments(ms * 1_000)
        .map_err(|error| format!("shielding at {ms}: {error:?}"))?
        .adjust_shielding(40)
        .ok_or_else(|| "shielding overflow".into())
}

#[test]
fn f_s13c_heal_party_recast_preserves_tick_phase_and_expires_after_overlapping_protection()
-> TestResult {
    // Current Tibia values pinned in the R21 Heal Party and Protect Party manifests at :452.
    // https://www.tibiawiki.com.br/wiki/Heal_Party
    // https://www.tibiawiki.com.br/wiki/Protect_Party
    // Crystal 201189f8 src/creatures/combat/condition.cpp:436-447,1287-1298 preserves the
    // elapsed regeneration counters on refresh.
    let heal = effect(include_str!(
        "../../../../docs/reference/spells/r21-local-candidate/bundles/instant-heal_party/dependencies.json"
    ))?;
    let protect = effect(include_str!(
        "../../../../docs/reference/spells/r21-local-candidate/bundles/instant-protect_party/dependencies.json"
    ))?;
    let mut member = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: Vocation::Knight,
            level: 100,
            magic_level: 10,
            max_health: 2_000,
            max_mana: 500,
            max_soul: 100,
        },
        0,
        0,
    )
    .ok_or("party member")?;
    member.restore_saved_vitals(100, 100);
    // Both owner turns also advance innate regeneration. Compare the spell's
    // exact contribution against a member with the same initial vitals.
    let mut control = member.clone();
    apply_effect(&mut member, &heal, 0).map_err(|error| format!("Heal Party: {error:?}"))?;
    apply_effect(&mut member, &protect, 0).map_err(|error| format!("Protect Party: {error:?}"))?;
    advance(&mut member, &mut control, 1_999)?;
    assert_eq!(member.vitals().health - control.vitals().health, 0);
    advance(&mut member, &mut control, 2_000)?;
    assert_eq!(member.vitals().health - control.vitals().health, 20);

    apply_effect(&mut member, &heal, 2_500).map_err(|error| format!("recast: {error:?}"))?;
    assert_eq!(member.owned_conditions().instances().len(), 2);
    advance(&mut member, &mut control, 3_999)?;
    assert_eq!(member.vitals().health - control.vitals().health, 20);
    advance(&mut member, &mut control, 4_000)?;
    assert_eq!(member.vitals().health - control.vitals().health, 40);
    assert_eq!(shielding(&member, 4_000)?, 43);
    for ms in (6_000..=120_000).step_by(2_000) {
        advance(&mut member, &mut control, ms)?;
    }
    assert_eq!(member.vitals().health - control.vitals().health, 1_200);
    assert_eq!(shielding(&member, 120_000)?, 40);
    let [remaining] = member.owned_conditions().instances() else {
        return Err("expected only refreshed Heal Party at original expiry".into());
    };
    assert_eq!(remaining.definition().key(), heal.identity.key);
    assert_eq!(remaining.remaining_duration_ms(120_000_000), Some(2_500));
    advance(&mut member, &mut control, 122_000)?;
    assert_eq!(member.vitals().health - control.vitals().health, 1_220);
    advance(&mut member, &mut control, 122_500)?;
    assert!(member.owned_conditions().instances().is_empty());
    advance(&mut member, &mut control, 124_000)?;
    assert_eq!(member.vitals().health - control.vitals().health, 1_220);
    assert_eq!(member.vitals().mana, control.vitals().mana);
    Ok(())
}
