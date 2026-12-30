use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn admitted() -> Result<RottenBloodState, RottenBloodRefusal> {
    RottenBloodState::from_stored(4, 0, 0, false, false, None)
}

fn chain() -> Result<RottenBloodState, RottenBloodRefusal> {
    RottenBloodBoss::CHILDREN
        .into_iter()
        .try_fold(admitted()?, |state, boss| {
            state.defeat_child(boss, state.regular_taints(), true)
        })
}

#[test]
fn access_uses_two_tears_after_mission_and_never_grants_from_missing_resources() -> TestResult {
    assert_eq!(
        RottenBloodState::default().begin_mission(249),
        Err(RottenBloodRefusal::LevelTooLow)
    );
    let state = RottenBloodState::default().begin_mission(250)?;
    assert_eq!(
        state.begin_mission(250),
        Err(RottenBloodRefusal::WrongStage)
    );
    assert_eq!(
        state.sacrifice(0),
        Err(RottenBloodRefusal::MissingBloodyTear)
    );
    let first = state.sacrifice(2)?;
    assert_eq!((first.state.access_stage(), first.tears_consumed), (2, 0));
    let second = first.state.sacrifice(2)?;
    assert_eq!((second.state.access_stage(), second.tears_consumed), (3, 1));
    let third = second.state.sacrifice(1)?;
    assert_eq!((third.state.access_stage(), third.tears_consumed), (4, 1));
    assert!(third.state.access());
    assert_eq!(
        third.state.sacrifice(1),
        Err(RottenBloodRefusal::AlreadyHasAccess)
    );
    let isolated = RottenBloodState::default().sacrifice(1)?;
    assert_eq!(
        (isolated.state.access_stage(), isolated.tears_consumed),
        (1, 0)
    );
    assert_eq!(isolated.state.sacrifice(1)?.state, first.state);
    assert_eq!(first.state.sacrifice(1)?.tears_consumed, 1);
    Ok(())
}

#[test]
fn paid_access_obeys_donor_price_and_stage_and_does_not_consume_tears() -> TestResult {
    let state = RottenBloodState::default();
    assert_eq!(
        state.purchase_access(ACCESS_PRICE - 1),
        Err(RottenBloodRefusal::InsufficientGold)
    );
    let paid = state.purchase_access(ACCESS_PRICE)?;
    assert!(paid.state.access());
    assert_eq!((paid.gold_consumed, paid.tears_consumed), (5_000_000, 0));
    assert_eq!(
        paid.state.purchase_access(ACCESS_PRICE),
        Err(RottenBloodRefusal::WrongStage)
    );
    Ok(())
}

#[test]
fn entry_checks_level_access_and_four_distinct_children() -> TestResult {
    assert_eq!(
        admitted()?.validate_entry(249, None),
        Err(RottenBloodRefusal::LevelTooLow)
    );
    assert_eq!(
        RottenBloodState::default().validate_entry(250, None),
        Err(RottenBloodRefusal::AccessMissing)
    );
    assert_eq!(
        admitted()?.validate_entry(250, Some(RottenBloodBoss::Bakragore)),
        Err(RottenBloodRefusal::ChainIncomplete)
    );
    assert!(
        chain()?
            .validate_entry(250, Some(RottenBloodBoss::Bakragore))
            .is_ok()
    );
    assert!(
        admitted()?
            .validate_entry(250, Some(RottenBloodBoss::Murcion))
            .is_ok()
    );
    Ok(())
}

#[test]
fn child_gain_requires_damage_party_minimum_and_distinct_boss() -> TestResult {
    let boss = RottenBloodBoss::Ichgahal;
    assert_eq!(
        admitted()?.defeat_child(boss, 0, false),
        Err(RottenBloodRefusal::NoDamageContribution)
    );
    assert_eq!(
        admitted()?.defeat_child(boss, 1, true),
        Err(RottenBloodRefusal::InvalidPartyMinimum)
    );
    assert_eq!(
        admitted()?.defeat_child(boss, 5, true),
        Err(RottenBloodRefusal::InvalidPartyMinimum)
    );
    assert_eq!(
        RottenBloodState::default().defeat_child(boss, 0, true),
        Err(RottenBloodRefusal::AccessMissing)
    );
    assert_eq!(
        admitted()?.defeat_child(RottenBloodBoss::Bakragore, 0, true),
        Err(RottenBloodRefusal::NotChildBoss)
    );
    let first = admitted()?.defeat_child(boss, 0, true)?;
    assert_eq!(
        first.defeat_child(boss, 1, true),
        Err(RottenBloodRefusal::AlreadyHoldsChild)
    );
    assert_eq!(
        first.defeat_child(RottenBloodBoss::Murcion, 0, true),
        Err(RottenBloodRefusal::PartyMinimumMismatch)
    );
    assert_eq!(first.regular_taints(), 1);
    assert!(first.holds_child(boss));
    assert!(!first.holds_child(RottenBloodBoss::Bakragore));
    assert_eq!(chain()?.child_flags(), 15);
    let at_limit = RottenBloodState::from_stored(4, 4, 0, false, false, None)?;
    assert_eq!(
        at_limit.defeat_child(boss, 4, true),
        Err(RottenBloodRefusal::TaintLimit)
    );
    Ok(())
}

#[test]
fn final_reward_once_regular_reset_final_taint_survives_repeated_cycles() -> TestResult {
    assert_eq!(
        RottenBloodState::default().defeat_final(true),
        Err(RottenBloodRefusal::AccessMissing)
    );
    assert_eq!(
        admitted()?.defeat_final(true),
        Err(RottenBloodRefusal::ChainIncomplete)
    );
    assert_eq!(
        chain()?.defeat_final(false),
        Err(RottenBloodRefusal::NoDamageContribution)
    );
    let first = chain()?.defeat_final(true)?;
    assert!(first.grant_base_outfit);
    assert!(first.state.final_taint());
    assert!(first.state.completed());
    assert_eq!(
        (first.state.regular_taints(), first.state.child_flags()),
        (0, 0)
    );
    let next_chain = RottenBloodBoss::CHILDREN
        .into_iter()
        .try_fold(first.state, |state, boss| {
            state.defeat_child(boss, state.regular_taints(), true)
        })?;
    assert!(!next_chain.defeat_final(true)?.grant_base_outfit);
    Ok(())
}

#[test]
fn first_cleanse_immediate_subsequent_clock_from_success_and_modes_are_distinct() -> TestResult {
    let state = RottenBloodState::from_stored(4, 2, 3, true, true, None)?;
    let cleaned = state.cleanse(CleanseMode::Regular, 10)?;
    assert!(cleaned.final_taint());
    assert_eq!((cleaned.child_flags(), cleaned.regular_taints()), (0, 0));
    assert_eq!(cleaned.last_cleanse_at(), Some(10));
    assert_eq!(
        cleaned.cleanse(CleanseMode::Regular, 11),
        Err(RottenBloodRefusal::NothingToCleanse)
    );
    assert_eq!(
        cleaned.cleanse(CleanseMode::All, 10 + CLEANSE_COOLDOWN_SECONDS - 1),
        Err(RottenBloodRefusal::CleanseCooldown {
            available_at: 10 + CLEANSE_COOLDOWN_SECONDS
        })
    );
    let all = cleaned.cleanse(CleanseMode::All, 10 + CLEANSE_COOLDOWN_SECONDS)?;
    assert!(!all.final_taint());
    assert!(all.completed());
    assert_eq!(
        all.cleanse(CleanseMode::All, u64::MAX),
        Err(RottenBloodRefusal::NothingToCleanse)
    );
    Ok(())
}

#[test]
fn stored_state_and_timestamp_bounds_are_checked() -> TestResult {
    for (stage, taints, flags) in [(6, 0, 0), (4, 5, 0), (4, 0, 16)] {
        assert_eq!(
            RottenBloodState::from_stored(stage, taints, flags, false, false, None),
            Err(RottenBloodRefusal::InvalidState)
        );
    }
    let state = RottenBloodState::from_stored(4, 1, 1, false, false, Some(u64::MAX))?;
    assert_eq!(
        state.cleanse(CleanseMode::Regular, u64::MAX),
        Err(RottenBloodRefusal::InvalidTimestamp)
    );
    let mut encoded = serde_json::to_value(admitted()?)?;
    encoded["regular_taints"] = 255.into();
    assert!(serde_json::from_value::<RottenBloodState>(encoded).is_err());
    Ok(())
}

#[test]
fn failed_final_clears_shared_selected_pair_and_preserves_final_taint() -> TestResult {
    for taints in 0..=4 {
        let state = RottenBloodState::from_stored(4, taints, 15, true, true, None)?;
        let failed = state.fail_final(0b0101)?;
        assert_eq!(failed.regular_taints(), taints.saturating_sub(2));
        assert!(failed.final_taint());
        assert_eq!(failed.child_flags(), 0b1010);
    }
    for flags in [0, 1, 7, 15, 16, 17] {
        assert_eq!(
            chain()?.fail_final(flags),
            Err(RottenBloodRefusal::InvalidFailureSelection)
        );
    }
    assert_eq!(
        admitted()?.fail_final(3),
        Err(RottenBloodRefusal::InvalidFailureSelection)
    );
    Ok(())
}

#[test]
fn creature_key_lookup_excludes_echoes_and_unrelated_deaths() -> TestResult {
    for boss in RottenBloodBoss::CHILDREN
        .into_iter()
        .chain([RottenBloodBoss::Bakragore])
    {
        assert_eq!(
            RottenBloodBoss::from_creature_key(boss.creature_key()),
            Some(boss)
        );
    }
    assert_eq!(RottenBloodBoss::from_creature_key("echo_of_ichgahal"), None);
    assert_eq!(RottenBloodBoss::from_creature_key("rat"), None);
    Ok(())
}

#[test]
fn catalogue_mission_and_altar_keep_existing_quest_receipt_owner() -> TestResult {
    use super::super::{QuestRefusal, loader, world_callbacks};
    let loaded =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let mission = catalogue.transition(START).ok_or("mission transition")?;
    let changes = catalogue
        .evaluate(mission, &Default::default(), 0)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .all(|change| change.before == 0 && change.after == 1)
    );
    let altar = catalogue.transition(SACRIFICE).ok_or("altar transition")?;
    for stage in 0..=3 {
        let tracks = std::collections::BTreeMap::from([(ACCESS_TRACK.to_owned(), stage)]);
        let change = catalogue
            .evaluate(altar, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!((change[0].before, change[0].after), (stage, stage + 1));
    }
    assert_eq!(
        catalogue.evaluate(
            altar,
            &std::collections::BTreeMap::from([(ACCESS_TRACK.into(), 4)]),
            0
        ),
        Err(QuestRefusal::StageMismatch)
    );
    let callback = world_callbacks::load()?
        .into_iter()
        .find(|c| c.key == SACRIFICE)
        .ok_or("altar callback")?;
    assert_eq!(callback.selector.appearance, Some(43891));
    assert_eq!(
        callback.item_on_target.ok_or("altar item input")?.item,
        "oteryn:item.tibia.i32594"
    );
    assert_eq!(
        loaded.source_track(ACCESS_TRACK),
        Some("kv:rotten-blood-quest:access")
    );
    let acknowledge = catalogue
        .transition(ACKNOWLEDGE_CHAIN)
        .ok_or("chain acknowledgement")?;
    let change = catalogue
        .evaluate(
            acknowledge,
            &std::collections::BTreeMap::from([(ACCESS_TRACK.into(), 4)]),
            0,
        )
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(change.len(), 1);
    assert_eq!((change[0].before, change[0].after), (4, 5));
    for wrong in [0, 1, 2, 3, 5] {
        assert_eq!(
            catalogue.evaluate(
                acknowledge,
                &std::collections::BTreeMap::from([(ACCESS_TRACK.into(), wrong)]),
                0
            ),
            Err(QuestRefusal::StageMismatch)
        );
    }
    Ok(())
}

#[test]
fn srx3_bakragore_four_literal_flame_uses_consume_existing_essence_flags() -> Result<(), String> {
    let callbacks = crate::quest::world_callbacks::load()
        .map_err(|error| format!("source callback catalogue: {error:?}"))?;
    for (flavor, appearance, flag) in [
        ("murcion", 43983, "oteryn:quest-progress/storage/52280"),
        ("ichgahal", 43497, "oteryn:quest-progress/storage/52281"),
        ("chagorz", 43987, "oteryn:quest-progress/storage/52282"),
        ("vemiath", 43985, "oteryn:quest-progress/storage/52283"),
    ] {
        let key = format!("oteryn:quest-callback/rotten-blood/prepare-{flavor}");
        let callback = callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or_else(|| format!("missing actual source flame USE: {key}"))?;
        assert_eq!(
            callback.trigger,
            crate::quest::world_callbacks::Trigger::Use
        );
        assert_eq!(callback.selector.appearance, Some(appearance));
        assert_eq!(callback.quest, QUEST);
        assert_eq!(
            callback.storage.len(),
            1,
            "no redundant mutable preparation state"
        );
        let storage = &callback.storage[0];
        assert_eq!(
            (
                &*storage.track,
                storage.minimum,
                storage.maximum,
                storage.set,
                storage.preserve
            ),
            (flag, 1, 1, 0, false)
        );
        assert!(
            callback
                .sources
                .iter()
                .any(|source| source.contains("rottenEssences.lua:70-111"))
        );
    }
    Ok(())
}

#[test]
fn pool_step_checks_access_without_advancing_it() -> TestResult {
    use crate::quest::{QuestRefusal, loader, world_callbacks};
    let loaded = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let callback = world_callbacks::load_for(catalogue)?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/rotten-blood-entrance")
        .ok_or("pool STEP")?;
    assert_eq!(callback.trigger, world_callbacks::Trigger::StepIn);
    assert!(callback.requires_live_premium());
    assert_eq!(callback.minimum_level, Some(REQUIRED_LEVEL));
    let transition = catalogue.transition(&callback.key).ok_or("pool gate")?;
    for stage in 0..=5 {
        let tracks = std::collections::BTreeMap::from([(ACCESS_TRACK.to_owned(), stage)]);
        for _ in 0..2 {
            let result = catalogue.evaluate(transition, &tracks, 0);
            if stage < 4 {
                assert_eq!(result, Err(QuestRefusal::StageMismatch));
            } else {
                let effects = result.map_err(|e| format!("{e:?}"))?;
                assert_eq!((effects[0].before, effects[0].after), (stage, stage));
            }
        }
    }
    Ok(())
}

#[test]
fn internal_step_requires_exact_tile_and_appearance() -> TestResult {
    use crate::quest::world_callbacks::{Position, Trigger, load};
    let at = Position {
        x: 34003,
        y: 31841,
        floor: -14,
    };
    let callback = load()?
        .into_iter()
        .find(|c| c.trigger == Trigger::StepIn && c.selector.position == Some(at))
        .ok_or("internal portal")?;
    assert_eq!(callback.selector.appearance, Some(42676));
    assert!(
        !callback
            .selector
            .matches_position(Position { x: 34004, ..at })
    );
    assert_eq!(
        callback.teleport,
        Some(Position {
            x: 34122,
            y: 31879,
            floor: -14
        })
    );
    assert!(!callback.requires_durable_commit());
    Ok(())
}

#[test]
fn putrefactory_portals_match_plain_world_stacks() -> TestResult {
    use crate::quest::world_callbacks::{Position, Trigger, load};
    let callbacks = load()?;
    for (action, y, floor, ordinal) in [
        (34120, 31978, -14, 1),
        (34101, 31677, -13, 2),
        (34065, 31716, -15, 1),
    ] {
        let c = callbacks
            .iter()
            .find(|c| c.selector.action == Some(action))
            .ok_or("source action")?;
        assert_eq!(c.trigger, Trigger::Use);
        let native = c.selector.native.as_ref().ok_or("plain sphere")?;
        assert_eq!(
            native.position,
            Position {
                x: action,
                y,
                floor
            }
        );
        assert_eq!((native.ordinal, native.appearance), (ordinal, 33017));
    }
    Ok(())
}

#[test]
fn crimson_offering_requires_final_credit_and_exact_repeatable_exchange() -> TestResult {
    let callbacks = crate::quest::reward_callbacks::load()?;
    let exchange = callbacks
        .iter()
        .find(|c| c.npc == "oteryn:npc.altar")
        .ok_or("Altar exchange")?;
    assert_eq!(exchange.requires_completed_quests, [QUEST]);
    assert_eq!(
        exchange.key,
        "oteryn:quest-reward/rotten-blood/crimson-offering"
    );
    assert!(exchange.repeatable && !exchange.completes);
    assert_eq!(
        exchange
            .take
            .iter()
            .map(|i| (i.item.as_str(), i.count))
            .collect::<Vec<_>>(),
        [
            ("oteryn:item.tibia.i43855", 5),
            ("oteryn:item.tibia.i43854", 5)
        ]
    );
    let fee = exchange.fee.as_ref().ok_or("fee")?;
    assert_eq!((fee.gold, fee.include_bank), (50_000_000, true));
    let bag = exchange.give.as_ref().ok_or("bag")?;
    assert_eq!(
        (bag.item.as_str(), bag.count),
        ("oteryn:item.tibia.i43895", 1)
    );
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    assert!(loaded.catalogue().transition(&exchange.key).is_some());
    Ok(())
}

#[test]
fn gloom_trigger_and_knight_jump_follow_global() {
    assert_eq!(area_icons::CROSS_TRIGGER_COUNT, 100);
    assert_eq!((GLOOM_JUMP_NUMERATOR, GLOOM_JUMP_DENOMINATOR), (137, 100));
}

// Crystal creaturescripts_putrefactory-x.lua:155-220, Fandom Putrefactory +15.
#[test]
fn putrefactory_reservoirs_advance_the_gate_and_share_only_their_own_clock() -> TestResult {
    use crate::quest::world_callbacks::{Trigger, load, primary_transition};
    let rows = load()?;
    let gate = rows
        .iter()
        .find(|c| c.selector.action == Some(34065))
        .ok_or("gate")?;
    let track = &gate.storage[0].track;
    let mut clocks = std::collections::BTreeSet::new();
    // Crystal also lists a rotten mushroom. Global lists only the five reservoirs.
    assert!(!rows.iter().any(|c| {
        c.key.contains("rotten-putrefactory-charge")
            && c.selector
                .native
                .as_ref()
                .is_some_and(|p| p.appearance == 43744)
    }));
    for appearance in [43789, 43790, 43788, 43787, 43786] {
        let variants = rows
            .iter()
            .filter(|c| {
                c.trigger == Trigger::Use
                    && c.selector
                        .native
                        .as_ref()
                        .is_some_and(|p| p.appearance == appearance)
                    && c.key.contains("rotten-putrefactory-charge")
            })
            .collect::<Vec<_>>();
        assert_eq!(variants.len(), 2);
        let clock = &variants[0].state_operations[0].track;
        assert!(clocks.insert(clock));
        for value in [0, 15, 84, 85, 90, 99, 100] {
            let active = variants
                .iter()
                .filter(|_| charges::can_credit(value))
                .filter(|c| {
                    c.activation.as_ref().is_some_and(|a| {
                        a.track == *track && (a.minimum..=a.maximum).contains(&value)
                    })
                })
                .collect::<Vec<_>>();
            if value == 100 {
                assert!(active.is_empty());
                continue;
            }
            assert_eq!(active.len(), 1);
            let row = active[0];
            assert!(row.has_repeating_clock());
            let transition = primary_transition(row)?;
            assert_eq!(transition.effects[0].track, *track);
            assert_eq!(transition.effects[1].track, *clock);
            assert_eq!(
                transition.effects[1].from,
                crate::quest::QuestComparison::ElapsedAtLeast(600)
            );
            let storage = &row.storage[0];
            let after = if storage.increment {
                value + storage.set
            } else {
                storage.set
            };
            assert_eq!(after, (value + 15).min(100));
        }
    }
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(loaded.catalogue().track(track).ok_or("counter")?.initial, 0);
    Ok(())
}

#[test]
fn jaded_roots_reservoirs_have_an_independent_area_counter() -> TestResult {
    let rows = crate::quest::world_callbacks::load()?;
    let mut clocks = std::collections::BTreeSet::new();
    for c in rows
        .iter()
        .filter(|c| c.key.contains("rotten-jaded-roots-charge-"))
    {
        let native = c.selector.native.as_ref().ok_or("station")?;
        assert!(area_icons::in_upper_left_source_cell(
            i32::from(native.position.x),
            i32::from(native.position.y),
            -i16::from(native.position.floor)
        ));
        assert_eq!(
            c.storage[0].track,
            "oteryn:quest-progress/rotten-blood/jaded-roots-charges"
        );
        assert_eq!(
            c.storage[0].set,
            if c.storage[0].increment { 15 } else { 100 }
        );
        assert!(c.has_repeating_clock());
        clocks.insert(&c.state_operations[0].track);
    }
    assert_eq!(clocks.len(), 5);
    Ok(())
}

// Crystal items.xml 75684-75733 supplies each broken form and decay target.
// Fandom Darklight Obelisk specifies the shared reset and personal cooldown.
#[test]
fn obelisks_restore_the_exact_form_and_keep_area_counters_separate() -> TestResult {
    let rows = crate::quest::world_callbacks::load()?;
    let mut clocks = std::collections::BTreeSet::new();
    for area in ["darklight-core", "gloom-pillars"] {
        let mut forms = std::collections::BTreeSet::new();
        for c in rows
            .iter()
            .filter(|c| c.key.contains(&format!("rotten-{area}-charge-")))
        {
            let source = c.selector.native.as_ref().ok_or("obelisk")?;
            assert_eq!(c.effects.requires_form, Some(source.appearance));
            assert_eq!(c.effects.transform, Some(source.appearance + 1));
            assert_eq!(c.effects.reset_after_ms, Some(10_000));
            assert_eq!(
                c.storage[0].track,
                format!("oteryn:quest-progress/rotten-blood/{area}-charges")
            );
            assert_eq!(
                c.storage[0].set,
                if c.storage[0].increment { 15 } else { 100 }
            );
            let transition = crate::quest::world_callbacks::primary_transition(c)?;
            assert_eq!(
                transition.effects[1].from,
                crate::quest::QuestComparison::ElapsedAtLeast(600)
            );
            forms.insert(source.appearance);
            clocks.insert(&c.state_operations[0].track);
        }
        assert_eq!(
            forms.into_iter().collect::<Vec<_>>(),
            [43792, 43794, 43796, 43798, 43800]
        );
    }
    assert_eq!(clocks.len(), 10);
    Ok(())
}
