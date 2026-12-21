//! QUEST-CAT-BOOT-1 (ARCH-QUEST-WIRING-PACKETS-1 §1.1-§1.3): the node loads the embedded quest
//! state catalogue at boot for its served content revision, refuses boot on a malformed
//! document, and keeps `Computed` transitions refused `NOT_SUPPORTED`. Every expected count is
//! taken from the committed document and the loaded catalogue, never from constants.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Arc;

use crate::node::serve::{BootError, check_chest_quest_transitions, load_quest_catalogue};
use oteryn_gameplay_quests::quest::loader::{load_embedded_quest_state, parse_quest_state};
use oteryn_gameplay_quests::quest::{QuestRefusal, QuestStateCatalogue};

type TestResult = Result<(), Box<dyn Error>>;

const DOCUMENT: &str = include_str!("../../../content/quests/missions/quest-state.json");

/// A served content revision as `readiness.content_revision` declares it; boot loads the
/// catalogue for the node's declared revision (D634), here the WP5 qualification's.
fn served_revision() -> &'static str {
    "content-s3b-1"
}

/// The catalogue and event line exactly as `boot_and_serve` loads them.
fn boot_catalogue() -> Result<(Arc<QuestStateCatalogue>, String), Box<dyn Error>> {
    load_quest_catalogue(
        |revision| {
            load_embedded_quest_state(revision)
                .inspect_err(|error| eprintln!("embedded quest state: {error:?}"))
        },
        served_revision(),
    )
    .map(|(catalogue, _, event)| (catalogue, event))
    .map_err(|error| format!("{error:?}").into())
}

/// The committed document's transitions, read independently of the loader.
fn document_transitions() -> Result<Vec<serde_json::Value>, Box<dyn Error>> {
    let document: serde_json::Value = serde_json::from_str(DOCUMENT)?;
    let quests = document["quests"].as_array().ok_or("quests")?;
    let mut transitions = Vec::new();
    for quest in quests {
        transitions.extend(
            quest["transitions"]
                .as_array()
                .ok_or("transitions")?
                .clone(),
        );
    }
    Ok(transitions)
}

fn effects(transition: &serde_json::Value) -> Result<&Vec<serde_json::Value>, Box<dyn Error>> {
    Ok(transition["effects"].as_array().ok_or("effects")?)
}

fn explicit_computed(effect: &serde_json::Value) -> bool {
    effect["effect"]["op"] == "COMPUTED" || effect["effect"]["kind"] == "COMPUTED"
}

fn inexact(effect: &serde_json::Value) -> bool {
    effect["from_exact"] == false
}

/// The value of `field=` in the boot event line.
fn event_field(line: &str, field: &str) -> Result<usize, Box<dyn Error>> {
    let prefix = format!("{field}=");
    let value = line
        .split(' ')
        .find_map(|part| part.strip_prefix(prefix.as_str()))
        .ok_or_else(|| format!("{field} missing from {line}"))?;
    Ok(value.parse()?)
}

#[test]
fn a_malformed_quest_document_refuses_boot() {
    for text in [
        "",
        "{",
        "{}",
        r#"{"schema":"OTERYN_QUEST_STATE_LOWERING/v0"}"#,
    ] {
        let refused = load_quest_catalogue(
            |revision| parse_quest_state(text, revision),
            served_revision(),
        );
        assert!(
            matches!(
                refused,
                Err(BootError::ContentActivation("quest state catalogue"))
            ),
            "{text:?} must refuse boot"
        );
    }
}

#[test]
fn the_boot_catalogue_is_the_served_content_revision() -> TestResult {
    let (catalogue, line) = boot_catalogue()?;
    assert_eq!(catalogue.content_revision(), served_revision());
    assert!(line.starts_with("event=quest_catalogue state=loaded "));
    assert!(line.contains(&format!("content_revision={} ", served_revision())));
    Ok(())
}

#[test]
fn the_boot_catalogue_admits_world_contribution_callbacks() -> TestResult {
    use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks, world_contributions};

    let (catalogue, _) = boot_catalogue()?;
    let pumps = world_callbacks::load_for(&catalogue)?;
    for direction in ["north", "middle", "south"] {
        let key = format!("oteryn:quest-callback/authored-awash-pump-{direction}");
        assert!(catalogue.transition(&key).is_some(), "{key}");
        let pump = pumps
            .iter()
            .find(|callback| callback.key == key)
            .ok_or(key)?;
        assert_eq!(world_contributions::pump_coal(pump), Some(1));
    }
    let donation = "oteryn:quest-reward/authored/steamship/donation";
    let rewards = reward_callbacks::offered_for(&catalogue)?;
    assert!(catalogue.transition(donation).is_some(), "{donation}");
    let reward = rewards
        .iter()
        .find(|callback| callback.key == donation)
        .ok_or(donation)?;
    assert_eq!(world_contributions::ship_coal(reward), Some(1));
    Ok(())
}

#[test]
fn the_boot_catalogue_registers_guarded_quest_dialogue_topics() -> TestResult {
    use oteryn_gameplay_quests::quest::reward_callbacks;

    let (catalogue, _) = boot_catalogue()?;
    let offered = reward_callbacks::offered_for(&catalogue)?;
    for (suffix, topic, next_topic) in [
        ("new-frontier/project", 0, 1),
        ("new-frontier/briefing", 1, 2),
        ("new-frontier/briefing-long", 1, 2),
        ("new-frontier/bait-offer", 0, 1),
        ("new-frontier/bait-replacement-offer", 0, 2),
        ("new-frontier/peace-offer", 0, 10),
        ("new-frontier/ask-humgolf", 0, 1),
        ("new-frontier/ask-wyrdin", 0, 1),
        ("new-frontier/ask-angus", 0, 1),
        ("new-frontier/ask-telas", 0, 1),
        ("new-frontier/ask-king_tibianus", 0, 1),
        ("to-blind-the-enemy/offer", 0, 1),
    ] {
        let key = format!("oteryn:quest-reward/{suffix}");
        let callback = offered.iter().find(|c| c.key == key).ok_or(key.clone())?;
        assert_eq!(
            (callback.topic, callback.next_topic),
            (topic, next_topic),
            "{key}"
        );
        assert_eq!(
            callback.requires_premium,
            suffix.starts_with("new-frontier/"),
            "{key}"
        );
        let transition = catalogue.transition(&key).ok_or(key.clone())?;
        assert!(!transition.completes, "{key}");
        let stored = callback
            .storage
            .iter()
            .map(|guard| (guard.track.clone(), guard.minimum))
            .collect();
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|error| format!("{key}: {error:?}"))?;
        assert!(!changes.is_empty(), "{key} must retain its storage guard");
        assert!(
            changes.iter().all(|change| change.before == change.after),
            "{key}"
        );
    }
    Ok(())
}

#[test]
fn the_boot_binding_parser_rejects_effects_on_a_guarded_quest_prompt() -> TestResult {
    use oteryn_gameplay_quests::quest::authored_bindings::Bindings;
    use serde_json::json;

    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../content/quests/authored-bindings/the-new-frontier.json"
    ))?;
    for (field, value) in [
        (
            "give",
            json!({"item": "oteryn:item.tibia.i3031", "count": 1}),
        ),
        ("completes", json!(true)),
        ("next_topic", json!(0)),
    ] {
        let mut document = source.clone();
        let callback = &mut document["quests"][0]["stages"][0]["trigger"]["callback"];
        assert_eq!(callback["key"], "oteryn:quest-reward/new-frontier/project");
        callback[field] = value;
        let result = Bindings::parse(&serde_json::to_vec(&document)?);
        assert_eq!(
            result.err().as_deref(),
            Some("invalid reward callback oteryn:quest-reward/new-frontier/project"),
            "{field} must not pass as a guarded topic change"
        );
    }
    Ok(())
}

/// TASKBOARD-1: boot serves the code-built weekly Task Board quest beside the lowered quests.
#[test]
fn the_boot_catalogue_carries_the_task_board_quest() -> TestResult {
    use oteryn_gameplay_quests::quest::task_board;
    let (catalogue, _) = boot_catalogue()?;
    assert!(catalogue.definition_hash(task_board::QUEST).is_some());
    for number in 1..=u8::try_from(task_board::TASKS.len())? {
        for key in [
            task_board::select_transition(number),
            task_board::kill_transition(number),
            task_board::claim_transition(number),
        ] {
            assert!(catalogue.transition(&key).is_some(), "{key}");
        }
    }
    Ok(())
}

#[test]
fn the_accepted_package_revision_is_no_quest_revision() {
    // §1.2 named `content::accepted::REVISIONS[0]`; its `/` is no valid quest or Character
    // revision, so boot binds the declared served revision instead (D634).
    let refused = load_quest_catalogue(
        load_embedded_quest_state,
        crate::content::accepted::REVISIONS[0],
    );
    assert!(matches!(
        refused,
        Err(BootError::ContentActivation("quest state catalogue"))
    ));
}

#[test]
fn computed_transitions_refuse_and_the_event_line_counts_them() -> TestResult {
    let (catalogue, line) = boot_catalogue()?;
    let transitions = document_transitions()?;
    let document: serde_json::Value = serde_json::from_str(DOCUMENT)?;
    let mut refused = 0;
    let mut explicit = 0;
    let mut inexact_effects = 0;
    let grizzly_tracks = oteryn_gameplay_quests::quest::grizzly_adams::storage_keys();
    for transition in &transitions {
        let key = transition["key"].as_str().ok_or("key")?;
        let computed = effects(transition)?
            .iter()
            .any(|effect| explicit_computed(effect) || inexact(effect));
        // The event line counts raw SOURCE effects, including owner-excluded quests.
        refused += usize::from(computed);
        for effect in effects(transition)? {
            explicit += usize::from(explicit_computed(effect));
            inexact_effects += usize::from(inexact(effect));
        }
        if transition["quest"] == "oteryn:quest.dawnport_quest" {
            assert!(catalogue.transition(key).is_none(), "{key}");
            continue;
        }
        let loaded = catalogue.transition(key).ok_or(key.to_owned())?;
        let not_supported =
            catalogue.evaluate(loaded, &BTreeMap::new(), 0) == Err(QuestRefusal::NotSupported);
        // W15c fences the old single-write Grizzly fragments behind its compound
        // owner. The event line still counts the original lowered SOURCE document.
        let grizzly_fragment = transition["quest"]
            == oteryn_gameplay_quests::quest::grizzly_adams::QUEST
            && effects(transition)?.iter().any(|effect| {
                effect["track"]
                    .as_str()
                    .is_some_and(|track| grizzly_tracks.iter().any(|owned| owned == track))
            });
        // A native death rule may refine a SOURCE-computed transition into an exact one.
        let refined = oteryn_gameplay_quests::quest::source_deaths::rule(key)
            .is_some_and(|rule| rule.refines_computed());
        assert_eq!(
            not_supported,
            (computed && !refined) || grizzly_fragment,
            "{key}"
        );
    }
    assert!(refused > 0 && explicit > 0 && inexact_effects > 0);
    assert_eq!(
        event_field(&line, "quests")?,
        document["quests"].as_array().ok_or("quests")?.len()
    );
    assert_eq!(event_field(&line, "transitions")?, transitions.len());
    assert_eq!(event_field(&line, "not_supported")?, refused);
    assert_eq!(event_field(&line, "not_supported_explicit")?, explicit);
    assert_eq!(
        event_field(&line, "not_supported_inexact")?,
        inexact_effects
    );
    Ok(())
}

#[test]
fn an_exact_transition_of_the_boot_catalogue_applies() -> TestResult {
    let (catalogue, _) = boot_catalogue()?;
    let mut applied = 0;
    for transition in document_transitions()? {
        let key = transition["key"].as_str().ok_or("key")?;
        if transition["quest"] == "oteryn:quest.dawnport_quest" {
            assert!(catalogue.transition(key).is_none(), "{key}");
            continue;
        }
        let loaded = catalogue.transition(key).ok_or(key.to_owned())?;
        if let Ok(changes) = catalogue.evaluate(loaded, &BTreeMap::new(), 0) {
            assert_eq!(changes.len(), loaded.effects.len(), "{key}");
            applied += 1;
        }
    }
    assert!(
        applied > 0,
        "no exact transition applies from the initial values"
    );
    Ok(())
}

/// CHEST-QUEST-BIND-1 (§0.1, §1.5): the entry room's activated content with its one reward chest
/// injected, as boot builds it, and that chest's placement key.
fn entry_chest_content() -> Result<
    (
        crate::content::CanonicalReferencePlayableContent,
        crate::content::PlacementKey,
    ),
    Box<dyn Error>,
> {
    use crate::interaction_chest_use::{entry_chest, with_entry_chest};
    let mut bytes = [0x45_u8; 16];
    bytes[6] = 0x75;
    bytes[8] = 0x85;
    let world = crate::foundation::WorldId::decode(&bytes)?;
    let room =
        crate::content::qualify_native_entry_room(world).map_err(|error| format!("{error:?}"))?;
    let content = with_entry_chest(room.door()).map_err(|error| format!("{error:?}"))?;
    let placement = crate::content::PlacementKey::new(entry_chest::PLACEMENT)
        .map_err(|error| format!("{error:?}"))?;
    Ok((content, placement))
}

/// A constructed chest transition of the committed document.
fn document_chest_transition() -> Result<String, Box<dyn Error>> {
    document_transitions()?
        .iter()
        .filter_map(|transition| transition["key"].as_str())
        .find(|key| key.starts_with("oteryn:quest-transition/") && key.ends_with("/chest"))
        .map(str::to_owned)
        .ok_or_else(|| "no constructed chest transition in the document".into())
}

/// Bind `transition` to the entry chest's placement, as the generated reward claims bind the
/// Beregar chests.
fn bind_entry_chest(
    content: &mut crate::content::CanonicalReferencePlayableContent,
    transition: Option<String>,
) -> TestResult {
    use crate::content::ReferenceDefinitionKind;
    for definition in &mut content.definitions {
        if let ReferenceDefinitionKind::RewardClaim(claim) = &mut definition.kind {
            for entry in &mut claim.placements {
                entry.quest_transition = transition.clone();
            }
        }
    }
    Ok(())
}

#[test]
fn the_entry_chest_stays_unbound_and_boots() -> TestResult {
    let (catalogue, _) = boot_catalogue()?;
    let (content, placement) = entry_chest_content()?;
    let resolved = crate::interaction_chest_use::resolve_chest(&content, &placement)
        .map_err(|error| format!("{error}"))?;
    assert_eq!(resolved.quest_transition, None);
    check_chest_quest_transitions(&content, &catalogue).map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn a_bound_chest_resolves_its_transition_and_boots() -> TestResult {
    let (catalogue, _) = boot_catalogue()?;
    let key = document_chest_transition()?;
    let (mut content, placement) = entry_chest_content()?;
    bind_entry_chest(&mut content, Some(key.clone()))?;
    let resolved = crate::interaction_chest_use::resolve_chest(&content, &placement)
        .map_err(|error| format!("{error}"))?;
    assert_eq!(resolved.quest_transition.as_deref(), Some(key.as_str()));
    check_chest_quest_transitions(&content, &catalogue).map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn a_chest_transition_the_catalogue_lacks_refuses_boot() -> TestResult {
    let (catalogue, _) = boot_catalogue()?;
    let (mut content, _) = entry_chest_content()?;
    bind_entry_chest(
        &mut content,
        Some("oteryn:quest-transition/no-such-marker/chest".to_owned()),
    )?;
    assert!(matches!(
        check_chest_quest_transitions(&content, &catalogue),
        Err(BootError::ContentActivation(
            "reward claim quest transition not in the quest catalogue"
        ))
    ));
    Ok(())
}
