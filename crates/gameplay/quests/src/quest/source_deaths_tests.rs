use super::*;

const DREFIA_SERVANT_TRACK: &str =
    "oteryn:quest-progress/quest/u10_10/the_gravedigger_of_drefia/mission57";
const DREFIA_SERVANT_TRANSITION: &str =
    "oteryn:quest-transition/quest/u10_10/the_gravedigger_of_drefia/mission57/creature_event_1";
const ROOKIE_GUARD_QUEST: &str = "oteryn:quest.the_rookie_guard_quest";
const ROOKIE_GUARD_MISSION: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/mission03";
const ROOKIE_GUARD_RAT_COUNT: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/rat_kills";
const ROOKIE_GUARD_RAT_DEATH: &str =
    "oteryn:quest-transition/rookie-guard/rational-request-rat-death";

#[test]
fn renegade_orc_credit_depends_only_on_quest_door() {
    let door = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/quest_door";
    let questline = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/questline";
    let transition = "oteryn:quest-transition/uneasy-alliance/renegade-orc-death";
    let mut tracks = BTreeMap::from([(questline.into(), 2), (door.into(), 0)]);
    assert!(active(&tracks).contains(&transition));
    tracks.insert(door.into(), 1);
    assert!(!active(&tracks).contains(&transition));
}

#[test]
fn dark_trails_kill_credit_advances_stage() -> Result<(), String> {
    use crate::quest::dark_trails;
    let book = crate::quest::loader::load_embedded_quest_state("dark-trails-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    for (creature, event, mission, party) in [
        (
            "death_priest_shargon",
            "death-priest-shargon-death",
            "mission18",
            true,
        ),
        ("the_ravager", "the-ravager-death", "mission11", false),
    ] {
        let key = dark_trails::transition_key(event);
        let track = format!("{}{mission}", dark_trails::TRACK_PREFIX);
        let rule = rule(&key).ok_or_else(|| format!("missing {creature} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{creature}")));
        assert!(rule.recipient_with_party([0, 0, 0], !party, party));
        assert!(!rule.recipient_with_party([0, 0, 0], party, !party));

        let mut tracks = BTreeMap::new();
        assert!(active(&tracks).contains(&key.as_str()));
        let changes = catalogue
            .evaluate(
                catalogue.transition(&key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].before, -1);
        assert_eq!(changes[0].after, 1);
        tracks.insert(track, changes[0].after);
        assert!(!active(&tracks).contains(&key.as_str()));
    }
    let prior = crate::quest::published_quest_pins::hash(
        b"d5afbe8d80c2deea5f4b932f58c99c7fa9182eb792aa497fb136a36bdab21966",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue, dark_trails::QUEST, &prior).is_some()
    );
    Ok(())
}

#[test]
fn feaster_of_souls_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("feaster-of-souls-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let quest = "oteryn:quest.feaster_of_souls_quest";
    let mut tracks = BTreeMap::new();
    for (creature, flag) in [
        ("the_dread_maiden", "dread_maiden_killed"),
        ("the_fear_feaster", "fear_feaster_killed"),
        ("the_pale_worm", "pale_worm_killed"),
        ("the_unwelcome", "unwelcome_killed"),
    ] {
        let key = format!("oteryn:quest-transition/feaster-of-souls/{creature}-death");
        let track =
            format!("oteryn:quest-progress/crystalserver/quest/u12_30/feaster_of_souls/{flag}");
        let rule = rule(&key).ok_or_else(|| format!("missing {creature} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{creature}")));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));
        assert!(active(&tracks).contains(&key.as_str()));
        let changes = catalogue
            .evaluate(
                catalogue.transition(&key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].before, -1);
        assert_eq!(changes[0].after, 1);
        tracks.insert(track, changes[0].after);
    }
    let prior = crate::quest::published_quest_pins::hash(
        b"8acd6fe89881104501808fa833169fcd09e67d205bb507260ace598c0760fdb5",
    );
    assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
    Ok(())
}

#[test]
fn kilmaresh_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("kilmaresh-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    for boss in ["bragrumol", "mozradek", "xogixath"] {
        let key = format!(
            "oteryn:quest-transition/crystalserver/kilmaresh/twelve/{boss}/creature_event_1"
        );
        let track = format!("oteryn:quest-progress/crystalserver/kilmaresh/twelve/{boss}");
        let rule = rule(&key).ok_or_else(|| format!("missing {boss} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{boss}")));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));
        assert!(!active(&BTreeMap::new()).contains(&key.as_str()));

        let mut tracks = BTreeMap::from([(track.clone(), 1)]);
        assert!(active(&tracks).contains(&key.as_str()));
        let changes = catalogue
            .evaluate(
                catalogue.transition(&key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].after, 2);
        tracks.insert(track, changes[0].after);
        assert!(!active(&tracks).contains(&key.as_str()));
    }
    Ok(())
}

#[test]
fn liquid_black_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("liquid-black-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let quest = "oteryn:quest.liquid_black_quest";
    let progress = "oteryn:quest-progress/deepling_bosses/deepling_status";
    let mut tracks = BTreeMap::new();
    for (boss, status) in [("jaul", 2), ("tanjis", 3), ("obujos", 4), ("jaul", 4)] {
        let key = format!("oteryn:quest-transition/liquid-black/{boss}-death");
        let flag = format!("oteryn:quest-progress/deepling_bosses/{boss}");
        let rule = rule(&key).ok_or_else(|| format!("missing {boss} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{boss}")));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));
        assert!(active(&tracks).contains(&key.as_str()));
        let transition = catalogue.transition(&key).ok_or("missing transition")?;
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks[progress], status);
        assert_eq!(tracks[&flag], 1);
    }
    let prior = crate::quest::published_quest_pins::hash(
        b"bc7dbd9fe4c0b359e6bbcb328266a29851425af32446b0b7e7894e5f0fdd6156",
    );
    assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
    Ok(())
}

#[test]
fn the_gravedigger_of_drefia_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("drefia-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let track = DREFIA_SERVANT_TRACK;
    let key = DREFIA_SERVANT_TRANSITION;
    let rule = rule(key).ok_or("missing Necromancer Servant death binding")?;
    assert!(rule.matches_creature("oteryn:creature.necromancer_servant"));
    assert!(rule.recipient([0, 0, 0], true));
    assert!(!rule.recipient([0, 0, 0], false));

    let mut tracks = BTreeMap::new();
    assert!(active(&tracks).contains(&key));
    let changes = catalogue
        .evaluate(
            catalogue.transition(key).ok_or("missing transition")?,
            &tracks,
            0,
        )
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].track, track);
    assert_eq!(changes[0].after, 1);
    tracks.insert(track.into(), changes[0].after);
    assert!(!active(&tracks).contains(&key));
    Ok(())
}

#[test]
fn the_rookie_guard_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("rookie-guard-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let stage = ROOKIE_GUARD_MISSION;
    let count = ROOKIE_GUARD_RAT_COUNT;
    let key = ROOKIE_GUARD_RAT_DEATH;
    let rule = rule(key).ok_or("missing Rat death binding")?;
    assert!(rule.matches_creature("oteryn:creature.rat"));
    assert!(rule.recipient_with_party([0, 0, 0], false, true));
    assert!(!rule.recipient_with_party([0, 0, 0], true, false));
    assert!(!active(&BTreeMap::new()).contains(&key));

    let transition = catalogue.transition(key).ok_or("missing transition")?;
    let mut tracks = BTreeMap::from([(stage.into(), 1), (count.into(), 0)]);
    for killed in 1..=5 {
        assert!(active(&tracks).contains(&key));
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks[stage], 1);
        assert_eq!(tracks[count], killed);
    }
    assert!(!active(&tracks).contains(&key));
    assert!(catalogue.evaluate(transition, &tracks, 0).is_err());
    let prior = crate::quest::published_quest_pins::hash(
        b"3228871815cf661480e977d2f8b776f5983d2a16bc116d3965f1a5d2917dc033",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue, ROOKIE_GUARD_QUEST, &prior).is_some()
    );
    Ok(())
}

#[test]
fn arbaziloth_hard_win_selects_one_counter_operation() {
    let mut tracks = BTreeMap::from([(HARD_KILLS.into(), 8), (DOOR.into(), 1)]);
    assert_eq!(arbaziloth_hard_counter(&tracks), Some(HARD_INCREMENT));
    tracks.insert(HARD_KILLS.into(), 9);
    assert_eq!(arbaziloth_hard_counter(&tracks), Some(HARD_UNLOCK));
    assert!(!active(&tracks).contains(&HARD_UNLOCK));
    tracks.insert(DOOR.into(), 2);
    assert_eq!(arbaziloth_hard_counter(&tracks), None);
    tracks.insert(HARD_KILLS.into(), 10);
    assert_eq!(arbaziloth_hard_counter(&tracks), None);
}

#[test]
fn black_knight_loads_the_avin_damage_objective() -> Result<(), String> {
    let catalogue = crate::quest::loader::load_embedded_quest_state("cq16-test")
        .map_err(|error| format!("{error:?}"))?;
    let track = "oteryn:quest-progress/quest/u8_1/secret_service/avinmission04";
    let transition =
        "oteryn:quest-transition/quest/u8_1/secret_service/avinmission04/creature_event_1";
    assert!(catalogue.catalogue().transition(transition).is_some());
    let binding = rule(transition).ok_or("Black Knight native death binding")?;
    assert_eq!(binding.creature, "oteryn:creature.black_knight");
    assert!(!binding.top_damage_only);
    assert!(binding.recipient([0, 0, -7], true));
    assert!(!binding.recipient([0, 0, -7], false));
    for value in [0, 1, 2, 3] {
        assert_eq!(
            binding.active(&BTreeMap::from([(track.into(), value)])),
            value == 1
        );
    }
    Ok(())
}

#[test]
fn ratmiral_source_death_binds_the_existing_damage_credit_transition() -> Result<(), String> {
    let catalogue = crate::quest::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let rule = rules()?
        .iter()
        .find(|rule| rule.matches_creature("oteryn:creature.ratmiral_blackwhiskers"))
        .ok_or("Ratmiral source death rule")?;
    assert_eq!(
        catalogue.catalogue().transition(&rule.transition),
        Some(&rule.transition()?)
    );
    let mut previous = catalogue.catalogue().transitions.clone();
    previous.insert(
        rule.transition.clone(),
        Rule::computed_predecessor(rule.transition()?),
    );
    let hash = crate::quest::definition_hash(&rule.quest, &catalogue.catalogue().tracks, &previous);
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue.catalogue(), &rule.quest, &hash)
            .is_some()
    );
    let reward = rule.outfit_reward.as_ref().ok_or("Rascoohan base reward")?;
    assert_eq!(reward.grant_key(0), "oteryn:outfit.rascoohan/quest-grant/0");
    assert_eq!(reward.addons, 0);
    assert_eq!(reward.sex, None);
    assert!(rule.recipient([0, 0, -7], true));
    assert!(!rule.recipient([0, 0, -7], false));
    assert!(rule.active(&BTreeMap::new()));
    assert!(rule.active(&BTreeMap::from([(rule.effects[0].track.clone(), 1)])));
    Ok(())
}

#[test]
fn q115_feaster_admits_generated_room_rules_and_poltergeist_base() -> Result<(), String> {
    use crate::quest::world_callbacks::EncounterPhase;

    let loaded = crate::quest::loader::load_embedded_quest_state("q115-feaster")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = crate::quest::world_callbacks::load_for(loaded.catalogue())?;
    let room_rules: Vec<_> = rules()?
        .iter()
        .filter(|rule| {
            rule.quest == "oteryn:quest.feaster_of_souls_quest"
                && rule
                    .transition
                    .starts_with("oteryn:quest-transition/native/feaster/")
        })
        .collect();
    assert_eq!(room_rules.len(), 8);
    for rule in room_rules {
        let source = rule.encounter_source.as_deref().ok_or("room source")?;
        let callback = callbacks
            .iter()
            .find(|row| row.key == source)
            .ok_or(source)?;
        let encounter = callback.effects.encounter.as_ref().ok_or(source)?;
        assert!(matches!(
            encounter.phase,
            Some(EncounterPhase::RoomDeaths { .. })
        ));
        assert_eq!(encounter.monsters[0].creature, rule.creature);
        assert!(loaded.catalogue().transition(&rule.transition).is_some());
        if let Some(base) = &rule.base_outfit {
            assert_eq!(base, "oteryn:outfit.poltergeist/quest-grant/0");
            assert!(rule.recipient([33805, 31504, -14], false));
            assert!(!rule.recipient([33805, 31504, -13], true));
            assert!(!rule.recipient([33817, 31504, -14], true));
        }
        if let Some(delay) = encounter.delayed_link_ms() {
            assert_eq!(delay, 20_000);
            assert_eq!(
                encounter.monsters[1].creature,
                "oteryn:creature.brother_worm"
            );
        }
    }
    Ok(())
}

#[test]
fn achievement_without_encounter_source_is_only_an_arena_sequence_death() -> Result<(), String> {
    let arena = serde_json::json!({
        "creature": "oteryn:creature.tirecz",
        "transition": "oteryn:quest-transition/new-frontier/mortal-combat-won",
        "define_transition": true,
        "encounter_only": true,
        "room": [33053, 31024, 33073, 31044, -3],
        "achievement": "oteryn:achievement/champion_of_chazorai",
        "effects": [{
            "track": "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline",
            "default": 0,
            "from": {"kind": "between", "value": 15, "maximum": 25},
            "set": 26
        }]
    });
    let parse = |value: serde_json::Value| -> Result<Rule, String> {
        let mut rule: Rule = serde_json::from_value(value).map_err(|error| error.to_string())?;
        rule.quest = "oteryn:quest.the_new_frontier_quest".into();
        Ok(rule)
    };
    validate_rule(&parse(arena.clone())?)?;
    for (field, value) in [
        ("encounter_only", serde_json::json!(false)),
        ("define_transition", serde_json::json!(false)),
        ("room", serde_json::Value::Null),
        ("requires_damage", serde_json::json!(true)),
        ("top_damage_only", serde_json::json!(true)),
        (
            "base_outfit",
            serde_json::json!("oteryn:outfit.x/quest-grant/0"),
        ),
    ] {
        let mut widened = arena.clone();
        widened[field] = value;
        let rule = parse(widened)?;
        assert!(validate_rule(&rule).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn herald_credits_shared_party_and_excludes_unrelated_damage() -> Result<(), &'static str> {
    let mut count = 0;
    for rule in rules()?
        .iter()
        .filter(|r| r.creature == "oteryn:creature.herald_of_fire")
    {
        count += 1;
        assert!(rule.recipient_with_party([32496, 32656, 15], false, true));
        assert!(!rule.recipient_with_party([32496, 32656, 15], true, false));
    }
    assert_eq!(count, 3);
    Ok(())
}

#[test]
fn royal_bounacean_victories_require_room_proof_and_second_win_preservation() -> Result<(), String>
{
    let prefix = "oteryn:quest-transition/royal-bounacean-advisor/";
    let first = rule(&format!("{prefix}first-victory")).ok_or("base victory")?;
    let preserved = rule(&format!("{prefix}preserved-victory")).ok_or("preserved victory")?;
    assert!(first.admits_protected_survivors(Some(false)));
    assert!(!first.admits_protected_survivors(None));
    assert!(!preserved.admits_protected_survivors(None));
    assert!(!preserved.admits_protected_survivors(Some(false)));
    assert!(preserved.admits_protected_survivors(Some(true)));
    assert!(!preserved.active(&BTreeMap::new()));
    let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        catalogue
            .catalogue()
            .transition(&preserved.transition)
            .is_some()
    );
    crate::quest::log::loader::load_embedded_quest_log(&catalogue)?;
    Ok(())
}

#[test]
fn poltergeist_prepare_death_received_transition_is_valid() -> Result<(), String> {
    // The rule table lives in oteryn-gameplay-content (prepare_death_reward.rs);
    // its durability test checks every row against the embedded catalogue.
    let catalogue = crate::quest::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = catalogue.catalogue();
    let transition =
        "oteryn:quest-transition/quest/u12_30/poltergeist_outfits/received/creature_event_1";
    let received = "oteryn:quest-progress/quest/u12_30/poltergeist_outfits/received";
    assert!(valid_prepare_death_transition(
        catalogue, transition, received
    ));
    assert!(!valid_prepare_death_transition(
        catalogue,
        transition,
        "oteryn:missing"
    ));
    let transition = catalogue
        .transition(transition)
        .ok_or("Received transition")?;
    let track = catalogue.track(received).ok_or("Received track")?;
    assert!(!transition.completes);
    assert_eq!(transition.effects.len(), 1);
    assert_eq!(transition.effects[0].track, track.key);
    assert_eq!(
        transition.effects[0].from,
        QuestComparison::Eq(track.initial)
    );
    assert_eq!(transition.effects[0].effect, QuestEffectKind::Set(1));
    Ok(())
}
use super::*;

const DREFIA_SERVANT_TRACK: &str =
    "oteryn:quest-progress/quest/u10_10/the_gravedigger_of_drefia/mission57";
const DREFIA_SERVANT_TRANSITION: &str =
    "oteryn:quest-transition/quest/u10_10/the_gravedigger_of_drefia/mission57/creature_event_1";
const ROOKIE_GUARD_QUEST: &str = "oteryn:quest.the_rookie_guard_quest";
const ROOKIE_GUARD_MISSION: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/mission03";
const ROOKIE_GUARD_RAT_COUNT: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/rat_kills";
const ROOKIE_GUARD_RAT_DEATH: &str =
    "oteryn:quest-transition/rookie-guard/rational-request-rat-death";

#[test]
fn renegade_orc_credit_depends_only_on_quest_door() {
    let door = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/quest_door";
    let questline = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/questline";
    let transition = "oteryn:quest-transition/uneasy-alliance/renegade-orc-death";
    let mut tracks = BTreeMap::from([(questline.into(), 2), (door.into(), 0)]);
    assert!(active(&tracks).contains(&transition));
    tracks.insert(door.into(), 1);
    assert!(!active(&tracks).contains(&transition));
}

#[test]
fn dark_trails_kill_credit_advances_stage() -> Result<(), String> {
    use crate::quest::dark_trails;
    let book = crate::quest::loader::load_embedded_quest_state("dark-trails-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    for (creature, event, mission, party) in [
        (
            "death_priest_shargon",
            "death-priest-shargon-death",
            "mission18",
            true,
        ),
        ("the_ravager", "the-ravager-death", "mission11", false),
    ] {
        let key = dark_trails::transition_key(event);
        let track = format!("{}{mission}", dark_trails::TRACK_PREFIX);
        let rule = rule(&key).ok_or_else(|| format!("missing {creature} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{creature}")));
        assert!(rule.recipient_with_party([0, 0, 0], !party, party));
        assert!(!rule.recipient_with_party([0, 0, 0], party, !party));

        let mut tracks = BTreeMap::new();
        assert!(active(&tracks).contains(&key.as_str()));
        let changes = catalogue
            .evaluate(
                catalogue.transition(&key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].before, -1);
        assert_eq!(changes[0].after, 1);
        tracks.insert(track, changes[0].after);
        assert!(!active(&tracks).contains(&key.as_str()));
    }
    let prior = crate::quest::published_quest_pins::hash(
        b"d5afbe8d80c2deea5f4b932f58c99c7fa9182eb792aa497fb136a36bdab21966",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue, dark_trails::QUEST, &prior).is_some()
    );
    Ok(())
}

#[test]
fn feaster_of_souls_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("feaster-of-souls-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let quest = "oteryn:quest.feaster_of_souls_quest";
    let mut tracks = BTreeMap::new();
    for (creature, flag) in [
        ("the_dread_maiden", "dread_maiden_killed"),
        ("the_fear_feaster", "fear_feaster_killed"),
        ("the_pale_worm", "pale_worm_killed"),
        ("the_unwelcome", "unwelcome_killed"),
    ] {
        let key = format!("oteryn:quest-transition/feaster-of-souls/{creature}-death");
        let track =
            format!("oteryn:quest-progress/crystalserver/quest/u12_30/feaster_of_souls/{flag}");
        let rule = rule(&key).ok_or_else(|| format!("missing {creature} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{creature}")));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));
        assert!(active(&tracks).contains(&key.as_str()));
        let changes = catalogue
            .evaluate(
                catalogue.transition(&key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].before, -1);
        assert_eq!(changes[0].after, 1);
        tracks.insert(track, changes[0].after);
    }
    let prior = crate::quest::published_quest_pins::hash(
        b"8acd6fe89881104501808fa833169fcd09e67d205bb507260ace598c0760fdb5",
    );
    assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
    Ok(())
}

#[test]
fn kilmaresh_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("kilmaresh-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    for boss in ["bragrumol", "mozradek", "xogixath"] {
        let key = format!(
            "oteryn:quest-transition/crystalserver/kilmaresh/twelve/{boss}/creature_event_1"
        );
        let track = format!("oteryn:quest-progress/crystalserver/kilmaresh/twelve/{boss}");
        let rule = rule(&key).ok_or_else(|| format!("missing {boss} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{boss}")));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));
        assert!(!active(&BTreeMap::new()).contains(&key.as_str()));

        let mut tracks = BTreeMap::from([(track.clone(), 1)]);
        assert!(active(&tracks).contains(&key.as_str()));
        let changes = catalogue
            .evaluate(
                catalogue.transition(&key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].after, 2);
        tracks.insert(track, changes[0].after);
        assert!(!active(&tracks).contains(&key.as_str()));
    }
    Ok(())
}

#[test]
fn liquid_black_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("liquid-black-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let quest = "oteryn:quest.liquid_black_quest";
    let progress = "oteryn:quest-progress/deepling_bosses/deepling_status";
    let mut tracks = BTreeMap::new();
    for (boss, status) in [("jaul", 2), ("tanjis", 3), ("obujos", 4), ("jaul", 4)] {
        let key = format!("oteryn:quest-transition/liquid-black/{boss}-death");
        let flag = format!("oteryn:quest-progress/deepling_bosses/{boss}");
        let rule = rule(&key).ok_or_else(|| format!("missing {boss} death binding"))?;
        assert!(rule.matches_creature(&format!("oteryn:creature.{boss}")));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));
        assert!(active(&tracks).contains(&key.as_str()));
        let transition = catalogue.transition(&key).ok_or("missing transition")?;
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks[progress], status);
        assert_eq!(tracks[&flag], 1);
    }
    let prior = crate::quest::published_quest_pins::hash(
        b"bc7dbd9fe4c0b359e6bbcb328266a29851425af32446b0b7e7894e5f0fdd6156",
    );
    assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
    Ok(())
}

#[test]
fn the_gravedigger_of_drefia_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("drefia-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let track = DREFIA_SERVANT_TRACK;
    let key = DREFIA_SERVANT_TRANSITION;
    let rule = rule(key).ok_or("missing Necromancer Servant death binding")?;
    assert!(rule.matches_creature("oteryn:creature.necromancer_servant"));
    assert!(rule.recipient([0, 0, 0], true));
    assert!(!rule.recipient([0, 0, 0], false));

    let mut tracks = BTreeMap::new();
    assert!(active(&tracks).contains(&key));
    let changes = catalogue
        .evaluate(
            catalogue.transition(key).ok_or("missing transition")?,
            &tracks,
            0,
        )
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].track, track);
    assert_eq!(changes[0].after, 1);
    tracks.insert(track.into(), changes[0].after);
    assert!(!active(&tracks).contains(&key));
    Ok(())
}

#[test]
fn the_rookie_guard_kill_credit_advances_stage() -> Result<(), String> {
    let book = crate::quest::loader::load_embedded_quest_state("rookie-guard-death-credit")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = book.catalogue();
    let stage = ROOKIE_GUARD_MISSION;
    let count = ROOKIE_GUARD_RAT_COUNT;
    let key = ROOKIE_GUARD_RAT_DEATH;
    let rule = rule(key).ok_or("missing Rat death binding")?;
    assert!(rule.matches_creature("oteryn:creature.rat"));
    assert!(rule.recipient_with_party([0, 0, 0], false, true));
    assert!(!rule.recipient_with_party([0, 0, 0], true, false));
    assert!(!active(&BTreeMap::new()).contains(&key));

    let transition = catalogue.transition(key).ok_or("missing transition")?;
    let mut tracks = BTreeMap::from([(stage.into(), 1), (count.into(), 0)]);
    for killed in 1..=5 {
        assert!(active(&tracks).contains(&key));
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks[stage], 1);
        assert_eq!(tracks[count], killed);
    }
    assert!(!active(&tracks).contains(&key));
    assert!(catalogue.evaluate(transition, &tracks, 0).is_err());
    let prior = crate::quest::published_quest_pins::hash(
        b"3228871815cf661480e977d2f8b776f5983d2a16bc116d3965f1a5d2917dc033",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue, ROOKIE_GUARD_QUEST, &prior).is_some()
    );
    Ok(())
}

#[test]
fn arbaziloth_hard_win_selects_one_counter_operation() {
    let mut tracks = BTreeMap::from([(HARD_KILLS.into(), 8), (DOOR.into(), 1)]);
    assert_eq!(arbaziloth_hard_counter(&tracks), Some(HARD_INCREMENT));
    tracks.insert(HARD_KILLS.into(), 9);
    assert_eq!(arbaziloth_hard_counter(&tracks), Some(HARD_UNLOCK));
    assert!(!active(&tracks).contains(&HARD_UNLOCK));
    tracks.insert(DOOR.into(), 2);
    assert_eq!(arbaziloth_hard_counter(&tracks), None);
    tracks.insert(HARD_KILLS.into(), 10);
    assert_eq!(arbaziloth_hard_counter(&tracks), None);
}

#[test]
fn black_knight_loads_the_avin_damage_objective() -> Result<(), String> {
    let catalogue = crate::quest::loader::load_embedded_quest_state("cq16-test")
        .map_err(|error| format!("{error:?}"))?;
    let track = "oteryn:quest-progress/quest/u8_1/secret_service/avinmission04";
    let transition =
        "oteryn:quest-transition/quest/u8_1/secret_service/avinmission04/creature_event_1";
    assert!(catalogue.catalogue().transition(transition).is_some());
    let binding = rule(transition).ok_or("Black Knight native death binding")?;
    assert_eq!(binding.creature, "oteryn:creature.black_knight");
    assert!(!binding.top_damage_only);
    assert!(binding.recipient([0, 0, -7], true));
    assert!(!binding.recipient([0, 0, -7], false));
    for value in [0, 1, 2, 3] {
        assert_eq!(
            binding.active(&BTreeMap::from([(track.into(), value)])),
            value == 1
        );
    }
    Ok(())
}

#[test]
fn ratmiral_source_death_binds_the_existing_damage_credit_transition() -> Result<(), String> {
    let catalogue = crate::quest::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let rule = rules()?
        .iter()
        .find(|rule| rule.matches_creature("oteryn:creature.ratmiral_blackwhiskers"))
        .ok_or("Ratmiral source death rule")?;
    assert_eq!(
        catalogue.catalogue().transition(&rule.transition),
        Some(&rule.transition()?)
    );
    let mut previous = catalogue.catalogue().transitions.clone();
    previous.insert(
        rule.transition.clone(),
        Rule::computed_predecessor(rule.transition()?),
    );
    let hash = crate::quest::definition_hash(&rule.quest, &catalogue.catalogue().tracks, &previous);
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue.catalogue(), &rule.quest, &hash)
            .is_some()
    );
    let reward = rule.outfit_reward.as_ref().ok_or("Rascoohan base reward")?;
    assert_eq!(reward.grant_key(0), "oteryn:outfit.rascoohan/quest-grant/0");
    assert_eq!(reward.addons, 0);
    assert_eq!(reward.sex, None);
    assert!(rule.recipient([0, 0, -7], true));
    assert!(!rule.recipient([0, 0, -7], false));
    assert!(rule.active(&BTreeMap::new()));
    assert!(rule.active(&BTreeMap::from([(rule.effects[0].track.clone(), 1)])));
    Ok(())
}

#[test]
fn q115_feaster_admits_generated_room_rules_and_poltergeist_base() -> Result<(), String> {
    use crate::quest::world_callbacks::EncounterPhase;

    let loaded = crate::quest::loader::load_embedded_quest_state("q115-feaster")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = crate::quest::world_callbacks::load_for(loaded.catalogue())?;
    let room_rules: Vec<_> = rules()?
        .iter()
        .filter(|rule| {
            rule.quest == "oteryn:quest.feaster_of_souls_quest"
                && rule
                    .transition
                    .starts_with("oteryn:quest-transition/native/feaster/")
        })
        .collect();
    assert_eq!(room_rules.len(), 8);
    for rule in room_rules {
        let source = rule.encounter_source.as_deref().ok_or("room source")?;
        let callback = callbacks
            .iter()
            .find(|row| row.key == source)
            .ok_or(source)?;
        let encounter = callback.effects.encounter.as_ref().ok_or(source)?;
        assert!(matches!(
            encounter.phase,
            Some(EncounterPhase::RoomDeaths { .. })
        ));
        assert_eq!(encounter.monsters[0].creature, rule.creature);
        assert!(loaded.catalogue().transition(&rule.transition).is_some());
        if let Some(base) = &rule.base_outfit {
            assert_eq!(base, "oteryn:outfit.poltergeist/quest-grant/0");
            assert!(rule.recipient([33805, 31504, -14], false));
            assert!(!rule.recipient([33805, 31504, -13], true));
            assert!(!rule.recipient([33817, 31504, -14], true));
        }
        if let Some(delay) = encounter.delayed_link_ms() {
            assert_eq!(delay, 20_000);
            assert_eq!(
                encounter.monsters[1].creature,
                "oteryn:creature.brother_worm"
            );
        }
    }
    Ok(())
}

#[test]
fn achievement_without_encounter_source_is_only_an_arena_sequence_death() -> Result<(), String> {
    let arena = serde_json::json!({
        "creature": "oteryn:creature.tirecz",
        "transition": "oteryn:quest-transition/new-frontier/mortal-combat-won",
        "define_transition": true,
        "encounter_only": true,
        "room": [33053, 31024, 33073, 31044, -3],
        "achievement": "oteryn:achievement/champion_of_chazorai",
        "effects": [{
            "track": "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline",
            "default": 0,
            "from": {"kind": "between", "value": 15, "maximum": 25},
            "set": 26
        }]
    });
    let parse = |value: serde_json::Value| -> Result<Rule, String> {
        let mut rule: Rule = serde_json::from_value(value).map_err(|error| error.to_string())?;
        rule.quest = "oteryn:quest.the_new_frontier_quest".into();
        Ok(rule)
    };
    validate_rule(&parse(arena.clone())?)?;
    for (field, value) in [
        ("encounter_only", serde_json::json!(false)),
        ("define_transition", serde_json::json!(false)),
        ("room", serde_json::Value::Null),
        ("requires_damage", serde_json::json!(true)),
        ("top_damage_only", serde_json::json!(true)),
        (
            "base_outfit",
            serde_json::json!("oteryn:outfit.x/quest-grant/0"),
        ),
    ] {
        let mut widened = arena.clone();
        widened[field] = value;
        let rule = parse(widened)?;
        assert!(validate_rule(&rule).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn herald_credits_shared_party_and_excludes_unrelated_damage() -> Result<(), &'static str> {
    let mut count = 0;
    for rule in rules()?
        .iter()
        .filter(|r| r.creature == "oteryn:creature.herald_of_fire")
    {
        count += 1;
        assert!(rule.recipient_with_party([32496, 32656, 15], false, true));
        assert!(!rule.recipient_with_party([32496, 32656, 15], true, false));
    }
    assert_eq!(count, 3);
    Ok(())
}

#[test]
fn royal_bounacean_victories_require_room_proof_and_second_win_preservation() -> Result<(), String>
{
    let prefix = "oteryn:quest-transition/royal-bounacean-advisor/";
    let first = rule(&format!("{prefix}first-victory")).ok_or("base victory")?;
    let preserved = rule(&format!("{prefix}preserved-victory")).ok_or("preserved victory")?;
    assert!(first.admits_protected_survivors(Some(false)));
    assert!(!first.admits_protected_survivors(None));
    assert!(!preserved.admits_protected_survivors(None));
    assert!(!preserved.admits_protected_survivors(Some(false)));
    assert!(preserved.admits_protected_survivors(Some(true)));
    assert!(!preserved.active(&BTreeMap::new()));
    let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        catalogue
            .catalogue()
            .transition(&preserved.transition)
            .is_some()
    );
    crate::quest::log::loader::load_embedded_quest_log(&catalogue)?;
    Ok(())
}

#[test]
fn poltergeist_prepare_death_received_transition_is_valid() -> Result<(), String> {
    // The rule table lives in oteryn-gameplay-content (prepare_death_reward.rs);
    // its durability test checks every row against the embedded catalogue.
    let catalogue = crate::quest::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = catalogue.catalogue();
    let transition =
        "oteryn:quest-transition/quest/u12_30/poltergeist_outfits/received/creature_event_1";
    let received = "oteryn:quest-progress/quest/u12_30/poltergeist_outfits/received";
    assert!(valid_prepare_death_transition(
        catalogue, transition, received
    ));
    assert!(!valid_prepare_death_transition(
        catalogue,
        transition,
        "oteryn:missing"
    ));
    let transition = catalogue
        .transition(transition)
        .ok_or("Received transition")?;
    let track = catalogue.track(received).ok_or("Received track")?;
    assert!(!transition.completes);
    assert_eq!(transition.effects.len(), 1);
    assert_eq!(transition.effects[0].track, track.key);
    assert_eq!(
        transition.effects[0].from,
        QuestComparison::Eq(track.initial)
    );
    assert_eq!(transition.effects[0].effect, QuestEffectKind::Set(1));
    Ok(())
}

#[test]
fn a_mount_reward_belongs_to_every_damaging_player_once() -> Result<(), String> {
    let track = "oteryn:quest-progress/quest/u12_60/apirates_tail/tentugly_killed";
    let tentugly = serde_json::json!({
        "creature": "oteryn:creature.tentugly_s_head",
        "transition":
            "oteryn:quest-transition/quest/u12_60/apirates_tail/tentugly_killed/creature_event_3",
        "define_transition": false,
        "mount_reward": "oteryn:content.mount.krakoloss",
        "achievement": "oteryn:achievement/release_the_kraken",
        "effects": [{
            "track": track,
            "default": 0,
            "from": {"kind": "lt", "value": 1},
            "set": 1
        }]
    });
    let parse = |value: serde_json::Value| -> Result<Rule, String> {
        let mut rule: Rule = serde_json::from_value(value).map_err(|error| error.to_string())?;
        rule.quest = "oteryn:quest.a_pirates_tail".into();
        Ok(rule)
    };
    let rule = parse(tentugly.clone())?;
    validate_rule(&rule)?;
    // The row a content file needs is the transition the catalogue already carries.
    let loaded = crate::quest::loader::load_embedded_quest_state("tentugly-test")
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        loaded.catalogue().transition(&rule.transition),
        Some(&rule.transition()?)
    );
    assert!(rule.recipient([0, 0, -7], true));
    assert!(!rule.recipient([0, 0, -7], false));
    assert!(rule.active(&BTreeMap::new()));
    assert!(!rule.active(&BTreeMap::from([(track.into(), 1)])));
    for (field, value) in [
        ("mount_reward", serde_json::json!("oteryn:outfit.x")),
        ("top_damage_only", serde_json::json!(true)),
        ("encounter_only", serde_json::json!(true)),
        ("room", serde_json::json!([1, 1, 2, 2, -7])),
    ] {
        let mut widened = tentugly.clone();
        widened[field] = value;
        assert!(validate_rule(&parse(widened)?).is_err(), "{field}");
    }
    Ok(())
}
