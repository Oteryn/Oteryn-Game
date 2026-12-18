//! Compose QUEST-CONTENT-2 journals against the existing admitted state catalogue.
//! Unsupported source bindings are recorded explicitly, never approximated.

use serde::Deserialize;
use std::collections::BTreeMap;

use super::super::loader::LoweredQuestState;
use super::journal_source::{Journal, track};
use super::source_texts::SourceTexts;

#[path = "expeditions.rs"]
mod expeditions;
use super::{
    JournalPiece, JournalText, QuestJournal, QuestLogCatalogue, QuestLogContent, QuestLogKind,
    QuestLogMission, QuestLogQuest,
};

const APE_CITY: &str = "oteryn:quest.the_ape_city_quest";
const APE_CITY_STAGE: &str = "oteryn:quest-progress/chosen/ape-city/stage";

const FORMAL_DRESS: &str = "oteryn:quest.formal_dress_outfits_quest";
const FORMAL_DRESS_PROGRAMME: &str = "oteryn:quest-progress/questpc7/formal/programme";

const QUESTS: &str = include_str!(
    "../../../../../../tools/content-schema/quest-authoring/samples/questlog/quests.json"
);
const TEXTS: &str = include_str!(
    "../../../../../../tools/content-schema/quest-authoring/samples/source_texts/source_texts.json"
);

/// CP 2026-10-22: content without an admitted track/ordered binding is excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogExclusion {
    pub quest: String,
    pub mission: Option<String>,
    pub reason: &'static str,
}

/// Runtime content plus the fact-only boot audit of excluded source entries.
pub struct LoadedQuestLog {
    pub content: QuestLogContent,
    pub exclusions: Vec<QuestLogExclusion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    quests: Vec<Quest>,
}

#[derive(Deserialize)]
struct Quest {
    identity: Identity,
    display_name: String,
    kind: String,
    shown_in_quest_log: bool,
    start: Option<Start>,
    #[serde(default)]
    hide_when_completed: bool,
    #[serde(default)]
    missions: Vec<Mission>,
}

#[derive(Deserialize)]
struct Identity {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    progress: String,
    at_least: i64,
}

#[derive(Deserialize)]
struct Mission {
    key: String,
    name: String,
    progress: String,
    start_value: i64,
    end_value: i64,
    journal: Journal,
}

/// Load the merged journal sources without adding tracks, writers or content pins.
pub fn load_embedded_quest_log(lowered: &LoweredQuestState) -> Result<LoadedQuestLog, String> {
    parse(QUESTS, TEXTS, lowered)
}

fn formal_dress_journal(title: String) -> QuestLogQuest {
    use super::JournalText;

    // The source script has no journal. The admitted exhibition programme
    // starts when the king accepts the commission and ends at his final report.
    QuestLogQuest {
        key: FORMAL_DRESS.into(),
        title,
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((FORMAL_DRESS_PROGRAMME.into(), 0)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "The Anniversary Exhibition".into(),
            track: FORMAL_DRESS_PROGRAMME.into(),
            start_value: 0,
            end_value: 5,
            journal: QuestJournal::PerStage(
                [
                    (0, "Visit the anniversary exhibition."),
                    (1, "Use the display to claim your Formal Dress."),
                    (2, "Ask the king for a Brass Button."),
                    (
                        3,
                        "Attach the Brass Button, then ask the king for a Decorative Plume.",
                    ),
                    (
                        4,
                        "Attach the Decorative Plume, then report back to the king.",
                    ),
                    (5, "You completed the exhibition and earned Sharp Dressed."),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    }
}

fn magic_sword_journal() -> QuestLogQuest {
    use super::JournalText;

    const CHOSEN: &str = "oteryn:quest-progress/chosen/magic_sword";
    const AUTHORED: &str = "oteryn:quest-progress/authored/magic_sword_quest";
    let mission = |name: &str, track: String, start_value, end_value, text: &str| QuestLogMission {
        name: name.into(),
        track,
        start_value,
        end_value,
        journal: QuestJournal::Fixed(JournalText::Text(text.into())),
    };
    QuestLogQuest {
        key: "oteryn:quest.authored.magic_sword_quest".into(),
        title: "Magic Sword Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((format!("{CHOSEN}/stage"), 1)),
        hide_when_completed: false,
        missions: vec![
            mission(
                "Mintwallin Vault",
                format!("{CHOSEN}/entry"),
                1,
                1,
                "Find the southern Mintwallin vault entrance.",
            ),
            mission(
                "Upper Chamber",
                format!("{CHOSEN}/upper"),
                0,
                2,
                "Defeat the two Demons in the upper chamber.",
            ),
            mission(
                "Fire Corridor",
                format!("{CHOSEN}/passage"),
                1,
                1,
                "Descend through the western hole and open the fire corridor.",
            ),
            mission(
                "Lower Vault",
                format!("{CHOSEN}/lower"),
                0,
                4,
                "Defeat the four Demons guarding the lower vault.",
            ),
            mission(
                "Northern Chest",
                format!("{AUTHORED}/s5"),
                0,
                1,
                "Open the northern chest for the wand and first armour set.",
            ),
            mission(
                "Southern Chest",
                format!("{AUTHORED}/s6"),
                0,
                1,
                "Open the southern chest for the sword and second armour set.",
            ),
        ],
    }
}

fn parse(quests: &str, texts: &str, lowered: &LoweredQuestState) -> Result<LoadedQuestLog, String> {
    let document: Document = serde_json::from_str(quests).map_err(|e| e.to_string())?;
    let texts = SourceTexts::parse(texts)?;
    let mut entries = Vec::new();
    let mut exclusions = Vec::new();
    let mut sea_serpent_missions = Vec::new();
    let playable = super::playable_journals::entries();
    for quest in document.quests {
        let source = quest
            .identity
            .key
            .split_once(":quest/")
            .map(|(_, key)| key)
            .ok_or("foreign journal quest")?;
        let key = format!("oteryn:quest.{source}");
        if let Some(journal) = playable.iter().find(|journal| journal.key == key) {
            entries.push(journal.clone());
            continue;
        }
        if key == super::super::crystal_warlord::QUEST
            && lowered.catalogue().definition_hash(&key).is_some()
        {
            entries.push(super::super::crystal_warlord::journal());
            continue;
        }
        if key == FORMAL_DRESS && lowered.catalogue().track(FORMAL_DRESS_PROGRAMME).is_some() {
            entries.push(formal_dress_journal(quest.display_name));
            continue;
        }
        if key == "oteryn:quest.nightmare_isles_mini_world_change"
            && let Some(entry) = nightmare_isles_journal(lowered, &key, &quest.display_name)
        {
            entries.push(entry);
            continue;
        }
        if let Some(mission) = native_single_mission(lowered, &key) {
            entries.push(QuestLogQuest {
                title: quest.display_name,
                key,
                kind: QuestLogKind::Storyline,
                shown_in_quest_log: true,
                start: Some((mission.track.clone(), mission.start_value)),
                hide_when_completed: false,
                missions: vec![mission],
            });
            continue;
        }
        let kind = match quest.kind.as_str() {
            "storyline" => QuestLogKind::Storyline,
            "reward_only" => QuestLogKind::RewardOnly,
            "script_only" => QuestLogKind::ScriptOnly,
            _ => return Err("unknown journal quest kind".into()),
        };
        let ape_city_stage = key == APE_CITY
            && lowered
                .catalogue()
                .track(APE_CITY_STAGE)
                .is_some_and(|track| track.quest == key && track.min == 0 && track.max == 15);
        let start = if ape_city_stage {
            Some((APE_CITY_STAGE.into(), 1))
        } else if key == super::super::grizzly_adams::QUEST {
            // The generic source export left this quest's start unbound. Crystal
            // grizzly_adams.lua:412-416 explicitly opens QuestLogEntry at zero on join.
            Some((
                super::super::grizzly_adams::storage_track(
                    super::super::grizzly_adams::QUEST_LOG_STORAGE,
                ),
                0,
            ))
        } else {
            quest
                .start
                .as_ref()
                .and_then(|start| track(lowered, &start.progress).map(|key| (key, start.at_least)))
        };
        if lowered.catalogue().definition_hash(&key).is_none()
            || (quest.start.is_some() && start.is_none())
        {
            exclusions.push(QuestLogExclusion {
                quest: key,
                mission: None,
                reason: "no admitted progress track",
            });
            continue;
        }
        let mut missions = Vec::new();
        for mission in quest.missions {
            if ape_city_stage && mission.key == "hairycles_missions" {
                missions.push(ape_city_mission(mission.name));
                continue;
            }
            if key == super::super::grizzly_adams::QUEST
                && let Some(native) = super::super::grizzly_adams::journal(
                    &mission.name,
                    &mission.progress,
                    mission.start_value,
                    mission.end_value,
                )
            {
                missions.push(native);
                continue;
            }
            if key == "oteryn:quest.tibia_tales"
                && let Some(source_track) = mission
                    .progress
                    .strip_prefix("canary:quest-progress/quest/u8_2/the_hunt_for_the_sea_serpent/")
            {
                let track = match source_track {
                    "fish_for_aserpent" => Some(super::super::sea_serpent::FISH),
                    "quest_line" => Some(super::super::sea_serpent::TRACKS[0]),
                    _ => None,
                };
                if let Some(track) = track
                    && lowered.catalogue().track(track).is_some()
                    && let Some(journal) = mission.journal.lower(lowered, &texts)?
                {
                    sea_serpent_missions.push(QuestLogMission {
                        name: mission.name,
                        track: track.into(),
                        start_value: mission.start_value,
                        end_value: mission.end_value,
                        journal,
                    });
                    continue;
                }
            }
            // The donor labels this line as the second addon and gives it
            // Atrad's 1–2 text, but points it at Vescu's 1–9 potion track.
            let mission_progress = match (key.as_str(), mission.key.as_str()) {
                ("oteryn:quest.outfit_and_addon_quests", "assassin_addon_the_red_death") => {
                    "canary:quest-progress/quest/u7_8/assassin_outfits/assassin_second_addon"
                }
                _ => &mission.progress,
            };
            let binding = track(lowered, mission_progress);
            let journal = mission.journal.lower(lowered, &texts)?;
            let (Some(track), Some(journal)) = (binding, journal) else {
                exclusions.push(QuestLogExclusion {
                    quest: key.clone(),
                    mission: Some(mission.key),
                    reason: "no admitted progress track",
                });
                continue;
            };
            missions.push(QuestLogMission {
                name: mission.name,
                track,
                start_value: mission.start_value,
                end_value: mission.end_value,
                journal,
            });
        }
        if key == "oteryn:quest.no_rest_for_the_wicked_quest"
            && let Some(mission) = native_mission(
                lowered,
                &key,
                "Evil to the Core",
                "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked/lai/initial_essences",
                &[
                    (
                        0,
                        "Speak to Lai at Azzilon Castle and bring her 100 Demonic Core Essences.",
                    ),
                    (1, "You delivered 100 Demonic Core Essences to Lai."),
                ],
            )
        {
            missions.insert(0, mission);
        }
        entries.push(QuestLogQuest {
            title: quest.display_name,
            key,
            kind,
            shown_in_quest_log: quest.shown_in_quest_log,
            start,
            hide_when_completed: quest.hide_when_completed,
            missions,
        });
    }
    entries.retain(|entry| entry.key != super::super::lightbearer::QUEST);
    entries.push(super::super::lightbearer::journal());
    if !sea_serpent_missions.is_empty() {
        let key = super::super::sea_serpent::QUEST;
        entries.retain(|entry| entry.key != key);
        exclusions.retain(|entry| entry.quest != key);
        entries.push(QuestLogQuest {
            key: key.into(),
            title: "The Hunt for the Sea Serpent".into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((super::super::sea_serpent::FISH.into(), 1)),
            hide_when_completed: false,
            missions: sea_serpent_missions,
        });
    }
    if let Some(journal) = child_of_destiny_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    entries.retain(|entry| entry.key != super::super::monk_shrines::QUEST);
    entries.push(super::super::monk_shrines::journal());
    if let Some(journal) = drift_watch_journal(lowered) {
        entries.push(journal);
    }
    entries.retain(|entry| entry.key != super::super::kill_objectives::QUEST);
    entries.push(super::super::kill_objectives::journal());
    if let Some(journal) = annual_vintage_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = asura_palace_journal(lowered) {
        entries.push(journal);
    }
    if let Some(mut journal) = bewitched_journal(lowered) {
        expeditions::append_bewitched_ingredients(lowered.catalogue(), &mut journal);
        entries.push(journal);
    }
    if let Some(journal) = blind_the_enemy_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    let costume_journal = super::super::hive_access::costume_journal();
    if lowered
        .catalogue()
        .definition_hash(&costume_journal.key)
        .is_some()
    {
        entries.retain(|entry| entry.key != costume_journal.key);
        entries.push(costume_journal);
    }
    entries.extend(courtyard_sightline_journal(lowered));
    if let Some(journal) = illuminated_commission_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if let Some(journal) = make_believe_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = lantern_standard_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = quarry_survey_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = cook_quest_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = pirate_torch_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = marapur_research_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if let Some(journal) = within_the_tides_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    entries.extend(windward_survey_journal(lowered));
    if lowered
        .catalogue()
        .track(super::super::fire_feathered_native::PERSONAL_COMPLETION)
        .is_some()
    {
        entries.push(super::super::fire_feathered_native::journal());
    }
    append_classic_journals(lowered, &mut entries);
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    for (quest, title, start, mission, track, first, stages) in [
        (
            "oteryn:quest.between_the_lines_quest",
            "Between the Lines Quest",
            "oteryn:quest-progress/quest/between_the_lines/phase",
            "Inkwing",
            "oteryn:quest-progress/quest/between_the_lines/inkwing",
            0,
            [
                "Follow the ink traces outside Carlin and defeat Inkwing.",
                "You defeated Inkwing.",
            ],
        ),
        (
            "oteryn:quest.feral_trappers_quest",
            "Feral Trappers Quest",
            "oteryn:quest-progress/m01c-feral-trappers-route",
            "Crocodile Hunt",
            "oteryn:quest-progress/m01c-feral-trappers-route",
            1,
            [
                "Defeat 25 crocodiles for the hunting programme.",
                "You completed the crocodile hunt.",
            ],
        ),
    ] {
        if lowered.catalogue().track(start).is_none() || lowered.catalogue().track(track).is_none()
        {
            continue;
        }
        let journal = QuestLogQuest {
            key: quest.into(),
            title: title.into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((start.into(), 1)),
            hide_when_completed: false,
            missions: vec![QuestLogMission {
                name: mission.into(),
                track: track.into(),
                start_value: first,
                end_value: first + 1,
                journal: QuestJournal::PerStage(
                    [
                        (first, super::JournalText::Text(stages[0].into())),
                        (first + 1, super::JournalText::Text(stages[1].into())),
                    ]
                    .into(),
                ),
            }],
        };
        entries.retain(|entry| entry.key != quest);
        entries.insert(
            entries.partition_point(|entry| entry.key.as_str() < quest),
            journal,
        );
    }
    let carried = super::super::carried_demand::journal();
    entries.retain(|entry| entry.key != carried.key);
    entries.push(carried);
    if let Some(journal) = nomads_camp_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if let Some(journal) = cartography_journal(lowered)? {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if let Some(journal) =
        super::super::world_callbacks::event_minigames::orcsoberfest_journal(lowered.catalogue())
    {
        entries.push(journal);
    }
    if lowered
        .catalogue()
        .track(super::super::pick_quest::TRACK)
        .is_some()
    {
        let journal = super::super::pick_quest::journal();
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if lowered
        .catalogue()
        .track("oteryn:quest-progress/chosen/magic_sword/entry")
        .is_some()
    {
        entries.push(magic_sword_journal());
    }
    if let Some(journal) = braindeath_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    super::venore_daily::append_journal(lowered.catalogue(), &mut entries);
    super::super::world_change_journals::append_journals(&mut entries)?;
    expeditions::append_iceberg(lowered.catalogue(), &mut entries);
    super::civic::append(&mut entries)?;
    append_chest_journals(lowered.catalogue(), &mut entries)?;

    // The native chest claim is the sole Battle Axe journal milestone.
    let battle_axe_claim = "oteryn:quest-progress/kv/battleaxe/claimed";
    if lowered.catalogue().track(battle_axe_claim).is_some()
        && let Some(entry) = entries
            .iter_mut()
            .find(|entry| entry.key == "oteryn:quest.battle_axe_quest")
    {
        entry.kind = QuestLogKind::Storyline;
        entry.shown_in_quest_log = true;
        entry.start = Some((battle_axe_claim.into(), 1));
    }
    if let Some(journal) = podzilla_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if let Some(journal) = royal_bounacean_journal(lowered) {
        entries.push(journal);
    }
    let journal = measuring_tibia_journal()?;
    if lowered
        .catalogue()
        .track(&journal.missions[0].track)
        .is_some()
    {
        entries.push(journal);
    }
    let catalogue = QuestLogCatalogue::new(lowered.catalogue(), entries)
        .map_err(|e| format!("journal catalogue: {e:?}"))?;
    Ok(LoadedQuestLog {
        content: QuestLogContent::new(catalogue, Vec::new()),
        exclusions,
    })
}

fn child_of_destiny_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;

    let key = "oteryn:quest.authored.child_of_destiny_quest";
    let phase = "oteryn:quest-progress/engenc/child/phase";
    lowered.catalogue().track(phase)?;
    Some(QuestLogQuest {
        key: key.into(),
        title: "Child of Destiny Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((phase.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Combat Training".into(),
            track: phase.into(),
            start_value: 1,
            end_value: 6,
            journal: QuestJournal::PerStage(
                [
                    (1, "Defeat a Party Skeleton to finish Neill's first lesson."),
                    (2, "Hit a Party Skeleton with a Mean Paladin Spear."),
                    (
                        3,
                        "Hit a Party Skeleton with a Lightest Magic Missile Rune.",
                    ),
                    (4, "Speak to Salbra about training."),
                    (5, "Speak to the Destiny Seer about the festival."),
                    (
                        6,
                        "You completed your training and received the Seer's provisions.",
                    ),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn within_the_tides_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.within_the_tides_quest";
    const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
    let track = lowered
        .catalogue()
        .track(STORY)
        .filter(|track| track.quest == QUEST)?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Within the Tides Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "The Moonlight Aster's Letter".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 4,
            journal: QuestJournal::PerStage(
                [
                    (1, "Search the Ornate Case on the fourth floor of the Asura Palace."),
                    (2, "The Moonlight Aster's letter reveals a portal and three feathers. Tell Tarun what you found."),
                    (3, "Ask Gilmak Copperbeard, the prisoner in the Asura Palace, about the Nagas."),
                    (4, "Gilmak identified the search sites in Darama, on Folda and near Stonehome. The three Asuri princesses hold the feathers."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "Of Feathers and Flowers".into(),
            track: track.key.clone(),
            start_value: 4,
            end_value: 5,
            journal: QuestJournal::PerStage(
                [
                    (4, "Follow the three feathers to the secret chambers. Join the silver and golden hands, then add the bronze hand."),
                    (5, "You reached Marapur through the portal in the Kha'zeel Mountains with the Asuri Talisman."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "Coastal Concerns".into(),
            track: track.key.clone(),
            start_value: 6,
            end_value: 9,
            journal: QuestJournal::PerStage(
                [
                    (6, "Pick Moon Mint on the Fading Isles and bring Coral from the Great Pearl Fan Reef. Grind the coral and add it to the moon mint distillate in Silvertides."),
                    (7, "The Giant Beavers have their cure. Ask Nilavarna what you can do for the coast."),
                    (8, "Defeat 300 Foam Stalkers or Two-Headed Turtles at the Great Pearl Fan Reef, then report to Nilavarna."),
                    (9, "Nilavarna asked you to find Timira beneath the Emerald Gardens."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "Timira the Many-Headed".into(),
            track: track.key.clone(),
            start_value: 9,
            end_value: 11,
            journal: QuestJournal::PerStage(
                [
                    (9, "Collect sparkling water and pour it into the shattered crystal. In the next chamber, charge yourself at the dark crystal before facing Timira."),
                    (10, "Timira has returned to her senses. Tell Nilavarna what happened."),
                    (11, "Nilavarna thanked you for saving Timira and gave you a Colourful Water Lily."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "Candra's Wedding Omens".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/lovers-candra-omens".into(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage(
                [
                    (1, "Find the Moonshine Pearl beneath the Emerald Gardens. Light a splint in the cave and thaw the cemetery pond for Blessed Water."),
                    (2, "Candra has both wedding omens from Silvertides."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "Nihaka's Wedding Omens".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/lovers-nihaka-omens".into(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage([
                (1, "Restore the coral vow flower with foam stalker spume. Lure emerald damselflies to the naga statue with mango honey juice and catch one with Nihaka's kit."),
                (2, "Nihaka has both wedding omens from Moonfall."),
            ].into_iter().map(|(stage, text)| (stage, JournalText::Text(text.into()))).collect()),
        }, QuestLogMission {
            name: "Star-Crossed Lovers".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/lovers-married".into(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage([
                (1, "Both wedding omens have been returned. Find Kusuma in the mountain cave and bring back the Gemmed Lotus Brooch."),
                (2, "You defeated Kusuma, and Candra and Nihaka can marry. Keep the Gemmed Lotus Brooch for the temple."),
            ].into_iter().map(|(stage, text)| (stage, JournalText::Text(text.into()))).collect()),
        }, QuestLogMission {
            name: "Mountainous Matters".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/mountains-eggs".into(),
            start_value: 1,
            end_value: 10,
            journal: QuestJournal::PerStage([
                (1, "Ask Kaumudi about the stolen naga eggs."),
                (2, "Ask Vrisaki whether the mountain spirits can locate the eggs."),
                (3, "Offer parder fur, a canary feather and beautiful ice flowers to the Stony Face."),
                (4, "Use the Gemmed Lotus Brooch on the wall in the Sunken Temple."),
                (5, "Enter the secret room in the temple."),
                (6, "Search the largest rock for the bag of naga eggs."),
                (7, "Bring the rescued naga eggs to Kaumudi."),
                (8, "Tell Saraki that you rescued the naga eggs."),
                (9, "Help Timira return to her senses, then tell Saraki."),
                (10, "Saraki thanked you for saving the naga eggs and redeeming Timira."),
            ].into_iter().map(|(stage, text)| (stage, JournalText::Text(text.into()))).collect()),
        }, QuestLogMission {
            name: "The Moonfall Observatory".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/observatory".into(),
            start_value: 1,
            end_value: 8,
            journal: QuestJournal::PerStage(
                [
                    (1, "Vrisaki asked you to speak to Udu about the observatory."),
                    (2, "Use the lever beneath the observatory to slow the water wheel."),
                    (3, "Use a hammer on the slowed water wheel."),
                    (4, "Tell Udu you repaired the wheel."),
                    (5, "Find the telescope lens in a Jungle Moa Nest west of the observatory."),
                    (6, "Return the glass lens to Udu."),
                    (7, "Use Udu's chart at night at the Moonfall watchtower, in the Murmuring Wilderness and at the Sparkling Lagoon."),
                    (8, "Udu has the completed chart and the Moonfall Observatory is working again."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "The Moonlight Aster".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/aster-won".into(),
            start_value: 0,
            end_value: 1,
            journal: QuestJournal::PerStage(
                [
                    (0, "Defeat two Vicious Liches and two Vile Destroyers in their palace rooms before opening the Moonlight Aster's door."),
                    (1, "The Moonlight Aster's corpse holds a Peacock Feather. It will reveal the secret chamber beneath Stonehome."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }, QuestLogMission {
            name: "The Winter Bloom".into(),
            track: "oteryn:quest-progress/authored/within-the-tides/winter-won".into(),
            start_value: 0,
            end_value: 1,
            journal: QuestJournal::PerStage(
                [
                    (0, "Defeat the Solitary Frost Dragon and both Greater Energy Elementals to enter the Winter Bloom's chamber."),
                    (1, "The Winter Bloom's corpse holds a Swan Feather. Watch for the Frost Flowers on Folda."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn annual_vintage_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.authored.annual_autumn_vintage";
    const START: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/s1";
    const BATCH: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/batch";
    let catalogue = lowered.catalogue();
    catalogue
        .track(START)
        .filter(|track| track.quest == QUEST)?;
    catalogue
        .track(BATCH)
        .filter(|track| track.quest == QUEST)?;
    let mut steps = std::collections::BTreeMap::from([
        (0, JournalText::Text("Gather ten winterberry bunches and show Emilie at least three to enter the cellar.".into())),
        (10, JournalText::Text("Tread the berries in the cellar vat.".into())),
        (11, JournalText::Text("Bring the finished vintage to Gruffy.".into())),
        (12, JournalText::Text("Gruffy awarded your health and mana potions.".into())),
    ]);
    steps.extend((1..10).map(|count| {
        (
            count,
            JournalText::Text(format!("Winterberry bunches in the mould: {count}/10.")),
        )
    }));
    Some(QuestLogQuest {
        key: QUEST.into(),
        title: "Annual Autumn Vintage".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((START.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "The winterberry vintage".into(),
            track: BATCH.into(),
            start_value: 0,
            end_value: 12,
            journal: QuestJournal::PerStage(steps),
        }],
    })
}

fn asura_palace_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.authored.asura_palace_quest";
    const START: &str = "oteryn:quest-progress/authored/asura_palace_quest/s1";
    const BASE: &str = "oteryn:quest-progress/engenc/asura/";
    let catalogue = lowered.catalogue();
    let start = catalogue
        .track(START)
        .filter(|track| track.quest == QUEST)?;
    let missions = [
        ("Destroyer chamber", "s2/count", "Destroyers defeated"),
        (
            "Fire chamber",
            "s3/count",
            "Greater Fire Elementals defeated",
        ),
        (
            "Energy chamber",
            "s4/count",
            "Greater Energy Elementals defeated",
        ),
        ("Hydra chamber", "hydra/count", "Hydras defeated"),
        (
            "The Flaming Orchid",
            "orchid/count",
            "Flaming Orchids defeated",
        ),
        (
            "Palace treasure",
            "orchid/ruby",
            "Palace ruby chests opened",
        ),
    ]
    .into_iter()
    .map(|(name, suffix, objective)| {
        let key = format!("{BASE}{suffix}");
        let track = catalogue.track(&key).filter(|track| track.quest == QUEST)?;
        Some(QuestLogMission {
            name: name.into(),
            track: key.clone(),
            start_value: 0,
            end_value: track.max,
            journal: QuestJournal::Fixed(JournalText::Template(vec![
                JournalPiece::Text(format!("{objective}: ")),
                JournalPiece::Track(key),
                JournalPiece::Text(format!("/{}.", track.max)),
            ])),
        })
    })
    .collect::<Option<Vec<_>>>()?;
    Some(QuestLogQuest {
        key: start.quest.clone(),
        title: "Asura Palace Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((start.key.clone(), 1)),
        hide_when_completed: false,
        missions,
    })
}

fn bewitched_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.authored.bewitched";
    const START: &str = "oteryn:quest-progress/authored/bewitched/s1";
    const DEFENSE: &str = "oteryn:quest-progress/authored/bewitched/defense";
    let catalogue = lowered.catalogue();
    catalogue
        .track(START)
        .filter(|track| track.quest == QUEST)?;
    catalogue
        .track(DEFENSE)
        .filter(|track| track.quest == QUEST)?;
    Some(QuestLogQuest {
        key: QUEST.into(),
        title: "Bewitched".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((START.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Finish the contribution".into(),
            track: DEFENSE.into(),
            start_value: 0,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (0, "Supply three spider fangs and three dry pieces of wood."),
                    (1, "Repel the Bane Bringer in the cellar."),
                    (2, "Return to the cauldron to finish your contribution."),
                    (3, "You defended the cauldron and earned the reward."),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn lantern_standard_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/lantern-standard/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "The Lantern Standard".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Clear the signal yard".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Inspect the yard four paces west and one south of Zella.",
                    ),
                    (2, "The yard is clear. Return to Zella and say report."),
                    (3, "Zella signed the signal book for the next watch."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn quarry_survey_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/quarry-survey/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Quarry Survey".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Inspect the quarry floor".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Enter the quarry below the Warrens and inspect the floor.",
                    ),
                    (
                        2,
                        "Report the fresh spoil to Neris Vale. Say quarry report.",
                    ),
                    (3, "Neris logged the fresh spoil in the survey ledger."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn windward_survey_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/windward-survey/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Windward Survey".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Check the survey room floor".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (1, "Enter the Windward Survey Room and check the floor one pace north of the entrance."),
                    (2, "Use the middle tile of the north wall to return and say windward report to Onfroi during the day."),
                    (3, "Onfroi logged the floor check in the survey ledger."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn courtyard_sightline_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/courtyard-sightline/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "A Line in the Paving".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Read the mason's marks".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage([
                (1, super::JournalText::Text("Follow the mark three paces south and inspect the northeast corner of the sundial.".into())),
                (2, super::JournalText::Text("I found the second notch on the rim. The paving preserves the line the masons used to set the dial.".into())),
            ].into()),
        }],
    })
}

fn illuminated_commission_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/questpc7/illuminated/programme")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Illuminated Warrior Outfits Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 0)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Wayland’s commission".into(),
            track: track.key.clone(),
            start_value: 0,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (
                        0,
                        "Bring Wayland 2,500 scraps of a radiant attire for the basic outfit.",
                    ),
                    (1, "Bring Wayland 1,250 scraps for the insignia."),
                    (2, "Bring Wayland 1,250 scraps for the halo."),
                    (3, "Wayland completed the commission and awarded the halo."),
                ]
                .into_iter()
                .map(|(stage, line)| (stage, JournalText::Text(line.into())))
                .collect(),
            ),
        }],
    })
}

fn make_believe_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;

    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/make-believe/story")?;
    let mut missions = vec![QuestLogMission {
        name: "Passage to Thalassara".into(),
        track: track.key.clone(),
        start_value: 1,
        end_value: 3,
        journal: QuestJournal::PerStage(
            [
                (
                    1,
                    "Ask Wayland about infiltration to hear the Venore storehouse briefing.",
                ),
                (2, "Enter the Venore storehouse and use the cargo crate."),
                (3, "You reached Salgadora. Speak to Mayor Pocaro."),
            ]
            .into_iter()
            .map(|(value, text)| (value, JournalText::Text(text.into())))
            .collect(),
        ),
    }];
    if let Some(warehouse) = lowered
        .catalogue()
        .track("oteryn:quest-progress/make-believe/storehouse")
    {
        missions.push(QuestLogMission {
            name: "Venore Storehouse".into(),
            track: warehouse.key.clone(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage(BTreeMap::from([
                (
                    1,
                    JournalText::Text(
                        "You are disguised as a cargo crate. Keep out of sight.".into(),
                    ),
                ),
                (
                    2,
                    JournalText::Text("You boarded the supply ship and reached Salgadora.".into()),
                ),
            ])),
        });
    }
    if let Some(caught) = lowered
        .catalogue()
        .track("oteryn:quest-progress/make-believe/storehouse-caught")
    {
        missions.push(QuestLogMission {
            name: "Return to the Storehouse".into(),
            track: caught.key.clone(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage(BTreeMap::from([(
                1,
                JournalText::Text(
                    "Talk to Wayland about infiltration and pay 500 gold to try again.".into(),
                ),
            )])),
        });
    }
    if let Some(defence) = lowered
        .catalogue()
        .track("oteryn:quest-progress/make-believe/thalassara")
    {
        missions.push(QuestLogMission {
            name: "Defend Salgadora".into(),
            track: defence.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Damage a Moonspawn Juggernaut during Salgadora’s next invasion.",
                    ),
                    (2, "Tell Mayor Pocaro about your part in the defence."),
                    (
                        3,
                        "Pocaro trusts you to investigate the white-robed cult in Recifar.",
                    ),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        });
    }
    if let Some(recifar) = lowered
        .catalogue()
        .track(super::super::make_believe::THALASSARA)
        && lowered
            .catalogue()
            .transition(super::super::make_believe::CULT_CORPSE_USE)
            .is_some()
    {
        missions.push(QuestLogMission {
            name: "Infiltrate the Cult".into(),
            track: recifar.key.clone(),
            start_value: 3,
            end_value: 6,
            journal: QuestJournal::PerStage(
                [
                    (
                        3,
                        "Use the body of a Cult Initiate in Recifar to borrow its robes.",
                    ),
                    (
                        4,
                        "While wearing the cult robes, enter the camp's teleport.",
                    ),
                    (
                        5,
                        "Strike the gong and use the three coloured mechanisms in the order shown.",
                    ),
                    (6, "The cult now admits you to the eastern excavation."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        });
    }
    if lowered
        .catalogue()
        .transition("oteryn:quest-reward/make-believe/marrow-helping")
        .is_some()
    {
        missions.push(QuestLogMission {
            name: "Find Doctor Marrow".into(),
            track: super::super::make_believe::THALASSARA.into(),
            start_value: 7,
            end_value: 8,
            journal: QuestJournal::PerStage(
                [
                    (
                        7,
                        "Enter the cult's castle and speak to Doctor Marrow in his prison cell.",
                    ),
                    (
                        8,
                        "Doctor Marrow asked you to defeat Maior Domus and open the inner sanctum.",
                    ),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        });
    }
    if lowered
        .catalogue()
        .transition("oteryn:quest-transition/native-kills/make-believe-maior")
        .is_some()
    {
        missions.push(QuestLogMission {
            name: "Breach the Inner Sanctum".into(),
            track: super::super::make_believe::THALASSARA.into(),
            start_value: 8,
            end_value: 9,
            journal: QuestJournal::PerStage(
                [
                    (8, "Knights and monks charge the shield by defeating guardians. Sorcerers, druids and paladins charge the fire. Once both are full, stand together on each of the three energy floors to expose Maior Domus."),
                    (9, "Maior Domus fell. The north passage leads into the inner sanctum."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        });
    }
    if lowered
        .catalogue()
        .transition("oteryn:quest-callback/authored-make-believe/step-into-light-portal")
        .is_some()
    {
        missions.push(QuestLogMission {
            name: "Step into the Light".into(),
            track: super::super::make_believe::THALASSARA.into(),
            start_value: 9,
            end_value: 10,
            journal: QuestJournal::PerStage(BTreeMap::from([
                (
                    9,
                    JournalText::Text(
                        "Petrify all eight guardians and push them onto the ornate floors before they recover.".into(),
                    ),
                ),
                (
                    10,
                    JournalText::Text("The north portal has opened the way to Phosphorus.".into()),
                ),
            ])),
        });
    }
    if lowered
        .catalogue()
        .transition("oteryn:quest-reward/make-believe/wayland-fate-forge")
        .is_some()
    {
        missions.extend([
            QuestLogMission {
                name: "Twilight of the God".into(),
                track: super::super::make_believe::THALASSARA.into(),
                start_value: 10,
                end_value: 15,
                journal: QuestJournal::PerStage(
                    [
                        (10, "Use the lever to enter Phosphorus's trial."),
                        (11, "Defeat the five Rivals on their matching pedestals to expose Phosphorus."),
                        (12, "Phosphorus retreated. Follow him through the ice portal and defeat Maior Domus."),
                        (13, "Defeat Mimar Haffar to open the passage to Phosphorus."),
                        (14, "Defeat Phosphorus in his final form."),
                        (15, "Phosphorus has fallen. Return to the castle and find Wayland Smythers."),
                    ].into_iter().map(|(stage, text)| (stage, JournalText::Text(text.into()))).collect(),
                ),
            },
            QuestLogMission {
                name: "Return to Wayland".into(),
                track: super::super::make_believe::THALASSARA.into(),
                start_value: 15,
                end_value: 16,
                journal: QuestJournal::PerStage(BTreeMap::from([
                    (15, JournalText::Text("Use the castle's left portal to reach Wayland Smythers.".into())),
                    (16, JournalText::Text("Wayland opened the Fate Forge and the three boss shortcuts.".into())),
                ])),
            },
        ]);
    }
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Make Believe".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions,
    })
}

fn drift_watch_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/drift-watch/phase")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Drift Watch".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Watch the rat trail".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (1, "Use Neris Vale's wooden whistle on a live rat south of her post."),
                    (2, "The rat turned toward the bank. Return to Neris Vale and say survey report."),
                    (3, "Neris Vale recorded your observation and paid you 12 gold."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn cartography_journal(lowered: &LoweredQuestState) -> Result<Option<QuestLogQuest>, String> {
    use super::super::world_callbacks;
    use super::{JournalPiece, JournalText};
    const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
    const ASSIGNMENT: &str = "oteryn:quest-progress/cartography-101/assignment";
    const COUNT: &str = "oteryn:quest-progress/cartography-101/surveyed";
    let Some(count) = lowered.catalogue().track(COUNT) else {
        return Ok(None);
    };
    let mut missions = vec![QuestLogMission {
        name: "Guild survey".into(),
        track: ASSIGNMENT.into(),
        start_value: 1,
        end_value: 2,
        journal: QuestJournal::PerStage(
            [
                (
                    1,
                    JournalText::Template(vec![
                        JournalPiece::Text(
                            "Use your map near the listed landmarks. Survey progress: ".into(),
                        ),
                        JournalPiece::Percentage {
                            track: COUNT.into(),
                            total: count.max,
                        },
                        JournalPiece::Text(". Show the completed survey to Rotem Valos.".into()),
                    ]),
                ),
                (
                    2,
                    JournalText::Text("Rotem Valos accepted your completed survey.".into()),
                ),
            ]
            .into_iter()
            .collect(),
        ),
    }];
    for callback in world_callbacks::embedded_callbacks()?
        .iter()
        .filter(|c| c.quest == QUEST)
    {
        let name = callback
            .key
            .rsplit('/')
            .next()
            .ok_or("Cartography landmark name")?;
        let track = format!("oteryn:quest-progress/cartography-101/{name}");
        let at = callback
            .selector
            .position
            .ok_or("Cartography landmark position")?;
        missions.push(QuestLogMission {
            name: name.replace('-', " "),
            track,
            start_value: 0,
            end_value: 1,
            journal: QuestJournal::PerStage(
                [
                    (
                        0,
                        JournalText::Text(format!(
                            "Use your map near ({}, {}, floor {}).",
                            at.x, at.y, -at.floor
                        )),
                    ),
                    (1, JournalText::Text("Charted.".into())),
                ]
                .into_iter()
                .collect(),
            ),
        });
    }
    Ok(Some(QuestLogQuest {
        key: QUEST.into(),
        title: "Cartography 101 Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((ASSIGNMENT.into(), 1)),
        hide_when_completed: false,
        missions,
    }))
}

fn nightmare_isles_journal(
    lowered: &LoweredQuestState,
    quest: &str,
    title: &str,
) -> Option<QuestLogQuest> {
    const PREFIX: &str = "oteryn:quest-progress/chosen-source/nightmare_isles_mini_world_change/";
    let start = format!("{PREFIX}visited");
    if lowered.catalogue().track(&start)?.quest != quest {
        return None;
    }
    let mut missions = Vec::new();
    for (name, stage) in [
        ("Nightmare River", "s1"),
        ("Nightmare Coast", "s2"),
        ("Nightmare in the Tar Pits", "s3"),
    ] {
        missions.push(native_mission(
            lowered,
            quest,
            name,
            &format!("{PREFIX}{stage}"),
            &[
                (-1, "Enter the Nightmare Isles when this entrance is open."),
                (1, "You explored this entrance to the Nightmare Isles."),
            ],
        )?);
    }
    let goal = super::super::native_kill_goals::load()
        .ok()?
        .iter()
        .find(|goal| goal.quest == quest)?;
    missions.push(QuestLogMission {
        name: "Creatures of the Nightmare Isles".into(),
        track: goal.counter.clone(),
        start_value: 0,
        end_value: i64::from(goal.count),
        journal: QuestJournal::Fixed(super::JournalText::Text(
            "Visit all three entrances, then read the diary page near the island landing. Defeat 20 creatures on the islands.".into(),
        )),
    });
    Some(QuestLogQuest {
        key: quest.into(),
        title: title.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((start, 1)),
        hide_when_completed: false,
        missions,
    })
}

fn native_single_mission(lowered: &LoweredQuestState, quest: &str) -> Option<QuestLogMission> {
    let (name, track, stages): (_, _, &[(i64, &str)]) = match quest {
        "oteryn:quest.liquid_black_quest" => (
            "Visitor",
            super::super::liquid_black::VISITOR,
            &[
                (
                    1,
                    "Find the notes and coordinates in the cave at Gray Beach.",
                ),
                (2, "Use the chair beside the machine to find Spectulus."),
                (3, "Ask Spectulus about his machine."),
                (4, "Find the shortcut connecting Gray Beach and Fiehonja."),
                (
                    5,
                    "You unlocked the shortcut between Gray Beach and Fiehonja.",
                ),
            ],
        ),
        "oteryn:quest.machinery_of_war_quest" => (
            "War Plans",
            "oteryn:quest-progress/m07/machinery_of_war/war_plans",
            &[
                (1, "Study the blackboard in the Orc Fortress."),
                (2, "Report the orcs' plans to Baxter."),
                (3, "You reported the orcs' plans to Baxter."),
            ],
        ),
        "oteryn:quest.makeshift_warrior_outfits_quest" => (
            "Makeshift Warrior Outfit",
            "oteryn:quest-progress/quest/makeshift_warrior/qualification",
            &[
                (1, "Confirm your salvage apprenticeship with Gnomadness."),
                (
                    2,
                    "Use the Crude Wood Planks and Tinged Pot to assemble the addons.",
                ),
                (
                    3,
                    "You assembled the Makeshift Warrior outfit and both addons.",
                ),
            ],
        ),
        _ => return None,
    };
    native_mission(lowered, quest, name, track, stages)
}

fn native_mission(
    lowered: &LoweredQuestState,
    quest: &str,
    name: &str,
    track: &str,
    stages: &[(i64, &str)],
) -> Option<QuestLogMission> {
    let declaration = lowered.catalogue().track(track)?;
    let end_value = stages.last()?.0;
    if declaration.quest != quest || declaration.max < end_value {
        return None;
    }
    Some(QuestLogMission {
        name: name.into(),
        track: track.into(),
        start_value: stages.first()?.0,
        end_value,
        journal: QuestJournal::PerStage(
            stages
                .iter()
                .map(|(value, text)| (*value, super::JournalText::Text((*text).into())))
                .collect(),
        ),
    })
}

fn podzilla_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::super::podzilla::{QUEST, TRACK};

    // The expedition advances this one journey track to its last stage after the passage.
    let end_value = lowered.catalogue().track(TRACK)?.max;
    Some(QuestLogQuest {
        key: QUEST.into(),
        title: "Podzilla Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((TRACK.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "The Rise of Podzilla".into(),
            track: TRACK.into(),
            start_value: 1,
            end_value,
            journal: QuestJournal::PerStage(
                (1..=end_value)
                    .map(|stage| {
                        let text = if stage == 1 {
                            "Speak to Captain Seahorse about Gunther at the Edron ship."
                        } else {
                            "Captain Seahorse arranged passage to Podzilla."
                        };
                        (stage, JournalText::Text(text.into()))
                    })
                    .collect(),
            ),
        }],
    })
}

fn royal_bounacean_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let track = "oteryn:quest-progress/royal-bounacean-advisor/stage";
    let quest = &lowered.catalogue().track(track)?.quest;
    let stages = [
        "Report your victory over Megasylvan Yselda to Kesar the Younger.",
        "Defeat Megasylvan Yselda again and keep all four Megasylvan Saplings alive.",
        "Tell John the Carpenter about Yselda at night to claim the first addon.",
        "Finish the Order of the Stag and ask Kesar about your role as advisor.",
        "You earned both addons for the Royal Bounacean Advisor outfit.",
    ];
    Some(QuestLogQuest {
        key: quest.clone(),
        title: "Royal Bounacean Advisor Outfits Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Royal Bounacean Advisor".into(),
            track: track.into(),
            start_value: 1,
            end_value: 5,
            journal: QuestJournal::PerStage(
                (1..)
                    .zip(stages)
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
            ),
        }],
    })
}

fn measuring_tibia_journal() -> Result<QuestLogQuest, String> {
    use super::JournalText;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SurveyJournal {
        quest: String,
        title: String,
        track: String,
        stages: [String; 4],
    }
    let source: SurveyJournal = serde_json::from_str(include_str!(
        "../../../../../../content/quests/missions/measuring-tibia-journal.json"
    ))
    .map_err(|error| error.to_string())?;
    Ok(QuestLogQuest {
        key: source.quest,
        title: source.title,
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((source.track.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Charos's Surveys".into(),
            track: source.track,
            start_value: 1,
            end_value: 4,
            journal: QuestJournal::PerStage(
                (1..=4).zip(source.stages.map(JournalText::Text)).collect(),
            ),
        }],
    })
}

fn append_classic_journals(lowered: &LoweredQuestState, entries: &mut Vec<QuestLogQuest>) {
    for (key, title, start, missions) in [
        (
            "oteryn:quest.berserker_treasure_quest",
            "Berserker Treasure Quest",
            "oteryn:quest-progress/chosen-source/berserker_treasure_quest/s1",
            &[(
                "Orc Berserkers",
                "oteryn:quest-progress/berserker-treasure/kills",
                0,
                6,
                "Defeat six Orc Berserkers on the treasure floor and search the chest.",
                "You defeated six Orc Berserkers. Search the treasure chest.",
            )][..],
        ),
        (
            "oteryn:quest.black_knight_quest",
            "Black Knight Quest",
            "oteryn:quest-progress/m01c-black-knight-route",
            &[
                (
                    "Black Knight Villa",
                    "oteryn:quest-progress/m01c-black-knight-route",
                    1,
                    2,
                    "Use Key 5010 to open the door to the Black Knight Villa.",
                    "You opened the Villa. Find the Black Knight below it.",
                ),
                (
                    "Black Knight",
                    "oteryn:quest-progress/black-knight/kills",
                    0,
                    1,
                    "Defeat the Black Knight in his chamber.",
                    "You defeated the Black Knight. Claim the Crown Armor and Crown Shield.",
                ),
            ][..],
        ),
        (
            "oteryn:quest.hidden_threats_quest",
            "Hidden Threats Quest",
            "oteryn:quest-progress/questpc7/hidden/programme",
            &[(
                "Concealed Corym Chamber",
                "oteryn:quest-progress/questpc7/hidden/kills",
                0,
                5,
                "Defeat five Coryms in the concealed chamber.",
                "You defeated five Coryms. Search the cache for valuables.",
            )][..],
        ),
    ] {
        if lowered.catalogue().track(start).is_none()
            || missions
                .iter()
                .any(|(_, track, _, _, _, _)| lowered.catalogue().track(track).is_none())
        {
            continue;
        }
        let missions = missions
            .iter()
            .map(|&(name, track, start_value, end_value, active, done)| {
                let mut stages = (start_value..end_value)
                    .map(|value| (value, JournalText::Text(active.into())))
                    .collect::<std::collections::BTreeMap<_, _>>();
                stages.insert(end_value, JournalText::Text(done.into()));
                QuestLogMission {
                    name: name.into(),
                    track: track.into(),
                    start_value,
                    end_value,
                    journal: QuestJournal::PerStage(stages),
                }
            })
            .collect::<Vec<_>>();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.key == key) {
            if entry.start.is_none() {
                entry.start = Some((start.into(), 1));
                entry.shown_in_quest_log = true;
            }
            for mission in missions {
                if !entry
                    .missions
                    .iter()
                    .any(|existing| existing.track == mission.track)
                {
                    entry.missions.push(mission);
                }
            }
            continue;
        }
        entries.push(QuestLogQuest {
            key: key.into(),
            title: title.into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((start.into(), 1)),
            hide_when_completed: false,
            missions,
        });
    }
}

fn blind_the_enemy_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let key = "oteryn:quest.to_blind_the_enemy_quest";
    let mission = "oteryn:quest-progress/to-blind-the-enemy/mission";
    lowered.catalogue().track(mission)?;
    Some(QuestLogQuest {
        key: key.into(),
        title: "To Blind the Enemy Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((mission.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "To Blind the Enemy".into(),
            track: mission.into(),
            start_value: 1,
            end_value: 4,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Take Eroth's mirror to the top of Elvenbane's central tower.",
                    ),
                    (2, "Use the mirror on the scrying ball."),
                    (
                        3,
                        "Recover the four tower treasures and report back to Eroth.",
                    ),
                    (4, "You blinded the enemy and received Eroth's reward."),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn ape_city_mission(name: String) -> QuestLogMission {
    use super::{JournalText, QuestJournal};

    // The playable route uses its own stage numbers and tasks. In particular,
    // Hairycles asks for a banana and parchment where the donor journal describes
    // alternate tasks, so these entries describe the stages that actually commit.
    let entries = [
        (1, "Find a banana for Hairycles."),
        (2, "Bring the banana to Hairycles."),
        (3, "Ask Hairycles for your next mission."),
        (4, "Recover the old parchment for Hairycles."),
        (5, "Bring the parchment to Hairycles."),
        (6, "Decipher the signs for Hairycles."),
        (7, "Recover a hair from the holy ape."),
        (8, "Bring the holy ape hair to Hairycles."),
        (9, "Ask Hairycles about the catacombs."),
        (10, "Take the Snake Destroyer into Banuta."),
        (
            11,
            "Use the Snake Destroyer on the amphorae and enter the deeper catacombs.",
        ),
        (12, "Set the six levers and open the catacombs gate."),
        (13, "Destroy the snake statue beyond the gate."),
        (14, "Report back to Hairycles."),
        (
            15,
            "You completed Hairycles' missions and earned the shaman outfit.",
        ),
    ];
    QuestLogMission {
        name,
        track: APE_CITY_STAGE.into(),
        start_value: 1,
        end_value: 15,
        journal: QuestJournal::PerStage(
            entries
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
        ),
    }
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;

fn nomads_camp_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = "oteryn:quest-progress/nomads_mini/stage";
    lowered.catalogue().track(track)?;
    let title = "Nomads Mini World Change";
    Some(QuestLogQuest {
        key: "oteryn:quest.authored.nomads_mini_world_change".into(),
        title: title.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.into(), 0)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Nomad Supply Caches".into(),
            track: track.into(),
            start_value: 0,
            end_value: 5,
            journal: QuestJournal::PerStage(
                [
                    (
                        0,
                        "Open the ham cache at the camp northeast of Ancient Ruins Tomb.",
                    ),
                    (
                        1,
                        "Find the camp northeast of Shadow Tomb when it is active.",
                    ),
                    (
                        2,
                        "Open the fish cache at the camp northeast of Shadow Tomb.",
                    ),
                    (
                        3,
                        "Find the camp south of Ancient Ruins Tomb when it is active.",
                    ),
                    (
                        4,
                        "Open the fur bag cache at the camp south of Ancient Ruins Tomb.",
                    ),
                    (5, "You recovered supplies from all three Nomad camps."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

#[cfg(test)]
#[test]
fn cartography_survey_counts_each_landmark_once_and_requires_full_report() -> Result<(), String> {
    use std::collections::BTreeMap;
    const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
    const COUNT: &str = "oteryn:quest-progress/cartography-101/surveyed";
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let rewards = super::super::reward_callbacks::offered_for(catalogue)?;
    let assignment = rewards
        .iter()
        .find(|c| c.quest == QUEST && c.key.ends_with("/assign"))
        .ok_or("Rotem assignment")?;
    let report = rewards
        .iter()
        .find(|c| c.quest == QUEST && c.completes)
        .ok_or("Rotem report")?;
    let transition = |key| {
        catalogue
            .transition(key)
            .ok_or_else(|| format!("missing {key}"))
    };
    let finish = transition(&report.key)?;
    let mut tracks = BTreeMap::new();
    let callbacks = super::super::world_callbacks::load()?;
    let landmarks: Vec<_> = callbacks.iter().filter(|c| c.quest == QUEST).collect();
    let count = catalogue.track(COUNT).ok_or("surveyed track")?;
    assert_eq!(
        landmarks.len(),
        usize::try_from(count.max).map_err(|e| e.to_string())?
    );
    assert_eq!(
        report.achievement.as_deref(),
        Some("oteryn:achievement/cartography_101")
    );
    assert!(
        catalogue
            .evaluate(transition(&landmarks[0].key)?, &tracks, 0)
            .is_err()
    );
    for change in catalogue
        .evaluate(transition(&assignment.key)?, &tracks, 0)
        .map_err(|e| format!("assignment: {e:?}"))?
    {
        tracks.insert(change.track, change.after);
    }
    struct Facts<'a>(&'a BTreeMap<String, i64>);
    impl super::QuestLogFacts for Facts<'_> {
        fn track_value(&self, key: &str) -> Option<i64> {
            self.0.get(key).copied()
        }
        fn quest_state(&self, quest: &str) -> Option<super::QuestLogState<'_>> {
            (quest == QUEST).then_some(super::QuestLogState {
                pinned_content_revision: "content-1",
                completed: false,
            })
        }
    }
    let log = load_embedded_quest_log(&lowered)?;
    let index = log
        .content
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST)
        .ok_or("Cartography journal")?;
    let index = u32::try_from(index).map_err(|e| e.to_string())?;
    let percent = |tracks: &BTreeMap<String, i64>, expected| {
        log.content.line(&Facts(tracks), index).is_some_and(|line| {
            line.missions[0]
                .text
                .contains(&format!("progress: {expected}%."))
        })
    };
    assert!(percent(&tracks, 0));
    for (index, callback) in landmarks.iter().rev().enumerate() {
        assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
        let rule = transition(&callback.key)?;
        assert!(
            callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| tool.selected_instance && tool.reusable)
        );
        let [minimum, maximum] = callback
            .effects
            .direct_use_area
            .ok_or("Cartography survey area")?;
        let anchor = callback
            .selector
            .position
            .ok_or("Cartography landmark position")?;
        assert!(callback.admits_direct_use(anchor));
        assert!(callback.admits_direct_use(minimum) && callback.admits_direct_use(maximum));
        assert!(
            !callback.admits_direct_use(super::super::world_callbacks::Position {
                x: maximum.x + 1,
                ..maximum
            })
        );
        for change in catalogue
            .evaluate(rule, &tracks, 0)
            .map_err(|e| format!("survey: {e:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        if index == landmarks.len() / 2 - 1 {
            assert!(percent(&tracks, 50));
        }
        assert!(catalogue.evaluate(rule, &tracks, 0).is_err());
    }
    assert_eq!(tracks.get(COUNT), Some(&count.max));
    assert!(catalogue.evaluate(finish, &tracks, 0).is_ok());
    assert!(percent(&tracks, 100));
    Ok(())
}

fn pirate_torch_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.authored.a_pirate_s_death_to_me";
    const START: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/s1";
    const VOYAGE: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/voyage";
    const CAPTURES: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/captures";
    const PIRATES: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/deck-pirates";
    const RATS: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/rats";
    let catalogue = lowered.catalogue();
    for key in [START, VOYAGE, CAPTURES, PIRATES, RATS] {
        catalogue.track(key).filter(|track| track.quest == QUEST)?;
    }
    let progress = |name: &str, key: &str, count| QuestLogMission {
        name: name.into(),
        track: key.into(),
        start_value: 0,
        end_value: count,
        journal: QuestJournal::Fixed(JournalText::Template(vec![
            JournalPiece::Track(key.into()),
            JournalPiece::Text(format!("/{count}.")),
        ])),
    };
    Some(QuestLogQuest {
        key: QUEST.into(),
        title: "A Pirate's Death to Me".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((START.into(), 1)),
        hide_when_completed: false,
        missions: vec![
            QuestLogMission {
                name: "The Torch voyage".into(),
                track: VOYAGE.into(),
                start_value: 0,
                end_value: 6,
                journal: QuestJournal::PerStage(
                    [
                        (0, "Ask Smaralda to join the crew and take her Scum Bag."),
                        (1, "Catch five Spectral Scum near the lighthouse and report to Smaralda."),
                        (2, "Use Smaralda's crystal ball to board the ship."),
                        (3, "Inspect the upper deck."),
                        (4, "Go below deck."),
                        (5, "Defeat the pirates and clear the rats with the Ghost Duster. Then report to Smaralda."),
                        (6, "Smaralda rewarded you for clearing the lower deck."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            progress("Spectral Scum captured", CAPTURES, 5),
            progress("Lower deck pirates defeated", PIRATES, 3),
            progress("Ghost Rats dismissed", RATS, 3),
        ],
    })
}

fn marapur_research_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.authored.shards_of_a_broken_moon_quest";
    const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
    let track = lowered
        .catalogue()
        .track(STORY)
        .filter(|track| track.quest == QUEST)?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Shards of a Broken Moon".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![
            QuestLogMission {
                name: "Research in Marapur".into(),
                track: track.key.clone(),
                start_value: 1,
                end_value: 3,
                journal: QuestJournal::PerStage(
                    [
                        (1, "Speak to Sundara. Measure the tides for Tarisu and examine both plants for Dhira, then report to Saraki or Nilavarna."),
                        (2, "Tell Udu about the lunar fragment."),
                        (3, "Udu directed you to the Emerald Gardens to find Sharai."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "The Sunken Citadel".into(),
                track: track.key.clone(),
                start_value: 3,
                end_value: 7,
                journal: QuestJournal::PerStage(
                    [
                        (3, "Find the crater in the shallows of the Emerald Gardens."),
                        (4, "Tell Sharai about the crater."),
                        (5, "Use the stones painted with silver runes on the coast south of the crater."),
                        (6, "Explore the sunken citadel and find what fell from the sky."),
                        (7, "You found the moon shard in the sunken citadel."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "A Dangerous Alliance".into(),
                track: track.key.clone(),
                start_value: 7,
                end_value: 10,
                journal: QuestJournal::PerStage(
                    [
                        (7, "Try the stone door in the eastern passage of the citadel."),
                        (8, "Follow the voice to Javala."),
                        (9, "Use Javala's key to open the stone door and enter the lower halls."),
                        (10, "You used Javala's key to enter the lower halls."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "The Citadel Laboratory".into(),
                track: track.key.clone(),
                start_value: 10,
                end_value: 11,
                journal: QuestJournal::PerStage(
                    [
                        (10, "Read the crystal plinth, open the sealed door, and inspect both sizes of apparatus. Report your findings to Sharai."),
                        (11, "Sharai sent you to Niral in Oskayaat to learn how to seal the moonsilver."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "Defeat Rakesh Moonfang".into(),
                track: track.key.clone(),
                start_value: 11,
                end_value: 14,
                journal: QuestJournal::PerStage(
                    [
                        (11, "Speak to Niral in Oskayaat about the moonsilver."),
                        (12, "Enter the portal in the southern wing of the temple and defeat Rakesh Moonfang."),
                        (13, "Report Rakesh's defeat to Niral."),
                        (14, "Niral showed you how to seal the moonsilver. Bring a crystal flask of blue lava from the volcano for Niral to bless."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "Blue Lava".into(),
                track: track.key.clone(),
                start_value: 14,
                end_value: 16,
                journal: QuestJournal::PerStage(
                    [
                        (14, "Take an empty crystal flask from the wreck. Equip the Moon Mirror in your Extra slot before collecting blue lava at the Oskayaat volcano."),
                        (15, "Bring the flask of blue lava to Niral for consecration."),
                        (16, "Niral blessed the blue lava. Return to the Citadel and draw the four runes beside the large apparatus."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "Sabotage".into(),
                track: track.key.clone(),
                start_value: 16,
                end_value: 17,
                journal: QuestJournal::PerStage(
                    [
                        (16, "Use the blessed blue lava on the four plates one tile south of the large crystal apparatus."),
                        (17, "The runes sealed the moonsilver. Beyond the eastern portal, you can confront the princess."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "Defeat the Princess".into(),
                track: track.key.clone(),
                start_value: 17,
                end_value: 18,
                journal: QuestJournal::PerStage(
                    [
                        (17, "Enter the eastern chamber and defeat the Moonsnow Magnolia."),
                        (18, "The princess has fallen and the entrance has collapsed. Recover the lit torch and the icicle chisel."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "Escape".into(),
                track: track.key.clone(),
                start_value: 18,
                end_value: 20,
                journal: QuestJournal::PerStage(
                    [
                        (18, "Take the lit torch from the skeleton and an icicle to use as a chisel. Warm the north wall with the torch."),
                        (19, "Use the icicle chisel on the warmed wall."),
                        (20, "Follow the north corridor to the rope spot, then return to Nilavarna."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "A Danger Averted".into(),
                track: track.key.clone(),
                start_value: 20,
                end_value: 21,
                journal: QuestJournal::PerStage(
                    [
                        (20, "Tell Nilavarna in Marapur that the moonsilver is sealed."),
                        (21, "Nilavarna awarded you a Skewered Fish and Amati’s Echo."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
        ],
    })
}

fn braindeath_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let key = "oteryn:quest.authored.braindeath_quest";
    let stage = "oteryn:quest-progress/chosen/braindeath/stage";
    let kills = "oteryn:quest-progress/chosen/braindeath/kills";
    lowered.catalogue().track(stage)?;
    lowered.catalogue().track(kills)?;
    let journal = |entries: &[(i64, &str)]| {
        QuestJournal::PerStage(
            entries
                .iter()
                .map(|&(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
        )
    };
    Some(QuestLogQuest {
        key: key.into(),
        title: "Braindeath Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((stage.into(), 1)),
        hide_when_completed: false,
        missions: vec![
            QuestLogMission {
                name: "Defeat the Braindeath".into(),
                track: kills.into(),
                start_value: 0,
                end_value: 1,
                journal: journal(&[
                    (
                        0,
                        "Defeat the Braindeath by the lava passage below Beregar.",
                    ),
                    (1, "You defeated the Braindeath."),
                ]),
            },
            QuestLogMission {
                name: "Open the right coffin".into(),
                track: stage.into(),
                start_value: 1,
                end_value: 3,
                journal: journal(&[
                    (1, "Open the right coffin after defeating the Braindeath."),
                    (3, "You opened the right coffin and took its reward."),
                ]),
            },
        ],
    })
}

fn cook_quest_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    const QUEST: &str = "oteryn:quest.authored.20_years_a_cook_quest";
    const STORY: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/story";
    const ESSENCES: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/essences";
    const BULLWRECK: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/bulltaur-survey";
    for key in [STORY, ESSENCES, BULLWRECK] {
        lowered
            .catalogue()
            .track(key)
            .filter(|track| track.quest == QUEST)?;
    }
    Some(QuestLogQuest {
        key: QUEST.into(),
        title: "20 Years a Cook Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((STORY.into(), 1)),
        hide_when_completed: false,
        missions: vec![
            QuestLogMission {
                name: "The Draccoon’s assignment".into(),
                track: STORY.into(),
                start_value: 1,
                end_value: 7,
                journal: QuestJournal::PerStage(
                    [
                        (1, "Enter the Draccoon’s hideout through the ominous trashcan in Venore."),
                        (2, "Find what remains of Ratha in his Kazordoon chamber."),
                        (3, "Tell the Draccoon what happened to Ratha."),
                        (4, "Use the harp and fill the spirit container. Store three spirit essences."),
                        (5, "Lead Fryclops to the catapult basket and cut the rope with his axe."),
                        (6, "Redirect the Bulltaur invasion with the Teleport Controller and report to the Draccoon."),
                        (7, "You are the Draccoon’s herald. You can enter the Bulltaur Lair and Nimmersatt’s Breeding Ground."),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            },
            QuestLogMission {
                name: "Spirit essences recovered".into(),
                track: ESSENCES.into(),
                start_value: 0,
                end_value: 3,
                journal: QuestJournal::Fixed(JournalText::Template(vec![
                    JournalPiece::Track(ESSENCES.into()),
                    JournalPiece::Text("/3 spirit essences stored.".into()),
                ])),
            },
            QuestLogMission {
                name: "Bullwreck".into(),
                track: BULLWRECK.into(),
                start_value: 1,
                end_value: 1,
                journal: QuestJournal::Fixed(JournalText::Text(
                    "You redirected the Bulltaur invasion to the bonelord necropolis. Report to the Draccoon."
                        .into(),
                )),
            },
        ],
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChestJourney {
    quest: String,
    title: String,
    missions: Vec<ChestMission>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChestMission {
    name: String,
    track: String,
    goal: i64,
    text: String,
}

fn append_chest_journals(
    state: &super::super::QuestStateCatalogue,
    entries: &mut Vec<QuestLogQuest>,
) -> Result<(), String> {
    let journeys: Vec<ChestJourney> = serde_json::from_str(include_str!(
        "../../../../../../content/quests/chest-journey-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    let mut registered = std::collections::BTreeSet::new();
    for journey in journeys {
        if !registered.insert(journey.quest.clone())
            || journey.missions.iter().any(|mission| mission.goal < 1)
        {
            return Err("duplicate chest journey or invalid mission goal".into());
        }
        let start = journey
            .missions
            .first()
            .ok_or("chest journey has no entry mission")?
            .track
            .clone();
        if journey.missions.iter().any(|mission| {
            state.track(&mission.track).is_none()
                && state
                    .completion_tracks(&journey.quest)
                    .any(|track| track == mission.track)
        }) {
            continue;
        }
        entries.retain(|entry| entry.key != journey.quest);
        entries.push(QuestLogQuest {
            key: journey.quest,
            title: journey.title,
            kind: QuestLogKind::Storyline,
            start: Some((start, 1)),
            shown_in_quest_log: true,
            hide_when_completed: false,
            missions: journey
                .missions
                .into_iter()
                .map(|mission| QuestLogMission {
                    name: mission.name,
                    track: mission.track,
                    start_value: 1,
                    end_value: mission.goal,
                    journal: QuestJournal::Fixed(super::JournalText::Text(mission.text)),
                })
                .collect(),
        });
    }
    Ok(())
}
