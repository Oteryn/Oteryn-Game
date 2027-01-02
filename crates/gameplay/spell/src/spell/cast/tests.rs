#![allow(clippy::expect_used)]

use std::num::NonZeroU32;

use oteryn_protocol_oteryn::actor_spell::{SpellTargetPosition, encode_actor_vitals};
use serde_json::Value;

use super::*;
use crate::ability::AbilityOccurrence;
use crate::ability::RevisionSet;
use crate::spell::{CastRejection, CasterState, ResolvedEffect};
use crate::spell::{CasterPremium, OperationalCastFacts};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_simulation_determinism::SemanticTimeMicros;

const CASTER: &str = "actor:caster";

#[test]
fn actual_named_healing_failure_starts_cooldowns_without_resources_or_harmony() {
    use sha2::{Digest, Sha256};
    let bytes = include_bytes!(
        "../../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
    );
    let digest = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let catalog =
        crate::spell::executable_catalog::compile(bytes, &digest).expect("actual source catalog");
    for name in ["Heal Friend", "Nature's Embrace", "Restore Balance"] {
        let spell = catalog
            .entries
            .iter()
            .find(|e| e.header.name == name)
            .expect(name)
            .definition
            .clone()
            .expect("qualified source spell");
        let vocation = if name == "Restore Balance" {
            Vocation::Monk
        } else {
            Vocation::Druid
        };
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation,
                level: 400,
                magic_level: 100,
                max_mana: 1000,
                ..druid(400)
            },
            if vocation == Vocation::Monk { 3 } else { 0 },
            0,
        )
        .expect("owner state");
        state
            .apply_owner_premium_transition(true, Some(200_000_000))
            .expect("current premium");
        state.make_playable(at(0)).expect("initialized owner");
        let source_book = SpellBook::canonical(vec![spell.clone()]).expect("source book");
        let caster = state.caster(
            state
                .owned_harmony_multiplier(&spell)
                .expect("qualified multiplier"),
        );
        for _source_failure in ["offline", "ambiguous", "staff_hidden"] {
            let paid =
                prepare_named_player_failure_owner_cast_with_caster(&state, &spell, at(1), &caster)
                    .expect("source failed name");
            assert_eq!(
                (paid.next.health, paid.next.mana, paid.next.soul),
                (state.health, state.mana, state.soul)
            );
            assert_eq!(
                paid.next.monk_save_values(at(1)),
                state.monk_save_values(at(1))
            );
            assert_eq!((paid.anchor.paid_mana, paid.anchor.paid_soul), (0, 0));
            assert_eq!(paid.next.revision, state.revision + 1);
            let current_caster = paid.next.caster(
                paid.next
                    .owned_harmony_multiplier(&spell)
                    .expect("current multiplier"),
            );
            assert_eq!(
                prepare_named_player_failure_owner_cast_with_caster(
                    &paid.next,
                    &spell,
                    at(2),
                    &current_caster
                )
                .err(),
                Some(SpellCastDisposition::CoolingDown)
            );
            let operational = OperationalCastFacts {
                caster_position: TilePosition {
                    x: 0,
                    y: 0,
                    floor: 0,
                },
                target_position: Some(TilePosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                }),
                target: Some(super::super::target::CastTarget {
                    caster: 1,
                    creature: 2,
                    actor: "test:other-player".into(),
                    master: None,
                }),
                line_of_sight_clear: Some(true),
                direction_available: true,
                wheel_unlocked: None,
                in_protection_zone: false,
                target_tile_solid: Some(false),
                target_tile_creature: Some(true),
            };
            let mut draws = 0;
            let successful_target = prepare_ordinary_owner_cast_with_caster(
                &source_book,
                &paid.next,
                &spell,
                &operational,
                at(2),
                &current_caster,
                None,
                None,
                &mut |minimum, _| {
                    draws += 1;
                    minimum
                },
            );
            assert_eq!(
                successful_target.err(),
                Some(SpellCastDisposition::CoolingDown)
            );
            assert_eq!(draws, 0);
            assert!(
                prepare_named_player_failure_owner_cast_with_caster(
                    &paid.next,
                    &spell,
                    at(61_001),
                    &current_caster
                )
                .is_ok()
            );
        }
        let mut substituted = caster.clone();
        substituted.level += 1;
        assert!(
            prepare_named_player_failure_owner_cast_with_caster(
                &state,
                &spell,
                at(1),
                &substituted
            )
            .is_err()
        );
        let mut knight = state.clone();
        knight.facts.vocation = Vocation::Knight;
        let wrong_vocation =
            knight.caster(knight.owned_harmony_multiplier(&spell).expect("multiplier"));
        let mut not_premium = caster.clone();
        not_premium.premium = CasterPremium::NotCurrent;
        for (owner, refused) in [(&knight, &wrong_vocation), (&state, &not_premium)] {
            assert_eq!(
                prepare_named_player_failure_owner_cast_with_caster(owner, &spell, at(1), refused)
                    .err(),
                Some(SpellCastDisposition::NotAvailable)
            );
        }
        let mut unavailable = state.clone();
        unavailable.mana = 0;
        let caster = unavailable.caster(
            unavailable
                .owned_harmony_multiplier(&spell)
                .expect("multiplier"),
        );
        assert_eq!(
            prepare_named_player_failure_owner_cast_with_caster(
                &unavailable,
                &spell,
                at(1),
                &caster
            )
            .err(),
            Some(SpellCastDisposition::NotEnoughMana)
        );
        assert_eq!(unavailable.mana, 0);
    }
}

#[test]
fn premium_grant_renewal_and_expiry_keep_soul_without_refilling() {
    let mut state = PlayerSpellState::new(druid(8), 0, 0).expect("state");
    state.soul = 75;
    assert!(
        state
            .apply_owner_promotion_transition(true, true, Some(100))
            .expect("grant")
    );
    assert_eq!(
        (state.soul, state.facts.max_soul, state.revision()),
        (75, 200, 2)
    );
    assert!(
        !state
            .apply_owner_promotion_transition(true, true, Some(150))
            .expect("renewal")
    );
    assert!(!state.expire_owner_premium(149).expect("before expiry"));
    state.soul = 180;
    assert!(state.expire_owner_premium(150).expect("expiry"));
    assert_eq!(
        (state.soul, state.facts.max_soul, state.revision()),
        (180, 100, 3)
    );
    assert!(!state.expire_owner_premium(151).expect("already expired"));
    assert!(
        state
            .apply_owner_promotion_transition(true, true, Some(200))
            .expect("new grant")
    );
    assert_eq!(state.soul, 180);
}

#[test]
fn non_promoted_premium_keeps_the_base_soul_maximum() {
    let mut state = PlayerSpellState::new(druid(8), 0, 0).expect("state");
    state
        .apply_owner_premium_transition(true, Some(100))
        .expect("grant");
    assert_eq!(state.character_facts().max_soul, 100);
}

// This qualifies the pure actor-owned transition, not a commercial entitlement issuer.
#[test]
fn premium_revocation_expiry_and_regrant_obey_the_same_soul_limits() {
    for initial in [0, 75, 100] {
        for revoke_explicitly in [false, true] {
            let mut state = PlayerSpellState::new(druid(8), 0, 0).expect("state");
            state.soul = initial;
            state
                .apply_owner_promotion_transition(true, true, Some(100))
                .expect("grant");
            assert_eq!((state.soul, state.facts.max_soul), (initial, 200));
            // The actor has accumulated soul while Premium was genuinely current.
            state.soul = 180;
            let changed = if revoke_explicitly {
                state
                    .apply_owner_premium_transition(false, None)
                    .expect("revoke")
            } else {
                assert!(!state.expire_owner_premium(99).expect("before expiry"));
                state.expire_owner_premium(100).expect("expiry")
            };
            assert!(changed);
            assert_eq!((state.soul, state.facts.max_soul), (180, 100));
            let revision = state.revision();
            assert!(
                !state
                    .apply_owner_premium_transition(false, None)
                    .expect("repeat revoke")
            );
            assert_eq!(state.revision(), revision);
            state
                .apply_owner_promotion_transition(true, true, Some(200))
                .expect("regrant");
            assert_eq!((state.soul, state.facts.max_soul), (180, 200));
            assert!(!state.expire_owner_premium(199).expect("current"));
            assert!(state.expire_owner_premium(200).expect("second expiry"));
            assert_eq!((state.soul, state.facts.max_soul), (180, 100));
        }
    }
}

#[test]
fn premium_transition_refuses_incomplete_evidence_and_revision_overflow_atomically() {
    let mut state = PlayerSpellState::new(druid(8), 0, 0).expect("state");
    let before = state.clone();
    assert!(state.apply_owner_premium_transition(true, None).is_err());
    assert_eq!(state, before);
    state.revision = u64::MAX;
    let before = state.clone();
    assert!(
        state
            .apply_owner_premium_transition(true, Some(100))
            .is_err()
    );
    assert_eq!(state, before);
}

fn druid(level: u32) -> CharacterCastFacts {
    CharacterCastFacts {
        vocation: Vocation::Druid,
        level,
        magic_level: 0,
        max_health: 185,
        max_mana: 90,
        max_soul: 100,
    }
}

fn index(spell: u32) -> NonZeroU32 {
    NonZeroU32::new(spell).expect("1-based")
}

fn intent(spell: u32, target: SpellTarget) -> SpellCastIntent {
    SpellCastIntent {
        spell: index(spell),
        target,
        aim_at_target: false,
    }
}

fn at(millis: u64) -> SemanticTimeMicros {
    SemanticTimeMicros::from_micros(millis * 1000)
}

/// Cast with the highest draw of each formula; `draws` records every `(minimum, maximum)`.
fn run(
    book: &SpellBook,
    state: &PlayerSpellState,
    intent: &SpellCastIntent,
    now: SemanticTimeMicros,
    draws: &mut Vec<(i64, i64)>,
) -> Result<PlayerSpellState, SpellCastDisposition> {
    let revisions = RevisionSet::new(
        "ruleset:r1",
        "content:r1",
        "world:r1",
        "formula:r1",
        "simulation:r1",
    )
    .expect("revisions");
    let mut draw = |minimum: i64, maximum: i64| {
        draws.push((minimum, maximum));
        maximum
    };
    cast(
        book,
        state,
        intent,
        CastContext {
            caster: CASTER,
            owner_scope: "channel-owner",
            occurrence: AbilityOccurrence::new("spell-cast:1", revisions).expect("occurrence"),
            now,
            draw: &mut draw,
        },
    )
}

fn wounded(facts: CharacterCastFacts, health: u32) -> PlayerSpellState {
    PlayerSpellState {
        health,
        ..PlayerSpellState::new(facts, 0, 0).expect("state")
    }
}

#[test]
fn v1_book_holds_the_self_casts_in_canonical_key_order() {
    let book = v1_spell_book().expect("V1 book");
    let keys: Vec<&str> = (1..=4)
        .map(|spell| book.indexed(index(spell)).expect("indexed").key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "candidate:spell/cure_poison",
            "candidate:spell/intense_healing",
            "candidate:spell/light_healing",
            "candidate:spell/magic_patch",
        ]
    );
    assert!(book.indexed(index(5)).is_none());
    assert!(book.indexed(index(u32::MAX)).is_none());
}

#[test]
fn a_new_actor_starts_at_its_maxima_within_the_wire_bounds() {
    let state = PlayerSpellState::new(druid(8), 0, 0).expect("state");
    assert_eq!(state.revision(), 1);
    let vitals = state.vitals();
    assert_eq!(
        (vitals.health, vitals.mana, vitals.soul),
        (185, 90, 100),
        "a new runtime actor starts at its maxima"
    );
    assert_eq!((vitals.harmony, vitals.serene), (0, false));
    assert!(encode_actor_vitals(&vitals).is_ok());
    for facts in [
        CharacterCastFacts {
            max_health: MAX_VITAL_POOL + 1,
            ..druid(8)
        },
        CharacterCastFacts {
            max_mana: MAX_VITAL_POOL + 1,
            ..druid(8)
        },
        CharacterCastFacts {
            max_soul: MAX_SOUL + 1,
            ..druid(8)
        },
    ] {
        assert_eq!(PlayerSpellState::new(facts, 0, 0), None);
    }
}

#[test]
fn a_cast_heals_and_pays_mana_and_cooldowns_in_one_successor_state() {
    let book = v1_spell_book().expect("V1 book");
    let state = wounded(druid(8), 100);
    let mut draws = Vec::new();
    let next = run(
        &book,
        &state,
        &intent(3, SpellTarget::None),
        at(0),
        &mut draws,
    )
    .expect("exura");
    let (_, maximum) = draws[0];
    assert!(maximum > 0);
    assert_eq!(next.health, 100 + u32::try_from(maximum).expect("heal"));
    assert_eq!(next.mana, 70, "light healing costs 20 mana");
    assert_eq!(next.soul, 100);
    assert_eq!(next.revision(), 2);
    assert_eq!(
        next.cooldowns
            .spell_ready_at("candidate:spell/light_healing"),
        Some(at(1000))
    );
    assert_eq!(next.cooldowns.group_ready_at("healing"), Some(at(1000)));
    // The source state is untouched: the owner commits `next` or nothing.
    assert_eq!(state.mana, 90);
    assert_eq!(state.revision(), 1);
}

#[test]
fn rune_exhaust_commits_group_deadlines_and_only_paralyse_has_an_individual_deadline() {
    let catalog: Value = serde_json::from_str(include_str!(
        "../../../../../../content/abilities/definitions/player-spells.json"
    ))
    .expect("registered spell catalogue");
    let state = PlayerSpellState::new(
        CharacterCastFacts {
            magic_level: 50,
            max_mana: 5000,
            ..druid(100)
        },
        0,
        0,
    )
    .expect("caster");
    let position = TilePosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let operational = OperationalCastFacts {
        caster_position: position,
        target_position: Some(TilePosition { x: 1, ..position }),
        target: Some(crate::spell::CastTarget {
            caster: 1,
            creature: 2,
            actor: "test:target".into(),
            master: None,
        }),
        line_of_sight_clear: Some(true),
        direction_available: true,
        wheel_unlocked: None,
        in_protection_zone: false,
        target_tile_solid: Some(false),
        target_tile_creature: Some(true),
    };
    for (key, expected_individual) in [
        ("candidate:spell/rune/sudden_death_rune", None),
        ("candidate:spell/rune/paralyze_rune", Some(at(6000))),
    ] {
        let entry = catalog["bundles"]
            .as_array()
            .expect("bundles")
            .iter()
            .find(|entry| entry["bundle"]["spell"]["identity"]["key"] == key)
            .expect(key);
        let spell = spell_from_bundle(&entry["bundle"], &entry["dependencies"]).expect(key);
        let book = SpellBook::canonical(vec![spell.clone()]).expect("source book");
        let prepare = |state: &PlayerSpellState, now| {
            prepare_ordinary_owner_cast_with_caster(
                &book,
                state,
                &spell,
                &operational,
                now,
                &state.caster(crate::spell::harmony::HarmonyMultiplier::ONE),
                None,
                None,
                &mut |minimum, _| minimum,
            )
        };
        let paid = prepare(&state, at(0)).expect(key);
        let group = &spell.groups[0].key;
        assert_eq!(
            paid.next.cooldowns.group_ready_at(group),
            Some(at(2000)),
            "{key}"
        );
        assert_eq!(
            paid.next.cooldowns.spell_ready_at(key),
            expected_individual,
            "{key}"
        );
        assert_eq!(
            paid.anchor.cooldown_deadlines,
            paid.next.cooldowns.canonical_deadlines()
        );
        assert_eq!(
            prepare(&paid.next, at(1999)).err(),
            Some(SpellCastDisposition::CoolingDown),
            "{key}"
        );
        if let Some(ready) = expected_individual {
            assert_eq!(
                prepare(&paid.next, at(2000)).err(),
                Some(SpellCastDisposition::CoolingDown)
            );
            assert!(prepare(&paid.next, ready).is_ok(), "{key}");
        } else {
            let mut previous = paid.next;
            previous.cooldowns.spells.insert(key.into(), at(6000));
            let replayed = prepare(&previous, at(2000)).expect("group deadline is sufficient");
            assert_eq!(replayed.next.cooldowns.spell_ready_at(key), None);
        }
    }
}

#[test]
fn a_heal_never_rises_above_the_maximum_and_a_full_caster_still_pays() {
    let book = v1_spell_book().expect("V1 book");
    let state = wounded(druid(8), 184);
    let next = run(
        &book,
        &state,
        &intent(3, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("exura");
    assert_eq!(next.health, 185);
    assert_eq!(next.mana, 70);
}

#[test]
fn cooldowns_reject_until_ready_and_a_rejection_changes_nothing() {
    let book = v1_spell_book().expect("V1 book");
    let state = wounded(druid(20), 50);
    let first = run(
        &book,
        &state,
        &intent(3, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("exura");
    // The shared healing group blocks another heal too.
    for spell in [2, 3] {
        assert_eq!(
            run(
                &book,
                &first,
                &intent(spell, SpellTarget::None),
                at(999),
                &mut Vec::new()
            ),
            Err(SpellCastDisposition::CoolingDown)
        );
    }
    let second = run(
        &book,
        &first,
        &intent(3, SpellTarget::None),
        at(1000),
        &mut Vec::new(),
    )
    .expect("ready again");
    assert_eq!(second.mana, first.mana - 20);
    assert_eq!(second.revision(), 3);
}

#[test]
fn a_premium_spell_needs_a_current_caster_and_the_wheel_exception_stays_closed() {
    let book = v1_spell_book().expect("V1 book");
    let mut spell = book.spells[0].clone();
    spell.premium = true;
    let premium_book = SpellBook::canonical(vec![spell]).expect("premium book");
    let free = wounded(druid(100), 50);
    assert_eq!(
        run(
            &premium_book,
            &free,
            &intent(1, SpellTarget::None),
            at(0),
            &mut Vec::new()
        ),
        Err(SpellCastDisposition::NotAvailable)
    );
    let mut current = free.clone();
    current
        .apply_owner_premium_transition(true, Some(200_000_000))
        .expect("current premium");
    let cast = run(
        &premium_book,
        &current,
        &intent(1, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("a current caster casts");
    assert!(cast.mana < current.mana);

    // WHEEL0-PS-1 is deferred to W-1: a `wheel_unlock` Premium spell is refused under
    // `NotActivated` too, and a spell that is not Premium needs no status.
    let bytes = include_bytes!(
        "../../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
    );
    let digest = <sha2::Sha256 as sha2::Digest>::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let catalog = crate::spell::executable_catalog::compile(bytes, &digest).expect("catalog");
    let wheel = catalog
        .entries
        .iter()
        .find(|e| e.header.requirements.wheel_unlock == Some(true))
        .and_then(|e| e.definition.as_ref().ok())
        .expect("a wheel_unlock spell");
    assert!(wheel.premium);
    assert!(CasterPremium::Current.admits(wheel));
    assert!(!CasterPremium::NotCurrent.admits(wheel));
    assert!(!CasterPremium::NotActivated.admits(wheel));
    let free_spell = &book.spells[0];
    assert!(!free_spell.premium);
    for status in [
        CasterPremium::Current,
        CasterPremium::NotCurrent,
        CasterPremium::NotActivated,
    ] {
        assert!(status.admits(free_spell));
    }
}

#[test]
fn caster_checks_map_to_their_dispositions() {
    let book = v1_spell_book().expect("V1 book");
    let none = SpellTarget::None;
    let cases = [
        // Level 8 is below exura gran's 20.
        (wounded(druid(8), 50), 2, SpellCastDisposition::LevelTooLow),
        (
            PlayerSpellState {
                mana: 19,
                ..wounded(druid(8), 50)
            },
            3,
            SpellCastDisposition::NotEnoughMana,
        ),
        (
            wounded(
                CharacterCastFacts {
                    vocation: Vocation::Knight,
                    ..druid(8)
                },
                50,
            ),
            3,
            SpellCastDisposition::NotAvailable,
        ),
    ];
    for (state, spell, expected) in cases {
        assert_eq!(
            run(&book, &state, &intent(spell, none), at(0), &mut Vec::new()),
            Err(expected)
        );
    }
}

#[test]
fn unknown_index_and_position_intent_are_rejected_and_attack_target_casts_on_self() {
    let book = v1_spell_book().expect("V1 book");
    let state = wounded(druid(8), 50);
    assert_eq!(
        run(
            &book,
            &state,
            &intent(7, SpellTarget::None),
            at(0),
            &mut Vec::new()
        ),
        Err(SpellCastDisposition::Rejected)
    );
    let position = SpellTarget::Position(SpellTargetPosition {
        x: 0,
        y: 0,
        floor: 0,
    });
    assert_eq!(
        run(&book, &state, &intent(3, position), at(0), &mut Vec::new()),
        Err(SpellCastDisposition::Rejected)
    );
    // No attack target is held, so a self heal cast "at target" heals the caster.
    let aimed = SpellCastIntent {
        aim_at_target: true,
        ..intent(3, SpellTarget::AttackTarget)
    };
    let next = run(&book, &state, &aimed, at(0), &mut Vec::new()).expect("exura");
    assert!(next.health > 50);
}

#[test]
fn condition_removal_is_satisfied_for_a_caster_without_conditions() {
    let book = v1_spell_book().expect("V1 book");
    let state = wounded(druid(10), 50);
    let next = run(
        &book,
        &state,
        &intent(1, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("exana pox");
    assert_eq!(next.health, 50);
    assert_eq!(next.mana, 60, "cure poison costs 30 mana");
    assert_eq!(
        next.cooldowns.spell_ready_at("candidate:spell/cure_poison"),
        Some(at(6000))
    );
}

#[test]
fn every_core_rejection_maps_to_the_section_3_disposition() {
    use SpellCastDisposition as D;
    let ready_at = at(1);
    let cases = [
        (
            CastRejection::GroupCooling {
                group: "healing".into(),
                ready_at,
            },
            D::CoolingDown,
        ),
        (CastRejection::SpellCooling { ready_at }, D::CoolingDown),
        (CastRejection::LevelTooLow { required: 1 }, D::LevelTooLow),
        (
            CastRejection::MagicLevelTooLow { required: 1 },
            D::MagicLevelTooLow,
        ),
        (
            CastRejection::NotEnoughMana { required: 1 },
            D::NotEnoughMana,
        ),
        (
            CastRejection::NotEnoughSoul { required: 1 },
            D::NotEnoughSoul,
        ),
        (CastRejection::NotLearned, D::NotAvailable),
        (CastRejection::VocationCannotUse, D::NotAvailable),
        (CastRejection::PremiumRequired, D::NotAvailable),
        (CastRejection::TargetRequired, D::TargetRequired),
        (CastRejection::TargetNotAllowed, D::TargetIllegal),
        (CastRejection::TimeOverflow, D::Rejected),
        (
            CastRejection::Formula(super::super::FormulaError::DivisionByZero),
            D::Rejected,
        ),
        (CastRejection::WeaponRequired, D::Rejected),
        (CastRejection::NoChainTarget, D::Rejected),
    ];
    for (rejection, expected) in cases {
        assert_eq!(disposition(&rejection), expected, "{rejection:?}");
    }
}

#[test]
fn magic_patch_casts_and_shares_the_healing_group() {
    let book = v1_spell_book().expect("V1 book");
    let state = wounded(druid(8), 50);
    let next = run(
        &book,
        &state,
        &intent(4, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("exura infir");
    assert!(next.health > 50);
    assert_eq!(next.mana, state.mana - 6, "magic patch costs 6 mana");
    assert_eq!(
        next.cooldowns.spell_ready_at("candidate:spell/magic_patch"),
        Some(at(1000))
    );
    assert_eq!(next.cooldowns.group_ready_at("healing"), Some(at(1000)));
    // The shared healing group blocks another healing spell inside the window.
    assert_eq!(
        run(
            &book,
            &next,
            &intent(3, SpellTarget::None),
            at(1),
            &mut Vec::new()
        ),
        Err(SpellCastDisposition::CoolingDown)
    );
}

#[test]
fn a_book_that_does_not_load_fails_closed_and_nothing_is_skipped() {
    let good = V1_BUNDLES[0];
    let book = book_from_bundles(&V1_BUNDLES).expect("book");
    assert!(book.indexed(index(4)).is_some() && book.indexed(index(5)).is_none());
    // Unparseable spell, unparseable dependencies, and a bundle that parses but is no spell.
    assert!(book_from_bundles(&[("not json", good.1)]).is_err());
    assert!(book_from_bundles(&[(good.0, "not json")]).is_err());
    assert!(book_from_bundles(&[("{}", "{}")]).is_err());
    // One bad bundle among good ones refuses the whole book: no index shifts silently.
    assert!(book_from_bundles(&[good, ("{}", "{}"), V1_BUNDLES[1]]).is_err());
    // A duplicated spell (two bundles, one key) is refused by the book itself.
    assert!(book_from_bundles(&[good, good]).is_err());
}

fn monk(level: u32) -> CharacterCastFacts {
    CharacterCastFacts {
        vocation: Vocation::Monk,
        level,
        magic_level: 0,
        max_health: 185,
        max_mana: 90,
        max_soul: 100,
    }
}

/// `exura` authored for monks with the Harmony `role`. It is the one self cast V1 commits, so it
/// shows the §8.2 PRIMARY COMMIT without a damage owner.
fn monk_book(role: &str) -> SpellBook {
    let (spell, dependencies) = V1_BUNDLES[2];
    let mut spell: Value = serde_json::from_str(spell).expect("spell");
    spell["spell"]["harmony_role"] = Value::String(role.into());
    spell["spell"]["requirements"]["vocations"] = serde_json::json!(["monk", "exalted_monk"]);
    let dependencies: Value = serde_json::from_str(dependencies).expect("dependencies");
    SpellBook::canonical(vec![
        spell_from_bundle(&spell, &dependencies).expect("monk spell"),
    ])
    .expect("book")
}

fn playable_monk(harmony: u8) -> PlayerSpellState {
    let mut state = PlayerSpellState::new(monk(20), harmony, 0).expect("monk");
    state.make_playable(at(0)).expect("initialized");
    state
}

#[test]
fn a_monk_accepts_no_cast_before_its_initialization_evaluation() {
    let book = monk_book("builder");
    let mut state = PlayerSpellState::new(monk(20), 0, 0).expect("monk");
    // Loaded but not yet evaluated: not Serene, and no command is accepted.
    assert_eq!((state.vitals().harmony, state.vitals().serene), (0, false));
    assert_eq!(
        run(
            &book,
            &state,
            &intent(1, SpellTarget::None),
            at(0),
            &mut Vec::new()
        ),
        Err(SpellCastDisposition::Rejected)
    );
    // A solo monk is Serene from the initialization evaluation, with no periodic step run.
    state.make_playable(at(0)).expect("initialized");
    assert_eq!((state.vitals().harmony, state.vitals().serene), (0, true));
    let next = run(
        &book,
        &state,
        &intent(1, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("builder cast");
    assert_eq!((next.vitals().harmony, next.revision()), (1, 2));
    // Detached (the session left the actor): commands wait for the next initialization.
    let mut detached = next.clone();
    detached.detach();
    assert_eq!(
        run(
            &book,
            &detached,
            &intent(1, SpellTarget::None),
            at(2000),
            &mut Vec::new()
        ),
        Err(SpellCastDisposition::Rejected)
    );
    detached.make_playable(at(2000)).expect("reinitialized");
    assert_eq!(
        detached.vitals().harmony,
        1,
        "Harmony is kept across a detach"
    );
    assert!(
        run(
            &book,
            &detached,
            &intent(1, SpellTarget::None),
            at(2000),
            &mut Vec::new()
        )
        .is_ok()
    );
}

#[test]
fn a_builder_adds_one_harmony_up_to_five_and_a_failed_cast_keeps_it() {
    let book = monk_book("builder");
    let state = playable_monk(4);
    let full = run(
        &book,
        &state,
        &intent(1, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("builder cast");
    assert_eq!(full.vitals().harmony, 5);
    assert_eq!(full.mana, 70, "mana is paid in the same value");
    // A rejected cast (cooling down) changes nothing, Harmony included.
    assert_eq!(
        run(
            &book,
            &full,
            &intent(1, SpellTarget::None),
            at(500),
            &mut Vec::new()
        ),
        Err(SpellCastDisposition::CoolingDown)
    );
    let capped = run(
        &book,
        &full,
        &intent(1, SpellTarget::None),
        at(1000),
        &mut Vec::new(),
    )
    .expect("builder cast");
    assert_eq!(capped.vitals().harmony, 5, "nothing is gained at 5");
    assert_eq!(state.vitals().harmony, 4, "the source state is untouched");
}

#[test]
fn a_spender_empties_harmony_at_primary_commit() {
    let book = monk_book("spender");
    let state = playable_monk(3);
    let next = run(
        &book,
        &state,
        &intent(1, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("spender cast");
    assert_eq!(next.vitals().harmony, 0);
    assert_eq!(next.revision(), 2);
    assert!(encode_actor_vitals(&next.vitals()).is_ok());
    // A monk's cast of a spell without a role (plain `exura`) leaves Harmony alone.
    let plain = run(
        &v1_spell_book().expect("V1 book"),
        &state,
        &intent(3, SpellTarget::None),
        at(0),
        &mut Vec::new(),
    )
    .expect("exura");
    assert_eq!(plain.vitals().harmony, 3);
}

#[test]
fn corrupt_durable_monk_values_fail_the_actor_closed() {
    assert_eq!(PlayerSpellState::new(monk(20), 6, 0), None);
    assert_eq!(PlayerSpellState::new(monk(20), 0, 7_000_001), None);
    assert_eq!(PlayerSpellState::new(druid(20), 1, 0), None);
    assert_eq!(PlayerSpellState::new(druid(20), 0, 1), None);
    let druid = PlayerSpellState::new(druid(20), 0, 0).expect("druid");
    assert_eq!(druid.monk_save_values(at(0)), None);
    assert_eq!((druid.vitals().harmony, druid.vitals().serene), (0, false));
}

#[test]
fn the_forced_serene_time_runs_from_initialization_and_the_periodic_evaluation_keeps_solo_serene() {
    let mut state = PlayerSpellState::new(monk(20), 2, 3_000_000).expect("monk");
    // Before the initialization the loaded remaining time is kept whole, and no tick runs.
    assert_eq!(state.monk_save_values(at(5000)), Some((2, 3_000_000)));
    assert!(state.tick(at(0)).is_err());
    assert_eq!(state.revision(), 1);
    state.make_playable(at(1000)).expect("initialized");
    assert!(state.vitals().serene);
    assert_eq!(state.monk_save_values(at(2000)), Some((2, 2_000_000)));
    // Not due yet, then due: a solo monk stays Serene, so nothing is published.
    assert_eq!(state.tick(at(1999)), Ok(false));
    assert_eq!(state.tick(at(2000)), Ok(false));
    assert_eq!(state.tick(at(9000)), Ok(false));
    assert!(state.vitals().serene);
    assert_eq!(state.revision(), 1);
    // The forced time has run out: the actor-end save stores zero for it.
    assert_eq!(state.monk_save_values(at(9000)), Some((2, 0)));
}

#[test]
fn actual_enchant_condition_changes_legacy_heal_draw_until_expiry_without_training_write() {
    let book = v1_spell_book().expect("actual starter book");
    let mut state = wounded(druid(8), 100);
    let build = crate::durability::character_build::DurableBuildState::new(
        "druid",
        (0, 123),
        [(10, 456); 7],
    )
    .expect("valid durable base progression");
    state.training = Some(super::super::mana_training::LiveManaTraining::from_owned_build(&build));
    let base = state.character_facts();
    let training = state.training.clone();
    let profile: super::super::executable_catalog::EffectProfile = serde_json::from_value(serde_json::json!({
        "identity":{"key":"candidate:spell/enchant_party/effect-attributes","revision":"spell-p2-r20"},
        "operation":"condition","duration_ms":120000,
        "condition":{"type":"attributes","lifetime":"fixed_duration","buff_spell":true,
            "attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"add","value":1}]}
    })).expect("qualified source Enchant shape");
    super::super::actor_conditions::apply_effect(&mut state, &profile, 0)
        .expect("actual store application");
    let mut before_draws = Vec::new();
    let before = run(
        &book,
        &state,
        &intent(3, SpellTarget::None),
        at(119999),
        &mut before_draws,
    )
    .expect("buffed actual heal");
    let mut expired_draws = Vec::new();
    let expired = run(
        &book,
        &state,
        &intent(3, SpellTarget::None),
        at(120000),
        &mut expired_draws,
    )
    .expect("expired actual heal");
    assert_eq!(before_draws.len(), 1);
    assert_eq!(expired_draws.len(), 1);
    assert!(before_draws[0].0 > expired_draws[0].0);
    assert!(before_draws[0].1 > expired_draws[0].1);
    for successor in [before, expired] {
        assert_eq!(successor.character_facts(), base);
        assert_eq!(successor.training, training);
        assert_eq!(successor.mana, state.mana - 20);
    }
    assert_eq!(state.character_facts(), base);
    assert_eq!(state.training, training);
}

#[test]
fn scheduled_skill_rate_banks_double_paid_cast_mana_across_save() -> Result<(), String> {
    use super::super::mana_training::CompiledTrainingFormula;
    use crate::durability::character_build::{BuildOccurrence, DurableBuildState};
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "actual-content-r1",
    )
    .map_err(debug)?;
    let occurrence =
        BuildOccurrence::from_bytes([0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .map_err(debug)?;
    let schedule = Schedule::parse(
        r#"{"events":[{"name":"double skill","startdate":"01/01/2030","enddate":"01/02/2030","ingame":{"skillrate":200}}]}"#,
    )
    .map_err(debug)?;
    let mut state = wounded(druid(8), 100);
    state
        .enable_owned_training(
            &DurableBuildState::new("druid", (0, 0), [(10, 0); 7]).map_err(debug)?,
            &formula,
        )
        .map_err(debug)?;
    let paid_at = at(1);
    let mut paid = run(
        &v1_spell_book().map_err(debug)?,
        &state,
        &intent(3, SpellTarget::None),
        paid_at,
        &mut Vec::new(),
    )
    .map_err(debug)?;
    let anchor = paid.payment_anchor_from(&state).ok_or("paid cast anchor")?;
    assert_eq!(anchor.paid_mana, 20);
    let active = test_clock::set(schedule.clone(), 1_893_456_000);
    let mut training = state
        .prepare_paid_training(&paid, &anchor, &formula, occurrence, paid_at.get())
        .map_err(debug)?;
    drop(active);
    let _after_event = test_clock::set(schedule, 1_893_628_800);
    training
        .prepare_install(&state, &mut paid, &anchor, None)
        .map_err(debug)?;
    let checkpoint = paid
        .prepare_training_checkpoint(at(2).get(), &formula, occurrence, true)
        .map_err(debug)?
        .ok_or("banked mana")?;
    assert_eq!(checkpoint.request.after.magic(), (0, 40));
    Ok(())
}

#[test]
fn resolved_health_credit_is_capped_and_preserves_unrelated_state() {
    let state = wounded(druid(8), 100);
    for (requested, expected) in [(0, 0), (7, 7), (85, 85), (u64::MAX, 85)] {
        let (next, gained) = state.after_health_gain(requested).expect("credit");
        let mut expected_state = state.clone();
        expected_state.health += expected;
        if expected != 0 {
            expected_state.revision += 1;
        }
        assert_eq!(gained, expected);
        assert_eq!(next, expected_state);
        assert_eq!((state.health, state.revision), (100, 1));
    }
    let full = PlayerSpellState::new(druid(8), 0, 0).expect("full");
    assert_eq!(full.after_health_gain(u64::MAX), Some((full.clone(), 0)));
}

#[test]
fn resolved_mana_credit_is_capped_and_preserves_unrelated_state() {
    let state = PlayerSpellState {
        mana: 70,
        ..PlayerSpellState::new(druid(8), 0, 0).expect("state")
    };
    for (requested, expected) in [(0, 0), (7, 7), (20, 20), (u64::MAX, 20)] {
        let (next, gained) = state.after_mana_gain(requested).expect("credit");
        let mut expected_state = state.clone();
        expected_state.mana += expected;
        if expected != 0 {
            expected_state.revision += 1;
        }
        assert_eq!(gained, expected);
        assert_eq!(next, expected_state);
        assert_eq!((state.mana, state.revision), (70, 1));
    }
    let full = PlayerSpellState::new(druid(8), 0, 0).expect("full");
    assert_eq!(full.after_mana_gain(u64::MAX), Some((full.clone(), 0)));
}

#[test]
fn positive_vitals_credit_refuses_revision_exhaustion_without_mutation() {
    let exhausted = PlayerSpellState {
        health: 100,
        mana: 70,
        revision: u64::MAX,
        ..PlayerSpellState::new(druid(8), 0, 0).expect("state")
    };
    let before = exhausted.clone();
    assert!(exhausted.after_health_gain(1).is_none());
    assert!(exhausted.after_mana_gain(1).is_none());
    assert_eq!(exhausted, before);
    assert_eq!(exhausted.after_health_gain(0), Some((exhausted.clone(), 0)));
    assert_eq!(exhausted.after_mana_gain(0), Some((exhausted.clone(), 0)));
}

#[test]
fn vitals_credit_refuses_a_pool_above_its_current_maximum() {
    let invalid_health = PlayerSpellState {
        health: 186,
        ..PlayerSpellState::new(druid(8), 0, 0).expect("state")
    };
    assert!(invalid_health.after_health_gain(1).is_none());
    assert_eq!((invalid_health.health, invalid_health.revision), (186, 1));
    let invalid_mana = PlayerSpellState {
        mana: 91,
        ..PlayerSpellState::new(druid(8), 0, 0).expect("state")
    };
    assert!(invalid_mana.after_mana_gain(1).is_none());
    assert_eq!((invalid_mana.mana, invalid_mana.revision), (91, 1));
}

#[test]
fn c11r2_ordinary_cast_accepts_qualified_proficiency_magic_above_base() {
    let book = monk_book("builder");
    let spell = book.indexed(index(1)).expect("monk exura");
    let state = playable_monk(0);
    assert_eq!(state.character_facts().magic_level, 0);
    let mut caster = state.caster(state.owned_harmony_multiplier(spell).expect("multiplier"));
    // OwnedCastFacts adds the equipped weapon's selected magic-level reward.
    caster.magic_level = 2;
    let operational = OperationalCastFacts {
        caster_position: TilePosition {
            x: 0,
            y: 0,
            floor: 7,
        },
        target_position: None,
        target: None,
        line_of_sight_clear: Some(true),
        direction_available: true,
        wheel_unlocked: None,
        in_protection_zone: false,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let prepare = |caster: &CasterState| {
        prepare_ordinary_owner_cast_with_caster(
            &book,
            &state,
            spell,
            &operational,
            at(0),
            caster,
            None,
            None,
            &mut |minimum, _| minimum,
        )
    };
    let paid = prepare(&caster).expect("qualified effective magic level casts");
    assert_eq!(paid.next.revision(), state.revision() + 1);
    assert_eq!(paid.anchor.paid_mana, 20);
    assert_eq!(paid.next.character_facts().magic_level, 0);
    caster.mana += 1;
    assert_eq!(prepare(&caster).err(), Some(SpellCastDisposition::Rejected));
}

#[test]
fn the_ordinary_owner_cast_refuses_a_spell_outside_the_book_and_an_unaccepting_monk() {
    let book = monk_book("builder");
    let spell = book.indexed(index(1)).expect("monk exura").clone();
    let operational = OperationalCastFacts {
        caster_position: TilePosition {
            x: 0,
            y: 0,
            floor: 7,
        },
        target_position: None,
        target: None,
        line_of_sight_clear: Some(true),
        direction_available: true,
        wheel_unlocked: None,
        in_protection_zone: false,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let prepare = |book: &SpellBook, state: &PlayerSpellState, caster: &CasterState| {
        prepare_ordinary_owner_cast_with_caster(
            book,
            state,
            &spell,
            &operational,
            at(0),
            caster,
            None,
            None,
            &mut |minimum, _| minimum,
        )
        .map(|paid| paid.next.revision())
    };
    let playable = playable_monk(0);
    let caster = playable.caster(
        playable
            .owned_harmony_multiplier(&spell)
            .expect("multiplier"),
    );
    assert_eq!(
        prepare(&book, &playable, &caster),
        Ok(playable.revision() + 1)
    );
    // The same definition is refused once it is no longer part of the active book.
    let other_book = v1_spell_book().expect("V1 book");
    assert!(!other_book.spells.contains(&spell));
    assert_eq!(
        prepare(&other_book, &playable, &caster),
        Err(SpellCastDisposition::Rejected)
    );
    // A loaded monk that has not passed its initialization evaluation accepts no command,
    // even with a caster snapshot that would otherwise match.
    let unaccepting = PlayerSpellState::new(monk(20), 0, 0).expect("monk");
    assert!(unaccepting.owned_harmony_multiplier(&spell).is_err());
    let forged = unaccepting.caster(playable.owned_harmony_multiplier(&spell).expect("one"));
    assert_eq!(
        prepare(&book, &unaccepting, &forged),
        Err(SpellCastDisposition::Rejected)
    );
}

/// MAGIC-CAST-1 (#50): a bundle World serves healing and support self casts. The caster stands on
/// the bundle tile flagged as a protection zone (BUNDLE-TILES-1), which the combat room of a bundle
/// World reads (BUNDLE-COMBAT-ENABLE-1); the real native book casts a heal and a haste there, and an
/// aggressive spell stays refused on the same tile.
#[test]
fn a_bundle_world_protection_zone_casts_heal_and_support_and_refuses_aggression() {
    use crate::map::spell_tiles::tests::{id, world as bundle_world};
    let world = bundle_world();
    let world_id = crate::foundation::WorldId::decode(&id(1)).expect("world");
    let entry = crate::content::qualify_native_entry_room(world_id).expect("entry room");
    let start = world.start();
    let room = entry
        .bundle_view(
            world.movement_cells(entry.movement_cells()).expect("cells"),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .expect("bundle view");
    let cells = room.movement_cells();
    let zone = cells
        .spell_tiles()
        .lookup(
            cells.scope(),
            crate::content::LogicalCell { x: 2, y: 0, z: 7 },
        )
        .expect("the bundle zone tile")
        .flags()
        .protection_zone;
    assert!(zone);

    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|root| root.join("workspace-boundaries.toml").is_file())
        .expect("workspace root")
        .join("content/spells.manifest.json");
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(&manifest)
        .expect("canonical manifest");
    let catalog =
        crate::spell::executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)
            .expect("catalog");
    let selections = crate::spell::executable_catalog::compile_source_selection(
        &input.source_selection.bytes,
        &input.source_selection.sha256,
        &catalog,
    )
    .expect("selection");
    let book = catalog
        .into_spell_book_with_selections(&selections)
        .expect("native book");
    let facts = CharacterCastFacts {
        vocation: Vocation::Druid,
        level: 100,
        magic_level: 50,
        max_health: 1000,
        max_mana: 5000,
        max_soul: 100,
    };
    let mut state = PlayerSpellState {
        health: 100,
        ..PlayerSpellState::new(facts, 0, 0).expect("state")
    };
    state
        .apply_owner_premium_transition(true, Some(u64::MAX / 2))
        .expect("premium");
    state.make_playable(at(0)).expect("playable");
    let operational = OperationalCastFacts {
        caster_position: TilePosition {
            x: 2,
            y: 0,
            floor: 7,
        },
        target_position: None,
        target: None,
        line_of_sight_clear: Some(true),
        direction_available: true,
        wheel_unlocked: None,
        in_protection_zone: zone,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let cast_on = |name: &str, operational: &OperationalCastFacts| {
        let spell = book.spells.iter().find(|s| s.name == name).expect(name);
        let caster = state.caster(state.owned_harmony_multiplier(spell).expect(name));
        prepare_ordinary_owner_cast_with_caster(
            &book,
            &state,
            spell,
            operational,
            at(1),
            &caster,
            None,
            None,
            &mut |_, maximum| maximum,
        )
    };
    let cast = |name: &str| cast_on(name, &operational);
    for name in ["Light Healing", "Intense Healing", "Light", "Cure Poison"] {
        let paid = cast(name).expect(name);
        assert!(!paid.resolution.effects.is_empty(), "{name}");
        assert!(paid.anchor.paid_mana > 0, "{name}");
        assert_eq!(paid.next.revision(), state.revision() + 1, "{name}");
    }
    let light = cast("Light Healing").expect("Light Healing");
    assert!(
        light
            .resolution
            .effects
            .iter()
            .any(|e| matches!(e, ResolvedEffect::Heal { magnitude } if *magnitude > 0))
    );
    // The zone is what refuses the aggressive spell: off the zone it casts.
    // The zone is what refuses the druid's aggressive wave: off the zone it casts.
    assert_eq!(
        cast("Terra Wave").map(|_| ()),
        Err(SpellCastDisposition::Rejected)
    );
    let open = OperationalCastFacts {
        in_protection_zone: false,
        ..operational.clone()
    };
    assert!(cast_on("Terra Wave", &open).is_ok());
}

#[test]
fn position_gate_admits_only_cast_at_position_before_common_cost_checks() {
    let mut book = v1_spell_book().expect("book");
    let mut state = wounded(druid(300), 50);
    state.mana = 0;
    let target = SpellTarget::Position(SpellTargetPosition {
        x: 0,
        y: 0,
        floor: 0,
    });
    for allowed in [None, Some(false), Some(true)] {
        std::sync::Arc::make_mut(book.spells[2].authored.as_mut().expect("authored"))
            .header
            .targeting
            .cast_at_position = allowed;
        assert_eq!(
            run(&book, &state, &intent(3, target), at(0), &mut Vec::new()),
            Err(if allowed == Some(true) {
                SpellCastDisposition::NotEnoughMana
            } else {
                SpellCastDisposition::Rejected
            })
        );
    }
}

#[test]
fn c11_justice_and_sustain_follow_the_single_current_stance_and_serene() {
    use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
    let mut state = playable_monk(5);
    state.owned_skills = Some([100; 7]);
    state.stance = Some(StandardStance::Justice);
    assert_eq!(state.live_skill(0, 0), Some(116));
    assert_eq!(state.live_skill(1, 0), Some(100));
    assert_eq!(state.sustain_healing_percent(), 100);
    state.stance = Some(StandardStance::Sustain);
    assert_eq!(state.live_skill(0, 0), Some(100));
    assert_eq!(state.sustain_healing_percent(), 170);
    // A fresh monk has not yet evaluated Serene; numerical stance effects still use false.
    let mut uninitialized = PlayerSpellState::new(monk(20), 0, 0).expect("monk");
    uninitialized.owned_skills = Some([100; 7]);
    uninitialized.stance = Some(StandardStance::Justice);
    assert_eq!(uninitialized.live_skill(0, 0), Some(108));
    uninitialized.stance = Some(StandardStance::Sustain);
    assert_eq!(uninitialized.sustain_healing_percent(), 135);
}

#[test]
fn c11_successful_spender_refunds_one_only_with_harmony_virtue() {
    use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
    let book = monk_book("spender");
    for stance in [
        None,
        Some(StandardStance::Harmony),
        Some(StandardStance::Justice),
        Some(StandardStance::Sustain),
    ] {
        let mut state = playable_monk(5);
        state.health = 1;
        state.stance = stance;
        let next = run(
            &book,
            &state,
            &intent(1, SpellTarget::None),
            at(0),
            &mut Vec::new(),
        )
        .expect("cast");
        assert_eq!(
            next.vitals().harmony,
            u32::from(stance == Some(StandardStance::Harmony))
        );
        assert_eq!(state.vitals().harmony, 5);
    }
}

#[test]
fn c11_mantra_ascetic_and_party_bonus_lifetime_are_owned_projections() {
    let mut state = playable_monk(0);
    state.install_equipped_mantra(17);
    assert_eq!(
        [0, 1, 2, 3, 4].map(|stage| state.ascetic_attack_bonus(stage)),
        [0, 17, 34, 51, 0]
    );
    let bonuses = super::super::harmony::VirtuePartyBonuses {
        auto_attack: 8,
        damage_reduction: 4,
        spell_damage: 8,
        spell_healing: 16,
        mantra: 0,
    };
    assert!(
        state
            .install_virtue_party_bonuses(bonuses, 100)
            .expect("install")
    );
    assert_eq!(state.virtue_party_bonuses(1_000_099), bonuses);
    assert_eq!(state.virtue_party_bonuses(1_000_100), Default::default());
    state.install_equipped_mantra(0);
    assert_eq!(state.ascetic_attack_bonus(3), 0);
}

#[test]
fn c11_sustain_scales_the_successful_heal_without_changing_its_roll_or_cost() {
    use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
    let book = monk_book("builder");
    let mut state = playable_monk(0);
    state.health = 1;
    let mut base_draws = Vec::new();
    let base = run(
        &book,
        &state,
        &intent(1, SpellTarget::None),
        at(0),
        &mut base_draws,
    )
    .expect("base heal");
    state.stance = Some(StandardStance::Sustain);
    let mut sustain_draws = Vec::new();
    let boosted = run(
        &book,
        &state,
        &intent(1, SpellTarget::None),
        at(0),
        &mut sustain_draws,
    )
    .expect("Sustain heal");
    assert_eq!(base_draws, sustain_draws);
    assert_eq!(boosted.health - 1, (base.health - 1) * 170 / 100);
    assert_eq!(boosted.mana, base.mana);
    assert_eq!(boosted.cooldowns, base.cooldowns);
}

#[test]
fn c11_stance_base_match_retains_wheel_and_current_promotion_projections() {
    let mut state = playable_monk(0);
    let base = state.character_facts();
    state
        .apply_owner_promotion_transition(true, true, Some(10_000_000))
        .expect("promotion");
    state.apply_wheel_maximum_bonus(500, 200).expect("Wheel");
    assert!(state.matches_character_base(base));
    let mut changed = base;
    changed.magic_level += 1;
    assert!(!state.matches_character_base(changed));
    changed = base;
    changed.max_health += 1;
    assert!(!state.matches_character_base(changed));
}

#[test]
fn pkg8_ordinary_virtue_healing_uses_added_and_spent_charges() {
    use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
    for (role, charges, expected_bounds, after) in [
        ("builder", 0, Some((301, 346)), 1),
        ("builder", 4, Some((301, 346)), 5),
        ("builder", 5, None, 5),
        ("spender", 5, Some((358, 412)), 1),
        ("spender", 0, None, 1),
    ] {
        let book = monk_book(role);
        let spell = book.indexed(index(1)).expect("spell");
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                level: 757,
                ..monk(20)
            },
            charges,
            0,
        )
        .expect("monk");
        state.make_playable(at(0)).expect("playable");
        state.stance = Some(StandardStance::Harmony);
        let operational = OperationalCastFacts {
            caster_position: TilePosition {
                x: 0,
                y: 0,
                floor: 7,
            },
            target_position: None,
            target: None,
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: None,
            target_tile_creature: None,
        };
        let caster = state.caster(state.owned_harmony_multiplier(spell).expect("multiplier"));
        let paid = prepare_ordinary_owner_cast_with_caster(
            &book,
            &state,
            spell,
            &operational,
            at(0),
            &caster,
            None,
            None,
            &mut |min, _| min,
        )
        .expect("paid cast");
        assert_eq!(
            paid.harmony_gain_healing
                .map(|p| (p.bounds.minimum, p.bounds.maximum)),
            expected_bounds,
            "{role}@{charges}"
        );
        assert_eq!(
            paid.harmony_refund_healing
                .map(|p| (p.bounds.minimum, p.bounds.maximum)),
            (role == "spender").then_some((301, 346)),
            "refund {role}@{charges}"
        );
        assert_eq!(paid.next.vitals().harmony, after);
        assert_eq!(state.vitals().harmony, u32::from(charges));
    }
}

#[test]
fn c11_guiding_presence_mantra_is_used_only_without_own_mantra() {
    let mut state = playable_monk(0);
    state
        .install_virtue_party_bonuses(
            super::super::harmony::VirtuePartyBonuses {
                mantra: 17,
                ..Default::default()
            },
            100,
        )
        .expect("party projection");
    // Canary 47dfd51f party.cpp:308-322 applies the holder's integer-half
    // Mantra to every other party player while Guiding Presence is active.
    assert_eq!(state.ascetic_attack_bonus_at(3, 100), 51);
    state.install_equipped_mantra(3);
    assert_eq!(state.ascetic_attack_bonus_at(3, 100), 9);
    state.install_equipped_mantra(0);
    assert_eq!(state.ascetic_attack_bonus_at(3, 1_000_099), 51);
    assert_eq!(state.ascetic_attack_bonus_at(3, 1_000_100), 0);
    assert_eq!(state.ascetic_attack_bonus_at(4, 100), 0);
}

#[test]
fn retained_exact_field_attacker_still_proves_attribution_after_overflow() {
    use crate::foundation::{
        ActorLocalGeneration, ChannelId, ExactActorRef, GameSessionId, WorldId,
    };

    let id = |n| [n, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, n];
    let mut source = ExactActorRef::transport_fixture(
        WorldId::decode(&id(1)).expect("world"),
        ChannelId::decode(&id(2)).expect("channel"),
    );
    let session = GameSessionId::decode(&id(3)).expect("session");
    let mut state = PlayerSpellState::new(druid(8), 0, 0).expect("state");
    for generation in 1..=17 {
        source.0.actor_local_generation = ActorLocalGeneration(generation);
        state
            .stage_committed_player_hit_history(source, session, 1, generation)
            .expect("hit");
    }
    assert_eq!(
        state.source_field_attack_history(source, session, 1, 17, 1),
        Some(true)
    );
    assert_eq!(
        state.source_field_attack_history(source, session, 2, 17, 1),
        None
    );
}

#[test]
fn an_owner_cast_refusal_names_what_the_spell_needs() {
    use crate::spell::SpellDefinition;
    use oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail as Detail;
    let base = v1_spell_book().expect("V1 book").spells[0].clone();
    let premium = SpellDefinition {
        premium: true,
        ..base.clone()
    };
    let unlearned = SpellDefinition {
        learning_required: true,
        ..base.clone()
    };
    let armed = SpellDefinition {
        needs_weapon: true,
        ..base.clone()
    };
    let shielded = SpellDefinition {
        needs_shield: true,
        ..base.clone()
    };
    let caster_of = |vocation| {
        wounded(
            CharacterCastFacts {
                vocation,
                ..druid(100)
            },
            50,
        )
    };
    let operational = OperationalCastFacts {
        caster_position: TilePosition {
            x: 0,
            y: 0,
            floor: 7,
        },
        target_position: None,
        target: None,
        line_of_sight_clear: Some(true),
        direction_available: true,
        wheel_unlocked: None,
        in_protection_zone: false,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    for (spell, vocation, disposition, detail) in [
        (
            premium,
            Vocation::Druid,
            SpellCastDisposition::NotAvailable,
            Detail::Premium,
        ),
        (
            unlearned,
            Vocation::Druid,
            SpellCastDisposition::NotAvailable,
            Detail::NotLearned,
        ),
        (
            base,
            Vocation::None,
            SpellCastDisposition::NotAvailable,
            Detail::Vocation,
        ),
        (
            armed,
            Vocation::Druid,
            SpellCastDisposition::Rejected,
            Detail::NeedsWeapon,
        ),
        (
            shielded,
            Vocation::Druid,
            SpellCastDisposition::Rejected,
            Detail::NeedsShield,
        ),
    ] {
        let state = caster_of(vocation);
        let refusal = prepare::prepare_ordinary_owner_cast_with_refusal(
            &SpellBook::canonical(vec![spell.clone()]).expect("book"),
            &state,
            &spell,
            &operational,
            at(0),
            &state.caster(crate::spell::harmony::HarmonyMultiplier::ONE),
            None,
            None,
            &mut |minimum, _| minimum,
            Default::default(),
            false,
        )
        .expect_err("refused");
        assert_eq!(
            (refusal.disposition, refusal.detail),
            (disposition, Some(detail))
        );
    }
}
